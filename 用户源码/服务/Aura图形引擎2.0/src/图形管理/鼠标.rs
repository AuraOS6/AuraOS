//! 鼠标 —— 光标、指针状态、双击判定、窗口拖拽/缩放会话。
//!
//! 移植自 `窗口管理模块.c`：
//!
//! * `wm_draw_cursor` / `wm_restore_cursor_bg` / `wm_stamp_cursor`
//!   —— 16×24 箭头位图，两种模式：
//!     1. **备份绘制**：先把光标下的像素存进 `备份`，再画；移动时先还原再画。
//!        适合"没有整帧重绘"的简单后端。
//!     2. **纯净盖章**（纯盖章的结论）：离屏缓冲永远保持"无光标"的纯净场景，
//!        光标只在提交到真实帧缓冲之后盖章。这样无论谁在光标下面画了新内容
//!        （菜单/窗口/气泡），下一次提交重新盖章即可，从根上消除"过期备份把
//!        新画内容咬掉一块"的缺陷。**有整帧重绘时一律用盖章。**
//! * `wm_handle_mouse_event` 里的拖拽/缩放状态机：屏幕 clamp、最小尺寸、
//!   边缘方向位（1 左 / 2 右 / 4 上 / 8 下）、"改左/上边时要同步挪原点"。
//! * 标题栏三键的圆心命中（`WIN_BTN_INSET/WIN_BTN_STEP/WIN_BTN_R`）——
//!   命中与绘制共用同一组常量，改样式不会再点不中。

use crate::图形结构::{点, 矩形, 尺寸};
use crate::图形渲染::画布;
use crate::图形样式::颜色;
use crate::图形行为::修饰键;

// ============================================================================
// 光标位图
// ============================================================================

pub const 光标宽: usize = 16;
pub const 光标高: usize = 24;

/// '#' = 白色描边，'O' = 黑色实体，' ' = 透明。
/// 每行都补齐到 16 字符（原 C 版有短行，靠 `'\0'` 提前结束；这里定长更安全）。
const 光标位图: [&str; 光标高] = [
    "#               ",
    "##              ",
    "#O#             ",
    "#OO#            ",
    "#OOO#           ",
    "#OOOO#          ",
    "#OOOOO#         ",
    "#OOOOOO#        ",
    "#OOOOOOO#       ",
    "#OOOOOOOO#      ",
    "#OOOOOOOOO#     ",
    "#OOOOOOOOOO#    ",
    "#OOOOOOOOOOO#   ",
    "#OOOOO########  ",
    "#OOOO#          ",
    "#OOO#           ",
    "#OO#            ",
    "#O#             ",
    "##              ",
    "##              ",
    "#               ",
    "                ",
    "                ",
    "                ",
];

fn 位图字符(行: usize, 列: usize) -> u8 {
    let 行字 = 光标位图[行].as_bytes();
    if 列 < 行字.len() {
        行字[列]
    } else {
        b' '
    }
}

/// 把光标原点钳到画布内（原实现同样做 0..w-1 钳位）。
fn 钳位(位置: 点, 宽: u32, 高: u32) -> 点 {
    let mut x = 位置.x;
    let mut y = 位置.y;
    if x < 0 {
        x = 0;
    }
    if y < 0 {
        y = 0;
    }
    if 宽 > 0 && x as u32 >= 宽 {
        x = 宽 as i32 - 1;
    }
    if 高 > 0 && y as u32 >= 高 {
        y = 高 as i32 - 1;
    }
    点::新(x, y)
}

/// 光标在画布上占的矩形（钳位后与画布求交）。
///
/// 脏区重绘要靠它擦掉上一帧的指针：不擦就会拖出一条光标残影。
pub fn 光标盒(位置: 点, 宽: u32, 高: u32) -> 矩形 {
    if 宽 == 0 || 高 == 0 {
        return 矩形::零();
    }
    let 原 = 钳位(位置, 宽, 高);
    矩形::新(原.x, 原.y, 光标宽 as u32, 光标高 as u32)
        .相交(&矩形::新(0, 0, 宽, 高))
        .unwrap_or(矩形::零())
}

// ============================================================================
// 位图光标皮肤
// ============================================================================

/// 光标形状：桌面按悬停/拖拽语境切换。
///
/// 前 15 个是静态形状，对应位图皮肤 `静态` 表的下标；`等待`/`工作中` 走动画表。
/// 没有安装有效皮肤时一律画内置 16×24 像素指针（不区分形状，兼容旧行为）。
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
#[repr(u8)]
pub enum 光标形状 {
    #[default]
    箭头 = 0,
    链接,
    文本,
    移动,
    水平缩放,
    垂直缩放,
    对角线缩放,
    副对角线缩放,
    精确,
    不可用,
    帮助,
    画笔,
    账户,
    固定,
    向上,
    等待,
    工作中,
}

impl 光标形状 {
    /// `位图皮肤::静态` 覆盖的形状数。
    pub const 静态数: usize = 15;

    /// 静态形状在皮肤 `静态` 表里的下标；`等待`/`工作中` 返回 `None`。
    pub const fn 静态下标(self) -> Option<usize> {
        let i = self as usize;
        if i < Self::静态数 {
            Some(i)
        } else {
            None
        }
    }
}

/// 位图光标尺寸上限（备份缓冲区按它分配）。
pub const 位图最大宽: usize = 32;
pub const 位图最大高: usize = 32;
const 备份跨距: usize = 位图最大宽;
const 备份容量: usize = 位图最大宽 * 位图最大高;

/// 一帧位图光标。`像素` 为行优先 RGBA8 字节，长度必须等于 宽×高×4。
#[derive(Clone, Copy)]
pub struct 位图帧 {
    pub 宽: u16,
    pub 高: u16,
    pub 热点x: u16,
    pub 热点y: u16,
    pub 像素: &'static [u8],
}

impl 位图帧 {
    fn 有效(&self) -> bool {
        let 宽 = self.宽 as usize;
        let 高 = self.高 as usize;
        宽 > 0
            && 高 > 0
            && 宽 <= 位图最大宽
            && 高 <= 位图最大高
            && self.像素.len() == 宽 * 高 * 4
            && (self.热点x as usize) < 宽
            && (self.热点y as usize) < 高
    }

    fn 取色(&self, 列: usize, 行: usize) -> 颜色 {
        let o = (行 * self.宽 as usize + 列) * 4;
        let p = self.像素;
        颜色::rgba(p[o], p[o + 1], p[o + 2], p[o + 3])
    }
}

/// 帧动画：`像素` 内按 宽×高×4 切帧，`步序` 给出每一步显示的帧号（循环播放）。
#[derive(Clone, Copy)]
pub struct 位图动画 {
    pub 宽: u16,
    pub 高: u16,
    pub 热点x: u16,
    pub 热点y: u16,
    pub 帧数: u16,
    pub 步进毫秒: u16,
    pub 步序: &'static [u8],
    pub 像素: &'static [u8],
}

impl 位图动画 {
    fn 有效(&self) -> bool {
        let 宽 = self.宽 as usize;
        let 高 = self.高 as usize;
        let 帧数 = self.帧数 as usize;
        !self.步序.is_empty()
            && 帧数 > 0
            && 宽 > 0
            && 高 > 0
            && 宽 <= 位图最大宽
            && 高 <= 位图最大高
            && self.像素.len() == 帧数 * 宽 * 高 * 4
            && (self.热点x as usize) < 宽
            && (self.热点y as usize) < 高
            && self.步序.iter().all(|&i| (i as usize) < 帧数)
            && self.步进毫秒 > 0
    }

    fn 当前步(&self, 毫秒: u32) -> usize {
        let 步时 = self.步进毫秒.max(1) as usize;
        ((毫秒 as usize) / 步时) % self.步序.len()
    }

    fn 帧(&self, 步序下标: usize) -> 位图帧 {
        let 每帧 = self.宽 as usize * self.高 as usize * 4;
        let 帧号 = self.步序.get(步序下标).copied().unwrap_or(0) as usize;
        let 起 = (帧号 * 每帧).min(self.像素.len());
        let 止 = (起 + 每帧).min(self.像素.len());
        位图帧 {
            宽: self.宽,
            高: self.高,
            热点x: self.热点x,
            热点y: self.热点y,
            像素: &self.像素[起..止],
        }
    }
}

/// 一套位图光标皮肤：15 个静态形状 + 2 个动画形状。
pub struct 位图皮肤 {
    pub 静态: [位图帧; 光标形状::静态数],
    pub 等待: 位图动画,
    pub 工作中: 位图动画,
}

impl 位图皮肤 {
    fn 有效(&self) -> bool {
        self.静态.iter().all(|帧| 帧.有效()) && self.等待.有效() && self.工作中.有效()
    }
}

/// 位图光标的绘制原点：指针位置减热点，再夹进画布内（靠边时整只指针不越界）。
fn 位图原点(位置: 点, 帧: &位图帧, 宽: u32, 高: u32) -> 点 {
    let mut x = 位置.x - 帧.热点x as i32;
    let mut y = 位置.y - 帧.热点y as i32;
    let 最右 = 宽 as i32 - 帧.宽 as i32;
    let 最下 = 高 as i32 - 帧.高 as i32;
    x = if 最右 > 0 { x.clamp(0, 最右) } else { 0 };
    y = if 最下 > 0 { y.clamp(0, 最下) } else { 0 };
    点::新(x, y)
}

/// 当前实际画在屏上的外观标识（决定是否需要擦掉重画）。
#[derive(Clone, Copy, PartialEq, Eq)]
struct 外观键 {
    位图: bool,
    /// 皮肤数据地址；换主题切皮肤后与上次不同，必须擦旧画新。
    皮肤: usize,
    形状: 光标形状,
    步: u16,
}

/// 软件光标（内置 16×24 像素指针 + 可选位图皮肤）。
pub struct 光标 {
    pub 位置: 点,
    /// 上次画在屏上的原点（内置指针 = 钳位后的指针位置；位图 = 框左上角）。
    上次: 点,
    有效: bool,
    /// 需还原的像素备份，行跨距固定 `备份跨距`。
    备份: [颜色; 备份容量],
    备份原点: 点,
    框宽: u32,
    框高: u32,
    皮肤: Option<&'static 位图皮肤>,
    形状: 光标形状,
    时刻: u32,
    上次键: 外观键,
}

impl 光标 {
    pub const fn 新建() -> Self {
        Self {
            位置: 点::零(),
            上次: 点::零(),
            有效: false,
            备份: [颜色::透明; 备份容量],
            备份原点: 点::零(),
            框宽: 0,
            框高: 0,
            皮肤: None,
            形状: 光标形状::箭头,
            时刻: 0,
            上次键: 外观键 {
                位图: false,
                皮肤: 0,
                形状: 光标形状::箭头,
                步: 0,
            },
        }
    }

    /// 安装/切换位图皮肤。`None` 或数据校验失败 → 退回内置 16×24 像素指针；
    /// 返回值 `false` 表示传入的皮肤无效（当前保持/退回内置指针）。
    pub fn 设皮肤(&mut self, 皮肤: Option<&'static 位图皮肤>) -> bool {
        match 皮肤 {
            None => {
                self.皮肤 = None;
                true
            }
            Some(新皮) => {
                if let Some(旧皮) = self.皮肤 {
                    if core::ptr::eq(旧皮 as *const 位图皮肤, 新皮 as *const 位图皮肤) {
                        return true;
                    }
                }
                if !新皮.有效() {
                    self.皮肤 = None;
                    return false;
                }
                self.皮肤 = Some(新皮);
                true
            }
        }
    }

    pub fn 皮肤有效(&self) -> bool {
        self.皮肤.is_some()
    }

    pub fn 设形状(&mut self, 形状: 光标形状) {
        self.形状 = 形状;
    }

    pub fn 形状(&self) -> 光标形状 {
        self.形状
    }

    pub fn 设时刻(&mut self, 毫秒: u32) {
        self.时刻 = 毫秒;
    }

    /// 当前形状对应的帧（位图皮肤有效时）。
    fn 当前帧(&self) -> Option<(位图帧, u16)> {
        let 皮 = self.皮肤?;
        let (动, 步) = match self.形状 {
            光标形状::等待 => (&皮.等待, 皮.等待.当前步(self.时刻)),
            光标形状::工作中 => (&皮.工作中, 皮.工作中.当前步(self.时刻)),
            _ => {
                let 序 = self.形状.静态下标()?;
                let 帧 = *皮.静态.get(序)?;
                return if 帧.有效() { Some((帧, 0)) } else { None };
            }
        };
        let 帧 = 动.帧(步);
        if 帧.有效() {
            Some((帧, 步 as u16))
        } else {
            None
        }
    }

    fn 外观键(&self) -> 外观键 {
        let 皮肤 = self.皮肤.map_or(0, |p| p as *const 位图皮肤 as usize);
        match self.当前帧() {
            Some((_帧, 步)) => 外观键 {
                位图: true,
                皮肤,
                形状: self.形状,
                步,
            },
            None => 外观键 {
                位图: false,
                皮肤: 0,
                形状: 光标形状::箭头,
                步: 0,
            },
        }
    }

    /// 指定指针位置下、当前外观是否已经原样画在屏上。
    fn 就位(&self, 位置: 点, 宽: u32, 高: u32) -> bool {
        if !self.有效 || self.外观键() != self.上次键 {
            return false;
        }
        match self.当前帧() {
            Some((帧, _)) => 位图原点(位置, &帧, 宽, 高) == self.上次,
            None => 钳位(位置, 宽, 高) == self.上次,
        }
    }

    /// 把光标覆盖到的场景像素读进 `备份`。
    ///
    /// 两段式：任何一个像素读不到就整体放弃，避免"备份了一半、画了一半"
    /// 的半残状态。
    fn 备份区域(&mut self, 目标: &mut dyn 画布, 原点: 点, 帧: Option<&位图帧>) -> bool {
        match 帧 {
            Some(帧) => {
                let 宽 = 帧.宽 as usize;
                let 高 = 帧.高 as usize;
                let mut 行 = 0usize;
                while 行 < 高 {
                    let mut 列 = 0usize;
                    while 列 < 宽 {
                        match 目标.读像素(原点.x + 列 as i32, 原点.y + 行 as i32) {
                            Some(色) => self.备份[行 * 备份跨距 + 列] = 色,
                            None => return false,
                        }
                        列 += 1;
                    }
                    行 += 1;
                }
                self.备份原点 = 原点;
                self.框宽 = 帧.宽 as u32;
                self.框高 = 帧.高 as u32;
                true
            }
            None => {
                let mut 行 = 0usize;
                while 行 < 光标高 {
                    let mut 列 = 0usize;
                    while 列 < 光标宽 {
                        if 位图字符(行, 列) != b' ' {
                            let x = 原点.x + 列 as i32;
                            let y = 原点.y + 行 as i32;
                            match 目标.读像素(x, y) {
                                Some(色) => self.备份[行 * 备份跨距 + 列] = 色,
                                None => return false,
                            }
                        }
                        列 += 1;
                    }
                    行 += 1;
                }
                self.备份原点 = 原点;
                self.框宽 = 光标宽 as u32;
                self.框高 = 光标高 as u32;
                true
            }
        }
    }

    /// 纯净盖章：画布刚整帧重绘过，这里只把指针盖上去。
    ///
    /// 盖章前**也要备份**光标下的像素，下一次 [`光标::备份绘制`] 才能先还原。
    pub fn 盖章(&mut self, 目标: &mut dyn 画布) {
        // 盖章即"撤旧→备份→画"：不接受已盖章状态，备份永远取自无指针的画面。
        self.还原(目标);
        let 宽 = 目标.宽();
        let 高 = 目标.高();
        let 键 = self.外观键();
        match self.当前帧() {
            Some((帧, _)) => {
                let 原点 = 位图原点(self.位置, &帧, 宽, 高);
                self.有效 = self.备份区域(目标, 原点, Some(&帧));
                self.上次 = 原点;
                self.上次键 = 键;
                if self.有效 {
                    self.画(目标, 原点, Some(&帧));
                }
            }
            None => {
                let 原点 = 钳位(self.位置, 宽, 高);
                self.有效 = self.备份区域(目标, 原点, None);
                self.上次 = 原点;
                self.上次键 = 键;
                if self.有效 {
                    self.画(目标, 原点, None);
                }
            }
        }
    }

    /// 备份绘制：先还原上一位置，再备份新位置并绘制。
    ///
    /// 画布不支持读像素时返回 `false`（调用方应改用 [`光标::盖章`]）。
    pub fn 备份绘制(&mut self, 目标: &mut dyn 画布) -> bool {
        let 宽 = 目标.宽();
        let 高 = 目标.高();
        if self.就位(self.位置, 宽, 高) {
            return true;
        }
        self.还原(目标);
        let 键 = self.外观键();
        match self.当前帧() {
            Some((帧, _)) => {
                let 原点 = 位图原点(self.位置, &帧, 宽, 高);
                if !self.备份区域(目标, 原点, Some(&帧)) {
                    return false;
                }
                self.画(目标, 原点, Some(&帧));
                self.上次 = 原点;
                self.上次键 = 键;
                self.有效 = true;
                true
            }
            None => {
                let 原点 = 钳位(self.位置, 宽, 高);
                if !self.备份区域(目标, 原点, None) {
                    return false;
                }
                self.画(目标, 原点, None);
                self.上次 = 原点;
                self.上次键 = 键;
                self.有效 = true;
                true
            }
        }
    }

    /// 光标是否已经静止地画在该位置（增量绘制可以整帧跳过）。
    pub fn 已就位(&self, 位置: 点, 宽: u32, 高: u32) -> bool {
        self.就位(位置, 宽, 高)
    }

    /// 当前已经画在屏上的光标占用盒；未有效绘制时返回 None。
    pub fn 在场盒(&self, 宽: u32, 高: u32) -> Option<矩形> {
        if !self.有效 {
            return None;
        }
        Some(
            矩形::新(self.上次.x, self.上次.y, self.框宽, self.框高)
                .相交(&矩形::新(0, 0, 宽, 高))
                .unwrap_or(矩形::零()),
        )
    }

    /// 当前外观在指定指针位置会占用的屏幕矩形（标脏/回退用）。
    pub fn 当前盒(&self, 位置: 点, 宽: u32, 高: u32) -> 矩形 {
        match self.当前帧() {
            Some((帧, _)) => {
                let 原点 = 位图原点(位置, &帧, 宽, 高);
                矩形::新(原点.x, 原点.y, 帧.宽 as u32, 帧.高 as u32)
                    .相交(&矩形::新(0, 0, 宽, 高))
                    .unwrap_or(矩形::零())
            }
            None => 光标盒(位置, 宽, 高),
        }
    }

    pub fn 正在显示(&self) -> bool {
        self.有效
    }

    /// 整屏即将被覆盖：旧备份作废，不能再还原（否则会把陈旧像素写回屏幕）。
    pub fn 失效(&mut self) {
        self.有效 = false;
    }

    /// 还原上一次备份的位置（必须先成功 [`光标::备份绘制`]）。
    pub fn 还原(&mut self, 目标: &mut dyn 画布) {
        if !self.有效 {
            return;
        }
        if self.上次键.位图 {
            let 宽 = self.框宽 as usize;
            let 高 = self.框高 as usize;
            let mut 行 = 0usize;
            while 行 < 高 {
                let mut 列 = 0usize;
                while 列 < 宽 {
                    let x = self.备份原点.x + 列 as i32;
                    let y = self.备份原点.y + 行 as i32;
                    目标.填像素原样(x, y, self.备份[行 * 备份跨距 + 列]);
                    列 += 1;
                }
                行 += 1;
            }
        } else {
            let mut 行 = 0usize;
            while 行 < 光标高 {
                let mut 列 = 0usize;
                while 列 < 光标宽 {
                    if 位图字符(行, 列) != b' ' {
                        let x = self.上次.x + 列 as i32;
                        let y = self.上次.y + 行 as i32;
                        // 原样写回：备份里的 alpha=0 像素（彩色字形）也必须落屏，
                        // 走普通写像素会被"透明不写"过滤掉，指针就擦不干净。
                        目标.填像素原样(x, y, self.备份[行 * 备份跨距 + 列]);
                    }
                    列 += 1;
                }
                行 += 1;
            }
        }
        self.有效 = false;
    }

    fn 画(&self, 目标: &mut dyn 画布, 原点: 点, 帧: Option<&位图帧>) {
        match 帧 {
            Some(帧) => {
                let 宽 = 帧.宽 as usize;
                let 高 = 帧.高 as usize;
                let mut 行 = 0usize;
                while 行 < 高 {
                    let mut 列 = 0usize;
                    while 列 < 宽 {
                        let 前 = 帧.取色(列, 行);
                        if 前.a != 0 {
                            let 色 = if 前.a == 255 {
                                前
                            } else {
                                前.混合(self.备份[行 * 备份跨距 + 列])
                            };
                            目标.填像素原样(
                                原点.x + 列 as i32,
                                原点.y + 行 as i32,
                                色,
                            );
                        }
                        列 += 1;
                    }
                    行 += 1;
                }
            }
            None => {
                let mut 行 = 0usize;
                while 行 < 光标高 {
                    let mut 列 = 0usize;
                    while 列 < 光标宽 {
                        let 字 = 位图字符(行, 列);
                        if 字 != b' ' {
                            let 色 = if 字 == b'#' { 颜色::白 } else { 颜色::黑 };
                            目标.填像素(原点.x + 列 as i32, 原点.y + 行 as i32, 色);
                        }
                        列 += 1;
                    }
                    行 += 1;
                }
            }
        }
    }
}

impl Default for 光标 {
    fn default() -> Self {
        Self::新建()
    }
}

// ============================================================================
// 指针状态与双击
// ============================================================================

/// 双击判定窗口（毫秒）与位移容差（像素）。
pub const 双击间隔毫秒: u32 = 400;
pub const 双击距离: i32 = 6;

/// 一次硬件采样相对上一次的变化（位掩码，与 `输入::键位*` 对应）。
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct 采样 {
    /// 本帧新按下的键位。
    pub 按下: u8,
    /// 本帧松开的键位。
    pub 抬起: u8,
}

/// 指针状态：位置、按键位掩码、修饰键、双击配对。
pub struct 鼠标状态 {
    pub 指针: 点,
    pub 按键位: u8,
    pub 修饰: 修饰键,
    上次毫秒: u32,
    上次位置: 点,
    上次键: u8,
    配对有效: bool,
    /// 首包标志：VM 启动期鼠标初始化会误报一次按钮变化，
    /// 首包只记录状态、不产生事件，否则会凭空弹一次右键菜单。
    首包: bool,
}

impl 鼠标状态 {
    pub const fn 新建() -> Self {
        Self {
            指针: 点::零(),
            按键位: 0,
            修饰: 修饰键::无,
            上次毫秒: 0,
            上次位置: 点::零(),
            上次键: 0,
            配对有效: false,
            首包: true,
        }
    }

    /// 采一次按钮状态，返回相对上次的按下/抬起位（逐键位判定，）。
    pub fn 采样(&mut self, 按键位: u8) -> 采样 {
        if self.首包 {
            self.首包 = false;
            self.按键位 = 按键位;
            return 采样::default();
        }
        let 旧 = self.按键位;
        let 出 = 采样 {
            按下: 按键位 & !旧,
            抬起: 旧 & !按键位,
        };
        self.按键位 = 按键位;
        出
    }

    /// 更新指针位置（按屏幕尺寸钳位），返回位置是否真的变了。
    pub fn 更新位置(&mut self, 位置: 点, 屏幕: 尺寸) -> bool {
        let 新 = 钳位(位置, 屏幕.宽, 屏幕.高);
        let 变 = 新.x != self.指针.x || 新.y != self.指针.y;
        self.指针 = 新;
        变
    }

    /// 记录一次按下并回答"这是不是双击"。
    ///
    /// 与 C 版一致的三条判据：同键、间隔内、位移容差内。差别是这里把
    /// "三击"折成"双击 + 单击"，避免 `click_count` 那个未使用的字段留下的歧义。
    pub fn 判双击(&mut self, 键: u8, 位置: 点, 毫秒: u32) -> bool {
        let 命中 = self.配对有效
            && self.上次键 == 键
            && 毫秒 >= self.上次毫秒
            && 毫秒 - self.上次毫秒 <= 双击间隔毫秒
            && (位置.x - self.上次位置.x).abs() <= 双击距离
            && (位置.y - self.上次位置.y).abs() <= 双击距离;
        self.上次毫秒 = 毫秒;
        self.上次位置 = 位置;
        self.上次键 = if 命中 { 0 } else { 键 };
        self.配对有效 = true;
        命中
    }
}

impl Default for 鼠标状态 {
    fn default() -> Self {
        Self::新建()
    }
}

// ============================================================================
// 标题栏按钮命中
// ============================================================================

/// 与绘制共用的三个常量（改样式必须同步 `window_draw_decoration` 的对应实现）。
pub const 按钮半径: i32 = 9;
pub const 按钮间距: i32 = 28;
pub const 按钮内距: i32 = 16;

/// 标题栏按钮（从右到左：关闭 → 最大化 → 最小化）。
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum 标题键 {
    关闭,
    最大化,
    最小化,
}

/// 命中标题栏上的三个圆钮。`位置` 是屏幕绝对坐标，`盒` 是窗口矩形。
/// 返回 `None` 表示没点中任何按钮（此时应把这次按下当作拖拽起点）。
pub fn 标题键命中(盒: 矩形, 位置: 点, 标题高: i32) -> Option<标题键> {
    if 标题高 <= 0 || 盒.宽 == 0 {
        return None;
    }
    let 局部x = 位置.x - 盒.x;
    let 局部y = 位置.y - 盒.y;
    if 局部y < 0 || 局部y >= 标题高 {
        return None;
    }
    let 圆心y = 标题高 / 2;
    let 关闭x = 盒.宽 as i32 - 按钮内距;
    let 最大化x = 关闭x - 按钮间距;
    let 最小化x = 最大化x - 按钮间距;
    let dy = 局部y - 圆心y;
    let r2 = 按钮半径 * 按钮半径;
    let 命中 = |cx: i32| {
        let dx = 局部x - cx;
        dx * dx + dy * dy <= r2
    };
    if 命中(关闭x) {
        Some(标题键::关闭)
    } else if 命中(最大化x) {
        Some(标题键::最大化)
    } else if 命中(最小化x) {
        Some(标题键::最小化)
    } else {
        None
    }
}

// ============================================================================
// 拖拽 / 缩放会话
// ============================================================================

/// 拖拽模式（对应 C 版 `drag_mode`：0 = 移动，1 = 调整大小）。
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum 拖动模式 {
    无,
    移动,
    缩放,
}

/// 一个进行中的移动/缩放会话。
///
/// 关键在 `原始`: 所有增量都相对**按下那一刻**的几何算，而不是逐帧累加 ——
/// 逐帧累加会把 clamp 后的值当成新基准，鼠标移出屏幕再移回来窗口就缩水。
pub struct 拖动会话 {
    pub 模式: 拖动模式,
    /// 边缘位：1 左 / 2 右 / 4 上 / 8 下。
    pub 边: u8,
    pub 起始: 点,
    pub 原始: 矩形,
}

impl 拖动会话 {
    pub const fn 新建() -> Self {
        Self {
            模式: 拖动模式::无,
            边: 0,
            起始: 点::零(),
            原始: 矩形::零(),
        }
    }

    pub fn 活动(&self) -> bool {
        self.模式 != 拖动模式::无
    }

    pub fn 开始移动(&mut self, 原始: 矩形, 起始: 点) {
        self.模式 = 拖动模式::移动;
        self.边 = 0;
        self.起始 = 起始;
        self.原始 = 原始;
    }

    pub fn 开始缩放(&mut self, 原始: 矩形, 起始: 点, 边: u8) {
        self.模式 = 拖动模式::缩放;
        self.边 = 边;
        self.起始 = 起始;
        self.原始 = 原始;
    }

    pub fn 结束(&mut self) {
        self.模式 = 拖动模式::无;
        self.边 = 0;
    }

    /// 边缘命中：优先于标题栏拖拽（沿用 C 版顺序）。
    ///
    /// 上边缘要求 `y >= 盒.y + 标题高`（标题栏顶部留给拖拽），左右下边缘任意 y。
    pub fn 边缘命中(盒: 矩形, 位置: 点, 标题高: i32, 边缘宽: i32) -> u8 {
        let mut dir = 0u8;
        let 左 = 盒.x;
        let 上 = 盒.y;
        let 右 = 盒.x + 盒.宽 as i32 - 1;
        let 下 = 盒.y + 盒.高 as i32 - 1;
        if 位置.x <= 左 + 边缘宽 {
            dir |= 1;
        }
        if 位置.x >= 右 - 边缘宽 {
            dir |= 2;
        }
        if 位置.y <= 上 + 边缘宽 && 位置.y >= 上 + 标题高 {
            dir |= 4;
        }
        if 位置.y >= 下 - 边缘宽 {
            dir |= 8;
        }
        dir
    }

    /// 用当前指针位置算出新几何。未活动返回 `None`。
    ///
    /// 缩放分支的细节全部照搬 C 版，包括"改左/上边导致尺寸触底时，原点要跟着退"：
    /// 少了这一步，把窗口往右拖到最小宽再往回拖，窗口会从右边长出来。
    pub fn 更新(&self, 当前: 点, 屏幕: 尺寸, 最小: 尺寸) -> Option<矩形> {
        if !self.活动() {
            return None;
        }
        let dx = 当前.x - self.起始.x;
        let dy = 当前.y - self.起始.y;
        let ob = self.原始;
        if self.模式 == 拖动模式::缩放 && self.边 != 0 {
            let mut nx = ob.x;
            let mut ny = ob.y;
            let mut nw = ob.宽;
            let mut nh = ob.高;
            if self.边 & 1 != 0 {
                nx = ob.x + dx;
                nw = (ob.宽 as i32 - dx).max(0) as u32;
            }
            if self.边 & 2 != 0 {
                nw = (ob.宽 as i32 + dx).max(0) as u32;
            }
            if self.边 & 4 != 0 {
                ny = ob.y + dy;
                nh = (ob.高 as i32 - dy).max(0) as u32;
            }
            if self.边 & 8 != 0 {
                nh = (ob.高 as i32 + dy).max(0) as u32;
            }
            if nw < 最小.宽 {
                if self.边 & 1 != 0 {
                    nx = ob.x + ob.宽 as i32 - 最小.宽 as i32;
                }
                nw = 最小.宽;
            }
            if nh < 最小.高 {
                if self.边 & 4 != 0 {
                    ny = ob.y + ob.高 as i32 - 最小.高 as i32;
                }
                nh = 最小.高;
            }
            if nx < 0 {
                nx = 0;
            }
            if ny < 0 {
                ny = 0;
            }
            if nx + nw as i32 > 屏幕.宽 as i32 {
                nw = (屏幕.宽 as i32 - nx).max(0) as u32;
            }
            if ny + nh as i32 > 屏幕.高 as i32 {
                nh = (屏幕.高 as i32 - ny).max(0) as u32;
            }
            if nw < 最小.宽 {
                nw = 最小.宽;
            }
            if nh < 最小.高 {
                nh = 最小.高;
            }
            Some(矩形::新(nx, ny, nw, nh))
        } else {
            let mut nx = ob.x + dx;
            let mut ny = ob.y + dy;
            let 最大x = 屏幕.宽 as i32 - ob.宽 as i32;
            let 最大y = 屏幕.高 as i32 - ob.高 as i32;
            if nx > 最大x {
                nx = 最大x;
            }
            if ny > 最大y {
                ny = 最大y;
            }
            if nx < 0 {
                nx = 0;
            }
            if ny < 0 {
                ny = 0;
            }
            Some(矩形::新(nx, ny, ob.宽, ob.高))
        }
    }
}

impl Default for 拖动会话 {
    fn default() -> Self {
        Self::新建()
    }
}
