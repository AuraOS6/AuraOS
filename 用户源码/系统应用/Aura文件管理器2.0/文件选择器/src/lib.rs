//! 文件管理器的外挂式位置选择器（独立 crate，随 `Aura文件管理器2.0` 一起维护）。
//! 打开时从家目录/给定起点现场列出 VFS，点击目录进入，
//! 点击文件返回绝对路径；支持“打开文件”“选择壁纸位置”“选择目录”三种用途。
//! 外观跟桌面主题走：配色由调用方通过 `皮肤` 传入，布局对齐文件管理器
//! （地址栏 + 左侧常用位置 + 右侧图标网格 + 底部操作条）。
#![no_std]
#![allow(non_snake_case)]

use aura_graphics_engine_2::图形渲染::画布;
use aura_graphics_engine_2::图形结构::{点, 矩形};
use aura_graphics_engine_2::图形样式::颜色;
use aura_graphics_engine_2::文本;
use aura_runtime_2 as 运行时;

pub const 打开文件: u8 = 0;
pub const 选择壁纸位置: u8 = 1;
/// 通用「选文件夹」：只列目录，确认返回当前文件夹（安装位置等场景）。
pub const 选择目录: u8 = 2;
const 最多项: usize = 32;

/// 弹层配色：由桌面按当前主题/强调色填好。
#[derive(Clone, Copy)]
pub struct 皮肤 {
    pub 底: 颜色,
    pub 边: 颜色,
    pub 主: 颜色,
    pub 次: 颜色,
    pub 亮: 颜色,
    pub 卡: 颜色,
    pub 遮罩: 颜色,
}

impl 皮肤 {
    /// 深色兜底（调用方没传时也能画）。
    pub const fn 默认() -> Self {
        Self {
            底: 颜色::从ARGB(0xF2282828),
            边: 颜色::从ARGB(0xC0505050),
            主: 颜色::从ARGB(0xFFFFFFFF),
            次: 颜色::从ARGB(0xFFB0B0B0),
            亮: 颜色::从ARGB(0xFF2F8BFF),
            卡: 颜色::从ARGB(0x603A3A3A),
            遮罩: 颜色::rgba(0, 0, 0, 120),
        }
    }
}

pub enum 选择 {
    无,
    取消,
    文件(文本<192>),
    目录(文本<192>),
}

/// 左侧常用位置（与文件管理器的导航栏同一批落点）。
const 快捷名: [&str; 5] = ["根目录", "用户目录", "桌面", "应用", "安装包"];
const 快捷路: [&str; 5] = ["/", "/usr/root", "/usr/root/zm", "/run", "/run/安装包"];

pub struct 文件选择器 {
    开: bool,
    模式: u8,
    目录: 文本<192>,
    项: [文本<72>; 最多项],
    是目录: [bool; 最多项],
    数: usize,
    滚: usize,
}

impl 文件选择器 {
    pub const fn 新建() -> Self {
        Self {
            开: false,
            模式: 打开文件,
            目录: 文本::空(),
            项: [文本::空(); 最多项],
            是目录: [false; 最多项],
            数: 0,
            滚: 0,
        }
    }
    pub fn 已打开(&self) -> bool { self.开 }
    pub fn 当前目录(&self) -> &str { self.目录.取() }
    pub fn 关闭(&mut self) { self.开 = false; }

    fn 家目录() -> 文本<192> {
        let mut 出: 文本<192> = 文本::空();
        unsafe {
            let p = 运行时::家目录();
            if !p.is_null() {
                let mut n = 0usize;
                while n < 150 && *p.add(n) != 0 { let _ = 出.追加(*p.add(n) as char); n += 1; }
            }
        }
        if 出.为空() { let _ = 出.追加_str("/usr/root"); }
        出
    }

    pub fn 打开(&mut self, 起始: &str, 模式: u8) {
        self.模式 = 模式;
        self.开 = true;
        self.目录 = 文本::空();
        if !起始.is_empty() { let _ = self.目录.设(起始); }
        if self.目录.为空() { self.目录 = Self::家目录(); }
        self.刷新区();
    }

    fn 刷新区(&mut self) {
        self.滚 = 0;
        self.刷新();
    }

    fn 刷新(&mut self) {
        let mut 项: [文本<72>; 最多项] = [文本::空(); 最多项];
        let mut 目录表: [bool; 最多项] = [false; 最多项];
        let mut n = 0usize;
        let 路径 = self.目录;
        let pb = 路径.取().as_bytes();
        let mut 路 = [0u8; 193];
        let 长 = pb.len().min(191);
        路[..长].copy_from_slice(&pb[..长]);
        路[长] = 0;
        let 数 = &mut n;
        let 项表 = &mut 项;
        let 目录标志 = &mut 目录表;
        let 过滤壁纸 = self.模式 == 选择壁纸位置;
        let 只目录 = self.模式 == 选择目录;
        运行时::列目录(&路[..=长], &mut |名: &str, 是目录: bool| {
            if *数 >= 最多项 || 名 == "." || 名.is_empty() { return; }
            if 只目录 && !是目录 { return; }
            if !是目录 && 过滤壁纸 {
                let b = 名.as_bytes();
                if b.len() < 4 || b[b.len() - 1].to_ascii_lowercase() != b'g'
                    || b[b.len() - 3].to_ascii_lowercase() != b'p' || b[b.len() - 2] != b'n' { return; }
            }
            if 项表[*数].设(名) { 目录标志[*数] = 是目录; *数 += 1; }
        });
        self.项 = 项; self.是目录 = 目录表; self.数 = n;
    }

    fn 进入(&mut self, 名: &str) {
        if 名 == ".." {
            let 原 = self.目录;
            let s = 原.取().trim_end_matches('/');
            let 上 = match s.rfind('/') { Some(0) => "/", Some(k) => &s[..k], None => "/" };
            let mut 新: 文本<192> = 文本::空();
            if 新.设(上) { self.目录 = 新; }
        } else {
            let mut 新 = self.目录;
            if !新.取().ends_with('/') { let _ = 新.追加('/'); }
            if !新.追加_str(名) { return; }
            self.目录 = 新;
        }
        self.刷新区();
    }

    /// 滚轮：内容超出网格时按行滚动。
    pub fn 滚动(&mut self, 增量: i16) {
        if !self.开 || 增量 == 0 { return; }
        if 增量 < 0 {
            self.滚 = self.滚.saturating_sub((-增量) as usize);
        } else {
            self.滚 = (self.滚 + 增量 as usize).min(self.数.saturating_sub(1));
        }
    }

    pub fn 处理键盘(&mut self, 码: u32) -> 选择 {
        if !self.开 { return 选择::无; }
        if 码 == 27 { self.开 = false; return 选择::取消; }
        if 码 == 8 && self.目录.取() != "/" {
            self.进入("..");
        } else if (码 == 13 || 码 == 10) && self.模式 != 打开文件 {
            self.开 = false;
            return 选择::目录(self.目录);
        }
        选择::无
    }

    pub fn 处理按下(&mut self, p: 点, 屏宽: u32, 屏高: u32) -> 选择 {
        if !self.开 { return 选择::无; }
        let 面 = 面板盒(屏宽, 屏高);
        if !面.包含(p) { self.开 = false; return 选择::取消; }
        if 上级钮(面).包含(p) { self.进入(".."); return 选择::无; }
        if self.模式 != 打开文件 && 确认钮(面).包含(p) {
            self.开 = false;
            return 选择::目录(self.目录);
        }
        if 取消钮(面).包含(p) { self.开 = false; return 选择::取消; }
        for i in 0..快捷名.len() {
            if 侧项(面, i).包含(p) {
                let mut 新: 文本<192> = 文本::空();
                if 新.设(快捷路[i]) { self.目录 = 新; self.刷新区(); }
                return 选择::无;
            }
        }
        let 区 = 主区(面);
        if !区.包含(p) { return 选择::无; }
        let 列 = 网格列数(面);
        let 可见 = 列 * 网格行数(面);
        let 起 = self.滚.min(self.数.saturating_sub(1));
        for k in 0..可见 {
            let i = 起 + k;
            if i >= self.数 { break; }
            if 格盒(区, k, 列).包含(p) {
                let 名暂 = self.项[i];
                let 名 = 名暂.取();
                if self.是目录[i] { self.进入(名); return 选择::无; }
                let mut 全 = self.目录;
                if !全.取().ends_with('/') { let _ = 全.追加('/'); }
                if 全.追加_str(名) { self.开 = false; return 选择::文件(全); }
                return 选择::无;
            }
        }
        选择::无
    }

    pub fn 绘制(&self, 目标: &mut dyn 画布, 宽: u32, 高: u32, 皮: &皮肤) {
        if !self.开 || 宽 == 0 || 高 == 0 { return; }
        目标.填矩形(矩形::新(0, 0, 宽, 高), 皮.遮罩);
        let 面 = 面板盒(宽, 高);
        运行时::填圆角矩形(目标, 面, 13, 皮.边);
        运行时::填圆角矩形(
            目标,
            矩形::新(面.x + 1, 面.y + 1, 面.宽.saturating_sub(2), 面.高.saturating_sub(2)),
            12,
            皮.底,
        );
        /* 标题 + 地址栏：与文件管理器同一条顶部信息带。 */
        let 题 = match self.模式 {
            选择壁纸位置 => "选择壁纸位置",
            选择目录 => "选择安装位置",
            _ => "打开本地文件",
        };
        目标.文本(点::新(面.x + 20, 面.y + 14), 题, 皮.主, 17);
        let 上 = 上级钮(面);
        填圆角(目标, 上, 8, 皮.卡);
        画上箭头(目标, 上.x + 上.宽 as i32 / 2, 上.y + 上.高 as i32 / 2, 皮.主);
        let 栏 = 地址栏(面);
        填圆角(目标, 栏, 8, 皮.卡);
        let mut 路面: 文本<192> = 文本::空();
        路面.追加_str("/");
        if self.目录.取() != "/" {
            for 段 in self.目录.取().split('/') {
                if !段.is_empty() {
                    if !路面.追加_str("  ›  ") || !路面.追加_str(段) { break; }
                }
            }
        }
        目标.文本(点::新(栏.x + 12, 栏.y + 7), 路面.取(), 皮.主, 14);
        目标.填矩形(矩形::新(面.x + 16, 面.y + 84, 面.宽.saturating_sub(32), 1), 皮.边);

        /* 左侧常用位置：选中项用强调色淡底。 */
        let 侧 = 侧栏(面);
        填圆角(目标, 侧, 10, 皮.卡);
        for i in 0..快捷名.len() {
            let 项 = 侧项(面, i);
            if 同路径(self.目录.取(), 快捷路[i]) {
                填圆角(目标, 项, 8, 皮.亮.不透明(0x50));
            }
            画文件夹(目标, 项.x + 10, 项.y + 3, 22);
            目标.文本(点::新(项.x + 42, 项.y + 6), 快捷名[i], 皮.主, 14);
        }

        /* 右侧目录网格：黄色文件夹图标 + 居中名称，和文件管理器一致。 */
        let 区 = 主区(面);
        填圆角(目标, 区, 10, 皮.卡);
        let 列 = 网格列数(面);
        let 行 = 网格行数(面);
        let 可见 = 列 * 行;
        let 起 = self.滚.min(self.数.saturating_sub(1));
        let mut k = 0usize;
        while k < 可见 {
            let i = 起 + k;
            if i >= self.数 { break; }
            let b = 格盒(区, k, 列);
            let 名 = self.项[i].取();
            画文件夹(目标, b.x + (b.宽 as i32 - 32) / 2, b.y + 10, 32);
            let mut 显: 文本<80> = 文本::空();
            贴合(&mut 显, 名, b.宽 as i32 - 8);
            目标.文本(点::新(b.x + 4, b.y + 50), 显.取(), 皮.主, 13);
            k += 1;
        }
        if self.数 == 0 {
            目标.文本(点::新(区.x + 16, 区.y + 16), "此文件夹为空", 皮.次, 14);
        }
        /* 底部：确认/取消 + 提示，按钮沿用桌面的强调色。 */
        let 确 = 确认钮(面);
        if self.模式 != 打开文件 {
            let 文 = if self.模式 == 选择目录 { "使用此文件夹" } else { "使用当前文件夹" };
            填圆角(目标, 确, 9, 皮.亮);
            let 宽文 = 估宽(文, 14) as i32;
            目标.文本(点::新(确.x + (确.宽 as i32 - 宽文) / 2, 确.y + 8), 文,
                颜色::rgba(255, 255, 255, 255), 14);
        }
        let 取 = 取消钮(面);
        填圆角(目标, 取, 9, 皮.卡);
        let 取宽 = 估宽("取消", 14) as i32;
        目标.文本(点::新(取.x + (取.宽 as i32 - 取宽) / 2, 取.y + 8), "取消", 皮.主, 14);
        let 提示 = match self.模式 {
            选择壁纸位置 => "点目录 · 选 PNG 直接生效 · Esc 取消",
            选择目录 => "点目录 · 回车确认 · Esc 取消",
            _ => "点目录 · 点文件打开 · Esc 取消",
        };
        /* 右对齐贴住面板内边，并保证不与取消按钮重叠。 */
        let 提示x = (面.右() as i32 - 14 - 估宽(提示, 12) as i32).max(取.右() as i32 + 12);
        目标.文本(点::新(提示x, 面.下() as i32 - 30), 提示, 皮.次, 12);
    }
}

/// 两个路径是否指向同一目录（忽略多余的结尾 `/`）。
fn 同路径(a: &str, b: &str) -> bool {
    a.trim_end_matches('/') == b.trim_end_matches('/')
        || (a == "/" && b == "/")
}

fn 估宽(s: &str, 磅: u32) -> u32 {
    let mut w = 0u32;
    for c in s.chars() {
        w += if (c as u32) < 0x80 { 磅 / 2 } else { 磅 };
    }
    w
}

/// 把名称裁到指定像素宽（超出部分直接截断，不画省略号省一次文本测量）。
fn 贴合(出: &mut 文本<80>, 名: &str, 宽: i32) {
    let mut w = 0i32;
    for c in 名.chars() {
        let cw = if (c as u32) < 0x80 { 8 } else { 16 };
        if w + cw > 宽 || !出.追加(c) { break; }
        w += cw;
    }
}

fn 填圆角(目标: &mut dyn 画布, 盒: 矩形, 圆角: u32, 色: 颜色) {
    运行时::填圆角矩形(目标, 盒, 圆角, 色);
}

/// 上箭头（返回上一级）。
fn 画上箭头(目标: &mut dyn 画布, cx: i32, cy: i32, 色: 颜色) {
    for i in 0..6i32 {
        let w = 2u32;
        目标.填矩形(矩形::新(cx - i, cy - 4 + i, w, 1), 色);
        目标.填矩形(矩形::新(cx + i, cy - 4 + i, w, 1), 色);
    }
}

/// 黄色文件夹图标：与文件管理器的目录图标同一套几何（页签 + 盒体 + 高光线）。
fn 画文件夹(目标: &mut dyn 画布, x: i32, y: i32, 边: i32) {
    let 黄 = 颜色::从ARGB(0xFFFFC94A);
    let k = 边 as f32 / 24.0;
    let 页签w = (12.0 * k) as u32;
    let 页签h = (8.0 * k) as u32;
    填圆角(目标, 矩形::新(x, y + (2.0 * k) as i32, 页签w, 页签h), 2, 黄);
    填圆角(目标, 矩形::新(x, y + (5.0 * k) as i32, 边 as u32, (16.0 * k) as u32), 3, 黄);
    目标.填矩形(
        矩形::新(x + (4.0 * k) as i32, y + (9.0 * k) as i32, (16.0 * k) as u32, 1),
        颜色::从ARGB(0xFFFFE39A),
    );
}

fn 面板盒(宽: u32, 高: u32) -> 矩形 {
    let 面宽 = 640.min(宽.saturating_sub(32)).max(280);
    let 面高 = (高 as i32 - 96).clamp(280, 640) as u32;
    矩形::新((宽 as i32 - 面宽 as i32) / 2, 48, 面宽, 面高)
}

fn 上级钮(面: 矩形) -> 矩形 {
    矩形::新(面.x + 20, 面.y + 46, 34, 30)
}

fn 地址栏(面: 矩形) -> 矩形 {
    矩形::新(面.x + 62, 面.y + 46, 面.宽.saturating_sub(82), 30)
}

fn 侧栏(面: 矩形) -> 矩形 {
    let 底 = 面.下() as i32 - 64;
    矩形::新(面.x + 16, 面.y + 96, 170, (底 - (面.y + 96)).max(120) as u32)
}

fn 侧项(面: 矩形, i: usize) -> 矩形 {
    let 栏 = 侧栏(面);
    矩形::新(栏.x + 6, 栏.y + 8 + i as i32 * 34, 栏.宽.saturating_sub(12), 30)
}

fn 主区(面: 矩形) -> 矩形 {
    let 侧 = 侧栏(面);
    矩形::新(
        侧.右() as i32 + 12,
        侧.y,
        (面.右() as i32 - 16 - (侧.右() as i32 + 12)).max(160) as u32,
        侧.高,
    )
}

const 格宽: i32 = 92;
const 格高: i32 = 76;

fn 网格列数(面: 矩形) -> usize {
    ((主区(面).宽 as i32 - 16) / 格宽).max(1) as usize
}

fn 网格行数(面: 矩形) -> usize {
    ((主区(面).高 as i32 - 16) / 格高).max(1) as usize
}

fn 格盒(区: 矩形, k: usize, 列: usize) -> 矩形 {
    let k = k as i32;
    let 列 = 列.max(1) as i32;
    矩形::新(
        区.x + 8 + (k % 列) * 格宽,
        区.y + 8 + (k / 列) * 格高,
        (格宽 - 4) as u32,
        (格高 - 4) as u32,
    )
}

fn 确认钮(面: 矩形) -> 矩形 {
    矩形::新(面.x + 16, 面.下() as i32 - 50, 168, 36)
}

fn 取消钮(面: 矩形) -> 矩形 {
    矩形::新(面.x + 192, 面.下() as i32 - 50, 88, 36)
}
