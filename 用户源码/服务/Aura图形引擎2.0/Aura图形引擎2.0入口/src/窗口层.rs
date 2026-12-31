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
use aura_graphics_engine_2::图形材质::亚克力参数;
use aura_graphics_engine_2::图形渲染::画布;
use aura_graphics_engine_2::图形渲染::缩放::采样ARGB;
use aura_graphics_engine_2::图形行为::{事件, 按键};
use aura_graphics_engine_2::图形管理::鼠标::光标形状;
use aura_graphics_engine_2::应用包;
use aura_graphics_engine_2::引擎;
use aura_runtime_2 as 运行时;

/// 标题栏总高（含底部 1px 分隔线），与桌面内置窗口的 36px 饰件 + 分隔线一致。
pub const 标题高: u32 = 37;
const 最大窗口: usize = 8;
const 最小宽: u32 = 320;
const 最小高: u32 = 200;
/// 底部 Dock 占用的保留高度 = 胶囊高 68 + 离屏底边距 12。
const 任务栏高: u32 = 80;
/// 标题栏三键几何（与桌面内置窗口完全一致）：22×22 圆钮，右边距 6，间隔 26。
const 键边长: i32 = 22;
const 键半径: u16 = 11;
const 键右距: i32 = 6;
const 键上距: i32 = 7;
const 键间隔: i32 = 26;
/// 窗口边框缩放命中宽度（与桌面内置窗口一致：6px）。
const 边缘宽: i32 = 6;

// ---------- 窗口标题栏图标：从 `.aua` 包尾内嵌图标读取（通用规则，不认识应用名） ----------
const 图标边长: usize = 96;
const 图标字节: usize = 图标边长 * 图标边长 * 4;
static mut 窗口图标像素: [[u8; 图标字节]; 最大窗口] = [[0; 图标字节]; 最大窗口];
static mut 窗口图标号: [u32; 最大窗口] = [0; 最大窗口];
static mut 窗口图标规格: [(u32, u32); 最大窗口] = [(0, 0); 最大窗口];

/// 给窗口挑一个图标槽：优先同号槽，否则挑未被现存窗口占用的槽。
fn 选图标槽(号: u32, 活跃: &[u32]) -> usize {
    unsafe {
        let mut 备 = usize::MAX;
        let mut i = 0;
        while i < 最大窗口 {
            let 占 = 窗口图标号[i];
            if 占 == 号 {
                return i;
            }
            let mut 在用 = false;
            if 占 != 0 {
                let mut j = 0;
                while j < 活跃.len() {
                    if 活跃[j] == 占 {
                        在用 = true;
                        break;
                    }
                    j += 1;
                }
            }
            if !在用 && 备 == usize::MAX {
                备 = i;
            }
            i += 1;
        }
        备
    }
}

/// 读 `.aua` 包头元数据与包尾 BGRA 图标，存入指定槽；失败槽保持空。
fn 装窗口图标(槽: usize, 号: u32, 路径: &str) {
    if 槽 >= 最大窗口 {
        return;
    }
    unsafe {
        窗口图标号[槽] = 0;
        窗口图标规格[槽] = (0, 0);
    }
    let 路b = 路径.as_bytes();
    let mut 路c = [0u8; 162];
    if 路b.is_empty() || 路b.len() >= 路c.len() {
        return;
    }
    路c[..路b.len()].copy_from_slice(路b);
    let 串 = &路c[..=路b.len()];
    let 总长 = 运行时::文件长度(串) as usize;
    if 总长 < 16 {
        return;
    }
    let mut 头 = [0u8; 4096];
    let 读 = 运行时::读文件范围(串, 0, &mut 头);
    if 读 < 12 {
        return;
    }
    let Ok(包) = 应用包::包::解析(&头[..读]) else {
        return;
    };
    let Some(规格) = 包.元数据().图标资源 else {
        return;
    };
    if 规格.宽 == 0
        || 规格.高 == 0
        || 规格.宽 as usize > 图标边长
        || 规格.高 as usize > 图标边长
    {
        return;
    }
    let Some(字节数) = 规格.字节数() else {
        return;
    };
    if 字节数 == 0 || 总长 <= 字节数 {
        return;
    }
    let 偏移 = (总长 - 字节数) as u32;
    unsafe {
        let 像素 = &mut *core::ptr::addr_of_mut!(窗口图标像素[槽]);
        if 运行时::读文件范围(串, 偏移, &mut 像素[..字节数]) == 字节数 {
            窗口图标规格[槽] = (规格.宽, 规格.高);
            窗口图标号[槽] = 号;
        }
    }
}

/// 取某窗口的标题栏图标：返回 (BGRA 像素, 宽, 高)。
fn 取窗口图标(号: u32) -> Option<(&'static [u8], u32, u32)> {
    unsafe {
        let mut i = 0;
        while i < 最大窗口 {
            if 窗口图标号[i] == 号 {
                let (宽, 高) = 窗口图标规格[i];
                if 宽 > 0 && 高 > 0 {
                    let 长 = (宽 as usize) * (高 as usize) * 4;
                    if 长 <= 图标字节 {
                        let p = core::ptr::addr_of!(窗口图标像素[i]) as *const u8;
                        return Some((core::slice::from_raw_parts(p, 长), 宽, 高));
                    }
                }
            }
            i += 1;
        }
    }
    None
}

const 无号: u32 = u32::MAX;

/// 矩形四周均匀外扩（负边收缩）。
fn 外扩盒(盒: 矩形, 边: i32) -> 矩形 {
    矩形::新(
        盒.x - 边,
        盒.y - 边,
        (盒.宽 as i32 + 边 * 2).max(1) as u32,
        (盒.高 as i32 + 边 * 2).max(1) as u32,
    )
}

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
    /// 拖动/缩放会话：索引、按下点、原始几何、模式掩码（0=移动；2左 4右 8上 16下=边框缩放）。
    拖动: Option<(usize, 点, (i32, i32, u32, u32), u8)>,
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
                // 液态玻璃窗口的投影/模糊带会外扩到窗口盒之外，几何变化时
                // 旧/新位置都要按外扩区标脏，否则移动的窗会留下残影圈；
                // 浅色/深色主题窗口新增了外阴影，同样按阴影响范围外扩。
                let 影扩 = if 运行时::取键(运行时::键主题) == 2 {
                    运行时::液态玻璃外扩
                } else {
                    40
                };
                for i in 0..self.用量 {
                    let a = &self.上次项[i];
                    let b = &self.项[i];
                    if a.x != b.x || a.y != b.y || a.宽 != b.宽 || a.高 != b.高 {
                        if !a.最小化 {
                            目标引擎.标记脏(外扩盒(a.盒(), 影扩));
                            有脏 = true;
                        }
                        if !b.最小化 {
                            目标引擎.标记脏(外扩盒(b.盒(), 影扩));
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
            self.退焦(号);
        } else {
            self.置顶(i);
        }
        true
    }

    /// 当前窗口隐藏/最小化后，把焦点交给层级最高的其它可见窗口（与内置窗口一致）。
    fn 退焦(&mut self, 排除号: u32) {
        let mut 新焦 = 无号;
        let mut 最高 = 0u32;
        let mut i = 0;
        while i < self.用量 {
            let w = &self.项[i];
            if w.号 != 排除号 && !w.最小化 && (新焦 == 无号 || w.层级 > 最高) {
                新焦 = w.号;
                最高 = w.层级;
            }
            i += 1;
        }
        self.焦点 = 新焦;
        if 新焦 != 无号 {
            运行时::窗口设焦点(新焦);
        }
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
        // 标题栏左侧图标：从应用包内嵌图标读入（失败则只画文字，与旧行为兼容）。
        let mut 活跃 = [0u32; 最大窗口];
        let mut 活数 = 0usize;
        let mut ii = 0usize;
        while ii < self.用量 {
            if self.项[ii].号 != 号 {
                活跃[活数] = self.项[ii].号;
                活数 += 1;
            }
            ii += 1;
        }
        let 槽 = 选图标槽(号, &活跃[..活数]);
        装窗口图标(槽, 号, 路径);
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
        if p.y < w.y + 键上距 || p.y >= w.y + 键上距 + 键边长 {
            return None;
        }
        let 右 = w.x + w.宽 as i32 - 键右距;
        let 圆心y = w.y + 键上距 + 键边长 / 2;
        let dy = p.y - 圆心y;
        let r2 = (键边长 / 2) * (键边长 / 2);
        // 从左到右：最小化(黄) / 最大化·还原(绿) / 关闭(红)。
        let 圆心x = [
            右 - 键间隔 * 2 - 键边长 / 2,
            右 - 键间隔 - 键边长 / 2,
            右 - 键边长 / 2,
        ];
        for (键, cx) in 圆心x.into_iter().enumerate() {
            let dx = p.x - cx;
            if dx * dx + dy * dy <= r2 {
                return Some(键 as u32);
            }
        }
        None
    }

    /// 最大化 / 还原切换（标题栏按钮、双击顶栏、拖动吸附共用）。
    fn 切换最大化(&mut self, i: usize, 屏: 尺寸) {
        if self.项[i].最大化 {
            let (x, y, w, h) = self.项[i].还原;
            self.项[i].x = x;
            self.项[i].y = y;
            self.项[i].宽 = w;
            self.项[i].高 = h;
            self.项[i].最大化 = false;
        } else {
            let 工作高 = 屏.高.saturating_sub(任务栏高).max(最小高);
            self.项[i].还原 = (self.项[i].x, self.项[i].y, self.项[i].宽, self.项[i].高);
            self.项[i].x = 0;
            self.项[i].y = 0;
            self.项[i].宽 = 屏.宽;
            self.项[i].高 = 工作高;
            self.项[i].最大化 = true;
        }
        self.拖动 = None;
        self.同步几何(i);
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
                    self.退焦(号);
                }
            }
            1 => {
                self.切换最大化(i, 屏);
            }
            _ => {
                运行时::窗口设状态(号, 运行时::窗口请求关闭);
                self.移除末(号);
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

    /// 指针位置对应的窗口光标形状；未命中任何窗口返回 None（交给桌面 UI）。
    pub fn 光标形状(&self, p: 点) -> Option<光标形状> {
        if let Some((i, _, _, 模)) = self.拖动 {
            if i >= self.用量 {
                return None;
            }
            if 模 == 0 {
                return Some(光标形状::移动);
            }
            let 横 = 模 & (2 | 4) != 0;
            let 纵 = 模 & (8 | 16) != 0;
            return Some(match (横, 纵) {
                (true, true) => 光标形状::对角线缩放,
                (true, false) => 光标形状::水平缩放,
                _ => 光标形状::垂直缩放,
            });
        }
        let i = self.命中(p)?;
        let w = &self.项[i];
        if self.键命中(w, p).is_some() {
            return Some(光标形状::链接);
        }
        let 在标题 = p.y < w.y + 标题高 as i32;
        if 在标题 {
            return Some(光标形状::移动);
        }
        if !w.最大化 {
            let 左 = p.x < w.x + 边缘宽;
            let 右 = p.x >= w.x + w.宽 as i32 - 边缘宽;
            let 下 = p.y >= w.y + w.高 as i32 - 边缘宽;
            if 左 || 右 || 下 {
                return Some(if (左 || 右) && 下 {
                    光标形状::对角线缩放
                } else if 左 || 右 {
                    光标形状::水平缩放
                } else {
                    光标形状::垂直缩放
                });
            }
        }
        Some(光标形状::箭头)
    }

    /// 焦点窗口号（用于键盘事件路由）。
    pub fn 焦点(&self) -> u32 {
        self.焦点
    }

    /// 是否正在进行窗口拖动/缩放会话（期间指针经过桌面层也不打断）。
    pub fn 交互中(&self) -> bool {
        self.拖动.is_some()
    }

    /// 清除外部窗口焦点（桌面内置窗口/系统浮层被激活时调用）。
    pub fn 失焦(&mut self) {
        self.焦点 = 无号;
        self.拖动 = None;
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
                if let Some((i, 起, 原, 模)) = self.拖动 {
                    if i >= self.用量 {
                        self.拖动 = None;
                        return true;
                    }
                    let dx = p.x - 起.x;
                    let dy = p.y - 起.y;
                    if 模 != 0 {
                        /* 四边/四角缩放：与内置窗口一致，左/上拖动时用右/下减新尺寸，避免漂移。 */
                        let 工宽 = 屏.宽 as i32;
                        let 工高 = 屏.高.saturating_sub(任务栏高).max(最小高) as i32;
                        let 右 = 原.0 + 原.2 as i32;
                        let 下 = 原.1 + 原.3 as i32;
                        let mut x = 原.0;
                        let mut y = 原.1;
                        let mut w = 原.2 as i32;
                        let mut h = 原.3 as i32;
                        if 模 & 2 != 0 {
                            x = (原.0 + dx).clamp(0, (右 - 最小宽 as i32).max(0));
                            w = 右 - x;
                        }
                        if 模 & 4 != 0 {
                            w = (原.2 as i32 + dx).clamp(最小宽 as i32, (工宽 - 原.0).max(最小宽 as i32));
                        }
                        if 模 & 8 != 0 {
                            y = (原.1 + dy).clamp(0, (下 - 最小高 as i32).max(0));
                            h = 下 - y;
                        }
                        if 模 & 16 != 0 {
                            h = (原.3 as i32 + dy).clamp(最小高 as i32, (工高 - 原.1).max(最小高 as i32));
                        }
                        let 项 = &mut self.项[i];
                        项.x = x;
                        项.y = y;
                        项.宽 = w.max(最小宽 as i32) as u32;
                        项.高 = h.max(最小高 as i32) as u32;
                        // 缩放中不同步共享槽，松手再提交最终尺寸（沿用既有预览语义）。
                        return false;
                    }
                    if self.项[i].最大化 {
                        /* 最大化时按住顶栏下拽：超过阈值还原普通尺寸并保持抓取点跟手（与内置窗口一致）。 */
                        if dy < 8 {
                            return false;
                        }
                        let 还原 = self.项[i].还原;
                        let 原宽 = (原.2 as i32).max(1);
                        let 原高 = (原.3 as i32).max(1);
                        let 抓取x = (起.x - 原.0).clamp(0, 原宽);
                        let 抓取y = (起.y - 原.1).clamp(0, 标题高 as i32);
                        let 新宽 = 还原.2.max(最小宽);
                        let 新高 = 还原.3.max(最小高);
                        let 新x = p.x - (抓取x * 新宽 as i32) / 原宽;
                        let 新y = p.y - (抓取y * 新高 as i32) / 原高;
                        let 工作高 = 屏.高.saturating_sub(任务栏高).max(最小高) as i32;
                        let 新y2 = 新y.clamp(0, (工作高 - 30).max(0));
                        let 新x2 = 新x.clamp(
                            (120 - 新宽 as i32).min(屏.宽 as i32 - 120),
                            (屏.宽 as i32 - 120).max(0),
                        );
                        let 框 = (新x2, 新y2, 新宽, 新高);
                        let 项 = &mut self.项[i];
                        项.最大化 = false;
                        项.x = 框.0;
                        项.y = 框.1;
                        项.宽 = 框.2;
                        项.高 = 框.3;
                        项.还原 = 框;
                        self.拖动 = Some((i, p, 框, 0));
                        self.同步几何(i);
                        return false;
                    }
                    /* 移动：只允许部分离开屏幕，但标题栏始终保留可抓取区域。 */
                    let w = &mut self.项[i];
                    w.x = (原.0 + dx).max(0).min(屏.宽 as i32 - w.宽 as i32);
                    w.y = (原.1 + dy).max(0).min(屏.高 as i32 - 任务栏高 as i32 - w.高 as i32);
                    // 纯移动：共享槽同步 x/y（不改宽高，零分配、无布局变化）。
                    self.同步几何(i);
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
                    let (在标题, 几何, 已最大) = {
                        let w = &self.项[i];
                        (
                            p.y < w.y + 标题高 as i32,
                            (w.x, w.y, w.宽, w.高),
                            w.最大化,
                        )
                    };
                    if 在标题 && 双击 {
                        self.切换最大化(i, 屏);
                        return false;
                    }
                    let mut 边模 = 0u8;
                    if !已最大 {
                        if p.x - 几何.0 < 边缘宽 {
                            边模 |= 2;
                        } else if 几何.0 + 几何.2 as i32 - p.x <= 边缘宽 {
                            边模 |= 4;
                        }
                        if !在标题 {
                            if p.y - 几何.1 < 边缘宽 {
                                边模 |= 8;
                            } else if 几何.1 + 几何.3 as i32 - p.y <= 边缘宽 {
                                边模 |= 16;
                            }
                        }
                    }
                    if 边模 != 0 || 在标题 {
                        self.拖动 = Some((i, p, 几何, 边模));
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
                if let Some((i, _, 原, 模)) = 拖动中 {
                    if i >= self.用量 {
                        return false;
                    }
                    if 模 != 0 {
                        // 缩放：拖动中只预览，松手一次性提交最终几何。
                        self.同步几何(i);
                        return false;
                    }
                    /* 标题栏拖动松手吸附（与桌面内置窗口一致）：
                       撞屏幕上边 → 最大化；撞左/右边 → 半屏贴靠。 */
                    let 移过 = self.项[i].x != 原.0 || self.项[i].y != 原.1;
                    if 移过 {
                        let 工宽 = 屏.宽;
                        let 工高 = 屏.高.saturating_sub(任务栏高).max(最小高);
                        let 吸附 = if p.y <= 3 {
                            Some((0i32, 0i32, 工宽, 工高, true))
                        } else if p.x <= 3 {
                            Some((0i32, 0i32, 工宽 / 2, 工高, false))
                        } else if p.x >= 工宽 as i32 - 3 {
                            Some(((工宽 / 2) as i32, 0i32, 工宽 - 工宽 / 2, 工高, false))
                        } else {
                            None
                        };
                        if let Some((x, y, w, h, 最大)) = 吸附 {
                            let 项 = &mut self.项[i];
                            项.还原 = 原;
                            项.x = x;
                            项.y = y;
                            项.宽 = w.max(最小宽);
                            项.高 = h.max(最小高);
                            项.最大化 = 最大;
                        }
                    }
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

            // 窗口饰件与桌面内置窗口（画内置）完全一致：
            // 同一套主题材质、标题栏高度、左侧 24px 应用图标、22px 圆钮与分隔线。
            const 窗圆角: u32 = 12;
            let 主题号 = 运行时::取键(运行时::键主题);
            let 浅色 = 主题号 == 0;
            let 文字色 = if 浅色 {
                颜色::从ARGB(0xFF1F1F1F)
            } else {
                颜色::从ARGB(0xFFFFFFFF)
            };
            let 次要色 = if 浅色 {
                颜色::从ARGB(0xFF707070)
            } else {
                颜色::从ARGB(0xFFB0B0B0)
            };
            let 菜单底 = if 浅色 {
                颜色::从ARGB(0xFFF5F5F5)
            } else {
                颜色::从ARGB(0xFF282828)
            };
            let 线色 = if 浅色 {
                颜色::从ARGB(0xFFC8C8C8)
            } else {
                颜色::从ARGB(0xFF404040)
            };
            if w.宽 > 2 && w.高 > 2 {
                match 主题号 {
                    2 => {
                        画布.液态玻璃(盒, 窗圆角 as u16, true);
                    }
                    3 => {
                        画布.毛玻璃(盒, 窗圆角 as u16, 8, 颜色::rgba(25, 33, 49, 148));
                    }
                    4 => {
                        画布.亚克力(
                            盒,
                            窗圆角 as u16,
                            亚克力参数 {
                                半径: 14,
                                色调: 颜色::rgba(18, 26, 44, 122),
                                饱和度: 118,
                                亮度: 104,
                                噪点: 12,
                                种子: 11,
                            },
                        );
                    }
                    _ => {
                        画布.填圆角矩形(盒, 窗圆角 as u16, 菜单底.不透明(0xF4), 盒);
                        画布.描边圆角矩形(盒, 窗圆角 as u16, 1, 线色.不透明(0xD0), 盒);
                    }
                }
            }
            let mut 标题x = w.x + 22;
            if let Some((源, 宽, 高)) = 取窗口图标(w.号) {
                画布.图标(矩形::新(w.x + 16, w.y + 6, 24, 24), 源, 宽, 高);
                标题x = w.x + 46;
            }
            画布.文本(点::新(标题x, w.y + 9), w.标题串(), 文字色, 15);
            // 三键：最小化 / 最大化 / 关闭（22×22 圆钮，手绘白色矢量图案）。
            let 右 = w.x + w.宽 as i32 - 键右距;
            let 键y = w.y + 键上距;
            let 色 = [
                颜色::从ARGB(0xFFE6BA46),
                颜色::从ARGB(0xFF5ABE78),
                颜色::从ARGB(0xFFDC5A5A),
            ];
            let 键x = [右 - 键间隔 * 2 - 键边长, 右 - 键间隔 - 键边长, 右 - 键边长];
            let mut 序 = 0usize;
            while 序 < 3 {
                画布.填圆角矩形(
                    矩形::新(键x[序], 键y, 键边长 as u32, 键边长 as u32),
                    键半径,
                    色[序],
                    矩形::新(键x[序], 键y, 键边长 as u32, 键边长 as u32),
                );
                序 += 1;
            }
            let 键字色 = 颜色::rgba(255, 255, 255, 235);
            let mut 序 = 0usize;
            while 序 < 3 {
                let 中x = 键x[序] + 键边长 / 2;
                let 中y = 键y + 键边长 / 2;
                match 序 {
                    0 => {
                        画布.填矩形(矩形::新(中x - 5, 中y, 10, 2), 键字色);
                    }
                    1 => {
                        画布.填矩形(矩形::新(中x - 5, 中y - 5, 10, 2), 键字色);
                        画布.填矩形(矩形::新(中x - 5, 中y + 3, 10, 2), 键字色);
                        画布.填矩形(矩形::新(中x - 5, 中y - 5, 2, 10), 键字色);
                        画布.填矩形(矩形::新(中x + 3, 中y - 5, 2, 10), 键字色);
                    }
                    _ => {
                        let mut d = -4i32;
                        while d <= 4 {
                            画布.填矩形(矩形::新(中x + d - 1, 中y + d - 1, 2, 2), 键字色);
                            画布.填矩形(矩形::新(中x + d - 1, 中y - d - 1, 2, 2), 键字色);
                            d += 1;
                        }
                    }
                }
                序 += 1;
            }
            if w.宽 > 24 && w.高 > 标题高 {
                画布.填矩形(
                    矩形::新(w.x + 12, w.y + 标题高 as i32 - 1, w.宽.saturating_sub(24), 1),
                    次要色.不透明(0x50),
                );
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
                                    画布.拷贝混合(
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
                                    画布.拷贝混合(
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
