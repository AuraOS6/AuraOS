//! 桌面窗口层 —— 几何 / Z 序 / 标题栏 / 最小化最大化 / 合成 / 事件路由。
//!
//! 机制层是纯 Rust：运行时 `共享窗口.rs` 用一块 kmalloc 共享内存存放
//! 每窗口的离屏缓冲与事件队列，桌面与应用任务直接读写，内核无窗口代码。
//! 应用任务只往自己的缓冲画，本层按 Z 序把缓冲 blit 到 LFB，并负责窗口装饰。
//! 设计参照第一代 `窗口管理模块.c`：
//!   * `window_create` 按真实屏幕 clamp（留任务栏、限制最小 320×200）；
//!   * 每窗口独立 `back_buffer`，桌面统一合成，窗口之间不互相覆盖；
//!   * 最大化用运行时真实屏幕尺寸，最小化保留还原几何；
//!   * 输入先判窗口命中，命中就路由给焦点窗口，否则才交给桌面。

use aura_graphics_engine_2::图形结构::{点, 尺寸, 矩形};
use aura_graphics_engine_2::图形样式::颜色;
use aura_graphics_engine_2::图形渲染::画布;
use aura_graphics_engine_2::图形渲染::缩放::采样ARGB;
use aura_graphics_engine_2::图形行为::{事件, 按键};
use aura_graphics_engine_2::引擎;
use aura_runtime_2 as 运行时;

pub const 标题高: u32 = 28;
const 最大窗口: usize = 8;
const 最小宽: u32 = 320;
const 最小高: u32 = 200;
/// 底部 Dock 占用的保留高度 = 胶囊高 68 + 离屏底边距 12。
const 任务栏高: u32 = 80;
const 键宽: i32 = 18;
const 键隙: i32 = 4;

const 无号: u32 = u32::MAX;

#[derive(Clone, Copy)]
pub struct 窗口项 {
    pub 号: u32,
    pub 路径: [u8; 160],
    pub 路径长: usize,
    pub 标题: [u8; 64],
    pub 标题长: usize,
    pub x: i32,
    pub y: i32,
    pub 宽: u32,
    pub 高: u32,
    pub 层级: u32,
    pub 最小化: bool,
    pub 最大化: bool,
    pub 还原: (i32, i32, u32, u32),
}

impl 窗口项 {
    const fn 空() -> Self {
        Self {
            号: 无号,
            路径: [0; 160],
            路径长: 0,
            标题: [0; 64],
            标题长: 0,
            x: 0,
            y: 0,
            宽: 0,
            高: 0,
            层级: 0,
            最小化: false,
            最大化: false,
            还原: (0, 0, 0, 0),
        }
    }

    pub fn 路径串(&self) -> &str {
        core::str::from_utf8(&self.路径[..self.路径长]).unwrap_or("")
    }

    pub fn 标题串(&self) -> &str {
        core::str::from_utf8(&self.标题[..self.标题长]).unwrap_or("应用")
    }

    pub fn 盒(&self) -> 矩形 {
        矩形::新(self.x, self.y, self.宽, self.高)
    }

    pub fn 内容盒(&self) -> 矩形 {
        矩形::新(
            self.x,
            self.y + 标题高 as i32,
            self.宽,
            self.高.saturating_sub(标题高),
        )
    }
}

pub struct 窗口层 {
    项: [窗口项; 最大窗口],
    用量: usize,
    号计数: u32,
    层级计数: u32,
    焦点: u32,
    /// 拖动/缩放会话：索引、按下点、原始几何、是否缩放、边缘位。
    拖动: Option<(usize, 点, (i32, i32, u32, u32), bool)>,
    /// 上一次“合成提交”时的可见结构快照。用于把窗口层变化翻译成
    /// X11 damage：只有内容区变了就只脏内容盒，几何/焦点/Z 序变了才整屏。
    上次项: [窗口项; 最大窗口],
    上次认领: [bool; 最大窗口],
    上次数: usize,
    上次焦点: u32,
    上次有效: bool,
}

impl 窗口层 {
    pub const fn 新建() -> Self {
        Self {
            项: [窗口项::空(); 最大窗口],
            用量: 0,
            号计数: 1,
            层级计数: 1,
            焦点: 无号,
            拖动: None,
            上次项: [窗口项::空(); 最大窗口],
            上次认领: [false; 最大窗口],
            上次数: 0,
            上次焦点: 无号,
            上次有效: false,
        }
    }

    /// 把窗口层的损伤提交给桌面引擎。这是 X11 damage → 合成器重绘
    /// 的边界：客户端只写自己的离屏缓冲并置 脏 位；这里按 z 序/几何
    /// 等结构快照判断是否必须整屏。返回 true 表示桌面需要安排一次合成。
    ///
    /// 注意：结构变化用整屏是为了先保证正确性，内容变化已经能走内容盒
    /// 局部路径；后续可把旧/新几何都做成精确损伤来进一步缩小重绘范围。
    pub fn 收集脏区(&mut self, 目标引擎: &mut 引擎) -> bool {
        let mut 当前认领 = [false; 最大窗口];
        for i in 0..self.用量 {
            当前认领[i] = 运行时::窗口已认领(self.项[i].号);
        }

        if !self.上次有效 {
            self.上次有效 = true;
            self.记住快照(&当前认领);
            if self.用量 == 0 {
                return false;
            }
            目标引擎.标记整屏();
            return true;
        }

        /* 纯几何变化不再退化整屏：窗口拖动每帧移动几像素，只需旧/新盒。
           旧位置重合成会露出桌面/下层窗口，新位置重合成会贴上新内容。
           焦点、Z序、最优化、标题、认领等变化仍走整屏，先保证语义正确。 */
        let mut 全屏变 = self.上次数 != self.用量 || self.上次焦点 != self.焦点;
        let mut 有几何变 = false;
        if !全屏变 {
            for i in 0..self.用量 {
                let a = &self.上次项[i];
                let b = &self.项[i];
                if a.号 != b.号 || a.层级 != b.层级 || a.最小化 != b.最小化 || a.最大化 != b.最大化
                    || a.标题长 != b.标题长 || a.标题[..a.标题长] != b.标题[..b.标题长]
                    || self.上次认领[i] != 当前认领[i]
                {
                    全屏变 = true;
                    break;
                }
                if a.x != b.x || a.y != b.y || a.宽 != b.宽 || a.高 != b.高 {
                    有几何变 = true;
                }
            }
        }

        let mut 有脏 = false;
        if 全屏变 {
            目标引擎.标记整屏();
            有脏 = true;
        } else {
            if 有几何变 {
                for i in 0..self.用量 {
                    let a = &self.上次项[i];
                    let b = &self.项[i];
                    if a.x != b.x || a.y != b.y || a.宽 != b.宽 || a.高 != b.高 {
                        if !a.最小化 {
                            目标引擎.标记脏(a.盒());
                            有脏 = true;
                        }
                        if !b.最小化 {
                            目标引擎.标记脏(b.盒());
                            有脏 = true;
                        }
                    }
                }
            }
            for i in 0..self.用量 {
                let w = &self.项[i];
                if !w.最小化 && 运行时::窗口脏(w.号) {
                    目标引擎.标记脏(w.内容盒());
                    有脏 = true;
                }
            }
        }
        self.记住快照(&当前认领);
        有脏
    }

    fn 记住快照(&mut self, 当前认领: &[bool; 最大窗口]) {
        self.上次项 = self.项;
        self.上次认领 = *当前认领;
        self.上次数 = self.用量;
        self.上次焦点 = self.焦点;
    }

    pub fn 用量(&self) -> usize {
        self.用量
    }

    /// 仅可见的最大化窗口触发底栏自动隐藏。
    pub fn 有最大化(&self) -> bool {
        self.项[..self.用量].iter().any(|窗| 窗.最大化 && !窗.最小化)
    }

    /// 任务栏/任务管理器用的窗口摘要（不暴露内部数组）。
    pub fn 摘要(&self, 序: usize) -> Option<(u32, &str, bool, bool)> {
        if 序 >= self.用量 {
            return None;
        }
        let w = &self.项[序];
        Some((w.号, w.标题串(), w.最小化, w.号 == self.焦点))
    }

    /// 任务栏按钮：最小化→还原并置顶；已是焦点→最小化；否则置顶。
    pub fn 切换(&mut self, 号: u32) -> bool {
        let mut i = 0;
        while i < self.用量 && self.项[i].号 != 号 {
            i += 1;
        }
        if i >= self.用量 {
            return false;
        }
        if self.项[i].最小化 {
            self.项[i].最小化 = false;
            运行时::窗口设状态(号, 运行时::窗口正常);
            self.置顶(i);
        } else if self.焦点 == 号 {
            self.项[i].最小化 = true;
            运行时::窗口设状态(号, 运行时::窗口最小化);
            self.焦点 = 无号;
        } else {
            self.置顶(i);
        }
        true
    }

    /// 外部（任务管理器）请求关闭：置内核状态，应用退出后由 `清理已退出` 回收。
    pub fn 请求关闭(&mut self, 号: u32) -> bool {
        let mut i = 0;
        while i < self.用量 && self.项[i].号 != 号 {
            i += 1;
        }
        if i >= self.用量 {
            return false;
        }
        运行时::请求关闭窗口(号)
    }

    fn 写字节(出: &mut [u8], 源: &str) -> usize {
        let b = 源.as_bytes();
        let n = b.len().min(出.len());
        出[..n].copy_from_slice(&b[..n]);
        n
    }

    /// 已运行的同路径应用：还原并置顶，不重复启动。
    pub fn 按路径还原(&mut self, 路径: &str) -> bool {
        let mut i = 0;
        while i < self.用量 {
            if self.项[i].路径串() == 路径 {
                self.项[i].最小化 = false;
                运行时::窗口设状态(self.项[i].号, 运行时::窗口正常);
                self.置顶(i);
                return true;
            }
            i += 1;
        }
        false
    }

    /// 创建一个窗口（按屏幕比例给合适的初始几何，参考第一代 clamp）。
    /// 返回窗口号；失败（表满/内核缓冲分配失败）返回 None。
    pub fn 创建(&mut self, 路径: &str, 标题: &str, 屏: 尺寸) -> Option<u32> {
        if self.用量 >= 最大窗口 || 路径.is_empty() {
            return None;
        }
        let 工作高 = 屏.高.saturating_sub(任务栏高);
        let mut 宽 = ((屏.宽 * 3) / 5)
            .max(最小宽)
            .min(屏.宽.saturating_sub(40).max(最小宽));
        let mut 高 = ((工作高 * 3) / 5)
            .max(最小高)
            .min(工作高.saturating_sub(40).max(最小高));
        /* 计算器是竖式键盘应用：通用窗口的60%宽扁比例会把键盘拉得过宽。
           只调整默认几何，之后仍由统一窗口层拖动/缩放，不与桌面源码耦合。 */
        if 标题 == "计算器" {
            宽 = 460u32.min(屏.宽.saturating_sub(40)).max(最小宽);
            高 = 588u32.min(工作高.saturating_sub(40)).max(最小高);
        }
        let 错开 = (self.用量 as i32 % 5) * 24;
        let x = ((屏.宽 as i32 - 宽 as i32) / 2 + 错开)
            .max(0)
            .min((屏.宽 as i32 - 宽 as i32).max(0));
        let y = ((工作高 as i32 - 高 as i32) / 2 + 错开)
            .max(0)
            .min((工作高 as i32 - 高 as i32).max(0));

        let 号 = self.号计数;
        self.号计数 = self.号计数.wrapping_add(1).max(1);
        let 内容高 = 高.saturating_sub(标题高);
        let mut 标题nul = [0u8; 66];
        let n = Self::写字节(&mut 标题nul, 标题);
        标题nul[n] = 0;
        if !运行时::窗口创建(
            号,
            x,
            y + 标题高 as i32,
            宽,
            内容高,
            &标题nul[..=n],
        ) {
            return None;
        }

        let mut 项 = 窗口项::空();
        项.号 = 号;
        项.路径长 = Self::写字节(&mut 项.路径, 路径);
        项.标题长 = Self::写字节(&mut 项.标题, 标题);
        项.x = x;
        项.y = y;
        项.宽 = 宽;
        项.高 = 高;
        项.还原 = (x, y, 宽, 高);
        项.层级 = self.下一个层级();
        self.项[self.用量] = 项;
        self.用量 += 1;
        self.焦点 = 号;
        运行时::窗口设焦点(号);
        Some(号)
    }

    /// 分辨率/缩放变化后把各窗口几何夹进新屏幕；最大化的窗口铺满新工作区。
    pub fn 适配屏幕(&mut self, 屏: 尺寸) {
        if 屏.宽 == 0 || 屏.高 == 0 {
            return;
        }
        // 屏幕几何变了：上一帧的结构快照与拖动会话都按旧屏幕坐标，
        // 一并作废，让下一次 `收集脏区` 按整屏重新合成（避免旧几何差量被当成本帧损伤）。
        self.上次有效 = false;
        self.拖动 = None;
        let 工作高 = 屏.高.saturating_sub(任务栏高);
        let mut i = 0;
        while i < self.用量 {
            if self.项[i].最小化 {
                i += 1;
                continue;
            }
            if self.项[i].最大化 {
                self.项[i].x = 0;
                self.项[i].y = 0;
                self.项[i].宽 = 屏.宽;
                self.项[i].高 = 工作高;
                self.同步几何(i);
                i += 1;
                continue;
            }
            let 宽 = self.项[i].宽.min(屏.宽);
            let 高 = self.项[i].高.min(工作高.max(最小高));
            let x = self.项[i].x.clamp(0, (屏.宽 as i32 - 宽 as i32).max(0));
            let y = self.项[i].y.clamp(0, (工作高 as i32 - 高 as i32).max(0));
            if x != self.项[i].x || y != self.项[i].y || 宽 != self.项[i].宽 || 高 != self.项[i].高 {
                self.项[i].x = x;
                self.项[i].y = y;
                self.项[i].宽 = 宽;
                self.项[i].高 = 高;
                self.同步几何(i);
            }
            i += 1;
        }
    }

    /// 启动失败时回收刚建的槽。
    pub fn 移除末(&mut self, 号: u32) {
        let mut i = 0;
        while i < self.用量 {
            if self.项[i].号 == 号 {
                运行时::窗口销毁(号);
                let mut k = i;
                while k + 1 < self.用量 {
                    self.项[k] = self.项[k + 1];
                    k += 1;
                }
                self.用量 -= 1;
                if self.焦点 == 号 {
                    self.焦点 = if self.用量 > 0 {
                        self.项[self.用量 - 1].号
                    } else {
                        无号
                    };
                }
                return;
            }
            i += 1;
        }
    }

    /// 应用任务已退出（Esc / 崩溃）时回收窗口槽，避免桌面留一个空壳。
    pub fn 清理已退出(&mut self) {
        let mut i = 0;
        while i < self.用量 {
            let 号 = self.项[i].号;
            let tid = 运行时::窗口任务(号);
            // 外部（任务管理器 / 标题栏关闭）把内核状态置成"请求关闭"时也要回收，
            // 哪怕 tid 还没被认领（槽刚建就关）或应用已经退出。
            let 已关 = 运行时::窗口状态(号) == 运行时::窗口请求关闭;
            if 已关 || (tid != 0 && !运行时::任务存活(tid)) {
                self.移除末(号);
                continue;
            }
            i += 1;
        }
    }

    fn 下一个层级(&mut self) -> u32 {
        let v = self.层级计数;
        self.层级计数 = self.层级计数.wrapping_add(1).max(1);
        v
    }

    fn 置顶(&mut self, i: usize) {
        self.项[i].层级 = self.下一个层级();
        let 号 = self.项[i].号;
        self.焦点 = 号;
        运行时::窗口设焦点(号);
    }

    /// 命中：可见窗口里层级最高、且盒包含该点。
    fn 命中(&self, p: 点) -> Option<usize> {
        let mut 最优 = None;
        let mut 最高 = 0u32;
        let mut i = 0;
        while i < self.用量 {
            let w = &self.项[i];
            if !w.最小化 && w.盒().包含(p) && (最优.is_none() || w.层级 > 最高) {
                最优 = Some(i);
                最高 = w.层级;
            }
            i += 1;
        }
        最优
    }

    fn 键命中(&self, w: &窗口项, p: 点) -> Option<u32> {
        if p.y < w.y || p.y >= w.y + 标题高 as i32 {
            return None;
        }
        let 右 = w.x + w.宽 as i32;
        let 段 = [(0u32, 右 - (键宽 + 键隙) * 3), (1, 右 - (键宽 + 键隙) * 2), (2, 右 - (键宽 + 键隙))];
        for (键, 起) in 段 {
            if p.x >= 起 && p.x < 起 + 键宽 && p.y >= w.y + 5 && p.y < w.y + 5 + 键宽 {
                return Some(键);
            }
        }
        None
    }

    /// 执行标题栏三键（与 Windows 11 一致，从左到右）：
    /// 0=最小化(黄/横线) 1=最大化·还原(绿/方框) 2=关闭(红/叉)。
    fn 执行键(&mut self, i: usize, 键: u32, 屏: 尺寸) {
        let 号 = self.项[i].号;
        match 键 {
            0 => {
                self.项[i].最小化 = true;
                运行时::窗口设状态(号, 运行时::窗口最小化);
                if self.焦点 == 号 {
                    self.焦点 = 无号;
                }
            }
            1 => {
                if self.项[i].最大化 {
                    let (x, y, w, h) = self.项[i].还原;
                    self.项[i].x = x;
                    self.项[i].y = y;
                    self.项[i].宽 = w;
                    self.项[i].高 = h;
                    self.项[i].最大化 = false;
                } else {
                    self.项[i].还原 = (self.项[i].x, self.项[i].y, self.项[i].宽, self.项[i].高);
                    let 工作高 = 屏.高.saturating_sub(任务栏高);
                    self.项[i].x = 0;
                    self.项[i].y = 0;
                    self.项[i].宽 = 屏.宽;
                    self.项[i].高 = 工作高;
                    self.项[i].最大化 = true;
                }
                self.同步几何(i);
            }
            _ => {
                运行时::窗口设状态(号, 运行时::窗口请求关闭);
                self.移除末(号);
            }
        }
    }

    /// Windows 11 风格三键图案：1px 白色线条，居中画在色块上。
    /// 0=最小化(底部横线) 1=最大化(方框) 2=关闭(叉)。
    fn 画键图案(画布: &mut dyn 画布, 盒: 矩形, 序: usize) {
        let 线 = 颜色::rgba(255, 255, 255, 240);
        let s = ((盒.宽 as i32).min(盒.高 as i32) / 2 - 4).max(2);
        let cx = 盒.x + 盒.宽 as i32 / 2;
        let cy = 盒.y + 盒.高 as i32 / 2;
        let 长 = (s * 2 + 1) as u32;
        match 序 {
            0 => {
                画布.填矩形(矩形::新(cx - s, cy + s - 1, 长, 1), 线);
            }
            1 => {
                画布.填矩形(矩形::新(cx - s, cy - s, 长, 1), 线);
                画布.填矩形(矩形::新(cx - s, cy + s, 长, 1), 线);
                画布.填矩形(矩形::新(cx - s, cy - s, 1, 长), 线);
                画布.填矩形(矩形::新(cx + s, cy - s, 1, 长), 线);
            }
            _ => {
                let mut i = -s;
                while i <= s {
                    画布.填矩形(矩形::新(cx + i, cy + i, 1, 1), 线);
                    画布.填矩形(矩形::新(cx + i, cy - i, 1, 1), 线);
                    i += 1;
                }
            }
        }
    }

    fn 同步几何(&self, i: usize) {
        let w = &self.项[i];
        运行时::窗口设几何(
            w.号,
            w.x,
            w.y + 标题高 as i32,
            w.宽,
            w.高.saturating_sub(标题高),
        );
    }

    /// 焦点窗口号（用于键盘事件路由）。
    pub fn 焦点(&self) -> u32 {
        self.焦点
    }

    /// 投递事件给焦点窗口，坐标换成客户区相对坐标。
    fn 投递(&self, 类型: u32, p: 点, 数据: u32) {
        if self.焦点 == 无号 {
            return;
        }
        let mut i = 0;
        while i < self.用量 {
            if self.项[i].号 == self.焦点 && !self.项[i].最小化 {
                let w = &self.项[i];
                运行时::窗口投递(
                    w.号,
                    类型,
                    p.x - w.x,
                    p.y - (w.y + 标题高 as i32),
                    数据,
                );
                return;
            }
            i += 1;
        }
    }

    /// 处理一个输入事件。返回 `true` = 桌面也需要处理；`false` = 已被窗口消费。
    pub fn 处理输入(&mut self, e: &事件, 屏: 尺寸) -> bool {
        match *e {
            事件::移动(p) => {
                if let Some((i, 起, 原, 缩放)) = self.拖动 {
                    let dx = p.x - 起.x;
                    let dy = p.y - 起.y;
                    let w = &mut self.项[i];
                    if 缩放 {
                        let 新宽 = (原.2 as i32 + dx).max(最小宽 as i32) as u32;
                        let 新高 = (原.3 as i32 + dy).max(最小高 as i32) as u32;
                        w.宽 = 新宽.min(屏.宽.saturating_sub(w.x.max(0) as u32));
                        w.高 = 新高.min(屏.高.saturating_sub(任务栏高).saturating_sub(w.y.max(0) as u32));
                    } else {
                        w.x = (原.0 + dx).max(0).min(屏.宽 as i32 - w.宽 as i32);
                        w.y = (原.1 + dy).max(0).min(屏.高 as i32 - 任务栏高 as i32 - w.高 as i32);
                    }
                    // 纯移动：共享槽同步 x/y（不改宽高，零分配、无布局变化）。
                    // 缩放：拖动过程中只更新本层窗口框，不把每帧中间几何写进共享槽；
                    // 合成按共享缓冲的实际布局尺寸做最近邻缩放预览，松手（抬起）时
                    // 再 `同步几何` 提交最终尺寸让应用一次性重排重绘，避免旧布局
                    // 缓冲被按新宽高逐行硬读造成扭曲变形，也免掉应用每帧重建。
                    if !缩放 {
                        self.同步几何(i);
                    }
                    return false;
                }
                if let Some(i) = self.命中(p) {
                    self.投递(运行时::事件移动, p, 0);
                    let _ = i;
                    false
                } else {
                    true
                }
            }
            事件::按下 { 位置: p, 键, 双击, .. } => {
                if let Some(i) = self.命中(p) {
                    self.置顶(i);
                    if let Some(键号) = self.键命中(&self.项[i], p) {
                        self.执行键(i, 键号, 屏);
                        self.拖动 = None;
                        return false;
                    }
                    let w = &self.项[i];
                    let 在标题 = p.y < w.y + 标题高 as i32;
                    let 在边缘 = p.x >= w.x + w.宽 as i32 - 8 || p.y >= w.y + w.高 as i32 - 8;
                    if 在标题 || 在边缘 {
                        self.拖动 = Some((i, p, (w.x, w.y, w.宽, w.高), 在边缘 && !在标题));
                        return false;
                    }
                    let 码 = match 键 { 按键::左 => 1, 按键::右 => 2, 按键::中 => 3 };
                    let 数据 = 码 | if 双击 { 0x100 } else { 0 };
                    self.投递(运行时::事件按下, p, 数据);
                    false
                } else {
                    self.焦点 = 无号;
                    self.拖动 = None;
                    true
                }
            }
            事件::抬起 { 位置: p, 键, .. } => {
                let 拖动中 = self.拖动;
                self.拖动 = None;
                if let Some((i, _, _, _)) = 拖动中 {
                    // 拖动中已每帧同步；松手再补一次保证最终几何落定。
                    self.同步几何(i);
                    return false;
                }
                if self.命中(p).is_some() {
                    let 码 = match 键 { 按键::左 => 1, 按键::右 => 2, 按键::中 => 3 };
                    self.投递(运行时::事件抬起, p, 码);
                    false
                } else {
                    true
                }
            }
            事件::键盘 { 码, 按下, .. } => {
                if self.焦点 != 无号 && 按下 {
                    let 数据 = (码 & 0xFFFF) | 0x10000;
                    self.投递(运行时::事件键盘, 点::新(0, 0), 数据);
                    false
                } else {
                    true
                }
            }
            事件::滚轮 { 位置: p, 增量, .. } => {
                if self.命中(p).is_some() {
                    self.投递(运行时::事件滚轮, p, (增量 as i32) as u32);
                    false
                } else {
                    true
                }
            }
            事件::离开 => true,
        }
    }

    /// 按 Z 序合成所有可见窗口（边框 + 标题栏三键 + 应用离屏内容）。
    pub fn 合成(&self, 画布: &mut dyn 画布) {
        // 8 个窗口以内，用插入排序定顺序，不分配。
        let mut 顺序 = [0usize; 最大窗口];
        let mut 数 = 0;
        let mut i = 0;
        while i < self.用量 {
            if !self.项[i].最小化 {
                let mut 位 = 数;
                while 位 > 0 && self.项[顺序[位 - 1]].层级 > self.项[i].层级 {
                    顺序[位] = 顺序[位 - 1];
                    位 -= 1;
                }
                顺序[位] = i;
                数 += 1;
            }
            i += 1;
        }

        let mut k = 0;
        while k < 数 {
            let w = &self.项[顺序[k]];
            let 盒 = w.盒();
            let 聚焦 = w.号 == self.焦点;

            // 圆角窗口：与 Windows 11 文件管理器 Mica 顶栏一致的半透明材质。
            // 旧实现先用不透明深色整块铺底，再叠蓝色标题栏，壁纸完全透不出来；
            // 现在只铺一层约 78% 不透明的深色底板（约 22% 透壁纸），顶栏同材质，
            // 仅用 1px 细边框和分隔线区分边界，聚焦态靠边框亮度体现。
            const 窗圆角: u32 = 12;
            if w.宽 > 2 && w.高 > 2 {
                运行时::填圆角矩形(
                    画布,
                    盒,
                    窗圆角,
                    颜色::rgba(24, 28, 38, 198),
                );
                let r = 窗圆角 as i32;
                let 边色 = if 聚焦 {
                    颜色::rgba(150, 165, 195, 110)
                } else {
                    颜色::rgba(110, 122, 145, 90)
                };
                画布.填矩形(
                    矩形::新(w.x + r, w.y, w.宽.saturating_sub(2 * 窗圆角), 1),
                    边色,
                );
                画布.填矩形(
                    矩形::新(w.x + r, w.y + w.高 as i32 - 1, w.宽.saturating_sub(2 * 窗圆角), 1),
                    边色,
                );
                画布.填矩形(
                    矩形::新(w.x, w.y + r, 1, w.高.saturating_sub(2 * 窗圆角)),
                    边色,
                );
                画布.填矩形(
                    矩形::新(w.x + w.宽 as i32 - 1, w.y + r, 1, w.高.saturating_sub(2 * 窗圆角)),
                    边色,
                );
                // 标题栏与内容区之间的一条细分隔线（取代蓝色高亮）。
                if w.高 > 标题高 + 2 {
                    画布.填矩形(
                        矩形::新(w.x + 1, w.y + 标题高 as i32 - 1, w.宽.saturating_sub(2), 1),
                        if 聚焦 {
                            颜色::rgba(255, 255, 255, 36)
                        } else {
                            颜色::rgba(255, 255, 255, 22)
                        },
                    );
                }
            }
            画布.文本(点::新(w.x + 22, w.y + 7), w.标题串(), 颜色::rgba(240, 242, 246, 255), 14);

            // 三键：最小化 / 最大化 / 关闭。
            let 右 = w.x + w.宽 as i32;
            let 三键 = [
                (右 - (键宽 + 键隙) * 3, 颜色::rgba(230, 186, 70, 255)),
                (右 - (键宽 + 键隙) * 2, 颜色::rgba(90, 190, 120, 255)),
                (右 - (键宽 + 键隙), 颜色::rgba(220, 90, 90, 255)),
            ];
            for (序, (bx, c)) in 三键.into_iter().enumerate() {
                let 键盒 = 矩形::新(bx, w.y + 5, 键宽 as u32, 键宽 as u32);
                运行时::填圆角矩形(画布, 键盒, 键宽 as u32 / 2, c);
                Self::画键图案(画布, 键盒, 序);
            }

            // 应用内容：按内容缓冲的实际布局尺寸合成。布局与当前内容盒一致时
            // 1:1 行拷贝；不同（缩放拖动中 / 应用尚未按新尺寸重绘）时做高质量
            // 重采样铺满内容盒 —— 绝不能按新宽高逐行硬读旧布局像素，否则画面
            // 会被错位解释成扭曲变形。
            let 内 = w.内容盒();
            let 已认领 = 运行时::窗口已认领(w.号);
            if let Some((字节, cw, ch)) = 运行时::窗口像素(w.号) {
                let n = (cw as usize) * (ch as usize);
                if cw > 0 && ch > 0 && 内.宽 > 0 && 内.高 > 0 && 字节.len() >= n * 4 {
                    let 像素 = unsafe {
                        core::slice::from_raw_parts(字节.as_ptr() as *const u32, n)
                    };
                    if cw == 内.宽 && ch == 内.高 {
                        // 按行拷贝并按窗口下圆角收缩左右，避免应用内容的方角盖掉外框。
                        let mut 行 = 0u32;
                        let 行数 = 内.高.min(ch);
                        while 行 < 行数 {
                            let 缩 = 运行时::底边圆角缩进(
                                w.宽,
                                w.高,
                                窗圆角,
                                标题高 as i32 + 行 as i32,
                            );
                            let 列 = 缩.min(cw);
                            let 宽 = cw.saturating_sub(缩.saturating_mul(2));
                            if 宽 > 0 {
                                let 起 = 行 as usize * cw as usize + 列 as usize;
                                if 起 + 宽 as usize <= 像素.len() {
                                    画布.拷贝(
                                        矩形::新(内.x + 列 as i32, 内.y + 行 as i32, 宽, 1),
                                        &像素[起..],
                                        cw,
                                    );
                                }
                            }
                            行 += 1;
                        }
                    } else {
                        // 缩放预览：缩小面积覆盖、放大双线性（预乘 alpha 加权），
                        // 按 256 像素一段拷贝避免大栈。
                        let mut 行 = 0u32;
                        while 行 < 内.高 {
                            let 缩 = 运行时::底边圆角缩进(
                                w.宽,
                                w.高,
                                窗圆角,
                                标题高 as i32 + 行 as i32,
                            );
                            let 列 = 缩.min(内.宽);
                            let 宽 = 内.宽.saturating_sub(缩.saturating_mul(2));
                            if 宽 > 0 {
                                let mut 已写 = 0u32;
                                while 已写 < 宽 {
                                    let 段 = (宽 - 已写).min(256);
                                    let mut 缓 = [0u32; 256];
                                    let mut k = 0u32;
                                    while k < 段 {
                                        let tx = 列 + 已写 + k;
                                        缓[k as usize] =
                                            采样ARGB(像素, cw, ch, tx, 行, 内.宽, 内.高);
                                        k += 1;
                                    }
                                    画布.拷贝(
                                        矩形::新(
                                            内.x + (列 + 已写) as i32,
                                            内.y + 行 as i32,
                                            段,
                                            1,
                                        ),
                                        &缓[..段 as usize],
                                        段,
                                    );
                                    已写 += 段;
                                }
                            }
                            行 += 1;
                        }
                    }
                }
            }
            if !已认领 {
                // 槽建好了但应用任务从未 claim：典型场景是从终端 `gui` 单核进
                // 桌面，BSP 主线不是调度任务，应用任务永远拿不到 CPU。别留纯黑，
                // 画一条能指明出路的提示。
                let mut 行 = 0u32;
                while 行 < 内.高 {
                    let 缩 = 运行时::底边圆角缩进(
                        w.宽,
                        w.高,
                        窗圆角,
                        标题高 as i32 + 行 as i32,
                    );
                    let 宽 = w.宽.saturating_sub(缩.saturating_mul(2));
                    if 宽 > 0 {
                        画布.填矩形(
                            矩形::新(内.x + 缩 as i32, 内.y + 行 as i32, 宽, 1),
                            颜色::rgba(26, 30, 40, 255),
                        );
                    }
                    行 += 1;
                }
                画布.文本(
                    点::新(内.x + 16, 内.y + 20),
                    "应用未启动",
                    颜色::rgba(240, 242, 246, 255),
                    16,
                );
                画布.文本(
                    点::新(内.x + 16, 内.y + 48),
                    "窗口任务未被调度，请查看串口日志",
                    颜色::rgba(168, 176, 188, 255),
                    13,
                );
            }
            运行时::窗口清脏(w.号);
            k += 1;
        }
    }
}
