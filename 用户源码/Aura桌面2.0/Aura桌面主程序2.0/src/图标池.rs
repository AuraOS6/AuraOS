//! 桌面图标池：把 `.aua` **自带的** 图标像素拷进来。
//!
//! 图标是应用的自包含资源：封包时 `pack_aura.sh` 把 BGRA 像素追加到包尾，
//! 元数据写 `icon=宽,高`。桌面/窗口管理器只按这条通用规则读包，
//! 不认识任何具体应用名 —— 应用只要符合格式，图标和双击启动都自动生效。
//!
//! 池是定长静态缓冲（288KB 不进栈）；槽位在每次扫描桌面目录时重新分配。

pub const 槽数: usize = 8;
/// 单槽边长上限（像素）。包里的图标超过这个值就跳过，不额外开缩放缓冲。
pub const 边长上限: u32 = 96;
pub const 每槽字节: usize = (边长上限 * 边长上限 * 4) as usize;

static mut 池: [[u8; 每槽字节]; 槽数] = [[0u8; 每槽字节]; 槽数];
static mut 规格: [(u32, u32); 槽数] = [(0, 0); 槽数];
static mut 用量: usize = 0;

/// 扫描开始：槽位重新分配（像素不必擦，写入时覆盖）。
pub fn 重置() {
    // SAFETY: 单线程桌面主循环，调用点不在任何 `取` 的借用期内。
    unsafe {
        用量 = 0;
    }
}

/// 申请一个槽并读入图标像素：`读取` 必须刚好填满 `宽×高×4` 字节。
///
/// 返回槽号；尺寸超限、池满、读取字节数不符都返回 `None`（应用退回色块+首字）。
pub fn 读入(宽: u32, 高: u32, 读取: impl FnOnce(&mut [u8]) -> usize) -> Option<u8> {
    if 宽 == 0 || 高 == 0 || 宽 > 边长上限 || 高 > 边长上限 {
        return None;
    }
    let 需 = (宽 as usize) * (高 as usize) * 4;
    // SAFETY: 槽号由 `用量` 单调分配，同一时刻只有一个可变借用。
    let 槽 = unsafe { 用量 };
    if 槽 >= 槽数 {
        return None;
    }
    // SAFETY: 同上，槽位未被其它借用持有。
    let 缓冲 = unsafe { &mut *core::ptr::addr_of_mut!(池[槽]) };
    if 读取(&mut 缓冲[..需]) != 需 {
        return None;
    }
    // SAFETY: 写完后才发布槽位，读者只会看到完整的一槽。
    unsafe {
        规格[槽] = (宽, 高);
        用量 = 槽 + 1;
    }
    Some(槽 as u8)
}

/// 取某槽图标：返回 (像素 `宽×高×4`, 宽, 高)，字节序 B,G,R,A。
pub fn 取(槽: u8) -> Option<(&'static [u8], u32, u32)> {
    let 槽 = 槽 as usize;
    // SAFETY: 只读已发布的槽位；像素写入后不再改动。
    unsafe {
        if 槽 >= 用量 {
            return None;
        }
        let (宽, 高) = 规格[槽];
        let 长 = (宽 as usize) * (高 as usize) * 4;
        Some((&(&*core::ptr::addr_of!(池[槽]))[..长], 宽, 高))
    }
}

// ---------- 文件管理器目录图标：直接解码 /run/Aura桌面资源/用户目录文件图标/*.png ----------
pub const 目录图标数: usize = 38;
const 目录图标边: usize = 256;
const 目录图标像素: usize = 目录图标边 * 目录图标边;
static mut 目录图标: [[u32; 目录图标像素]; 目录图标数] =
    [[0u32; 目录图标像素]; 目录图标数];
static mut 目录图标宽: [u32; 目录图标数] = [0; 目录图标数];
static mut 目录图标高: [u32; 目录图标数] = [0; 目录图标数];
static mut 目录图标已装: usize = 0;

const 目录图标路径: [&str; 目录图标数] = [
    "/run/aura_res/res00.png",
    "/run/aura_res/res01.png",
    "/run/aura_res/res02.png",
    "/run/aura_res/res03.png",
    "/run/aura_res/res04.png",
    "/run/aura_res/res05.png",
    "/run/aura_res/res06.png",
    "/run/aura_res/res07.png",
    "/run/aura_res/res08.png",
    "/run/aura_res/res09.png",
    "/run/aura_res/res10.png",
    "/run/aura_res/res11.png",
    "/run/aura_res/res12.png",
    "/run/aura_res/res13.png",
    "/run/aura_res/res14.png",
    "/run/aura_res/res15.png",
    "/run/aura_res/res16.png",
    "/run/aura_res/res17.png",
    "/run/aura_res/res18.png",
    "/run/aura_res/res19.png",
    "/run/aura_res/res20.png",
    "/run/aura_res/res21.png",
    "/run/aura_res/res22.png",
    "/run/aura_res/res23.png",
    "/run/aura_res/res24.png",
    "/run/aura_res/res25.png",
    "/run/aura_res/res26.png",
    "/run/aura_res/res27.png",
    "/run/aura_res/res28.png",
    "/run/aura_res/res29.png",
    "/run/aura_res/res30.png",
    "/run/aura_res/res31.png",
    "/run/aura_res/res32.png",
    "/run/aura_res/res33.png",
    "/run/aura_res/res34.png",
    "/run/aura_res/res35.png",
    "/run/aura_res/res36.png",
    "/run/aura_res/res37.png",
];

/// 启动后调用一次：通过运行时媒体解码器逐张解码 256×256 PNG；
/// 解码器 arena 可复用，因为每张结果已复制到此持久图标池。
pub fn 初始化目录图标() {
    unsafe { 目录图标已装 = 0; }
    for i in 0..目录图标数 {
        let mut 路径 = [0u8; 256];
        let b = 目录图标路径[i].as_bytes();
        if b.len() + 1 >= 路径.len() {
            continue;
        }
        路径[..b.len()].copy_from_slice(b);
        if let Some((像素, w, h)) = aura_runtime_2::解码PNG(&路径[..=b.len()]) {
            if w == 256 && h == 256 {
                unsafe {
                    let 出 = &mut *core::ptr::addr_of_mut!(目录图标[i]);
                    出.copy_from_slice(像素);
                    目录图标宽[i] = w;
                    目录图标高[i] = h;
                }
            } else if w == 512 && h == 512 {
                /* 计算器图标是 512×512，用最近邻缩到统一槽尺寸。 */
                unsafe {
                    let 出 = &mut *core::ptr::addr_of_mut!(目录图标[i]);
                    let mut y = 0usize;
                    while y < 256 {
                        let mut x = 0usize;
                        while x < 256 {
                            出[y * 256 + x] = 像素[(y * 2) * 512 + x * 2];
                            x += 1;
                        }
                        y += 1;
                    }
                    目录图标宽[i] = 256;
                    目录图标高[i] = 256;
                }
            }
        }
    }
    unsafe { 目录图标已装 = 1; }
}

pub fn 目录图标就绪() -> bool {
    unsafe { 目录图标已装 != 0 }
}

/// 返回可交给 `画布.图标` 的 BGRA 字节（ARGB u32 小端字节序即 B,G,R,A）。
pub fn 取目录图标(序: usize) -> Option<(&'static [u8], u32, u32)> {
    if 序 >= 目录图标数 {
        return None;
    }
    unsafe {
        let w = 目录图标宽[序];
        let h = 目录图标高[序];
        if w == 0 || h == 0 {
            return None;
        }
        let p = core::ptr::addr_of!(目录图标[序]) as *const u8;
        Some((
            core::slice::from_raw_parts(p, (w as usize) * (h as usize) * 4),
            w,
            h,
        ))
    }
}
