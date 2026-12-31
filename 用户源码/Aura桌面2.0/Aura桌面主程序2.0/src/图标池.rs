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

/// 安装向导大图标：独立静态槽，不占应用图标池的 8 个槽位。
static mut 向导图标像素: [u8; 每槽字节] = [0u8; 每槽字节];
static mut 向导图标规格: (u32, u32) = (0, 0);

/// 清空安装向导大图标（切换安装包/关闭向导时调用）。
pub fn 清向导图标() {
    // SAFETY: 单线程桌面主循环；只清规格，像素留待下次覆盖。
    unsafe {
        向导图标规格 = (0, 0);
    }
}

/// 读入安装包尾图标（`宽×高×4` BGRA），尺寸超限或读取不足返回 false。
pub fn 装向导图标(宽: u32, 高: u32, 读取: impl FnOnce(&mut [u8]) -> usize) -> bool {
    // SAFETY: 清失败状态。
    unsafe {
        向导图标规格 = (0, 0);
    }
    if 宽 == 0 || 高 == 0 || 宽 > 边长上限 || 高 > 边长上限 {
        return false;
    }
    let 需 = (宽 as usize) * (高 as usize) * 4;
    // SAFETY: 单线程写入专用静态缓冲。
    let 缓冲 = unsafe { &mut *core::ptr::addr_of_mut!(向导图标像素) };
    if 读取(&mut 缓冲[..需]) != 需 {
        return false;
    }
    // SAFETY: 写完像素后再发布规格。
    unsafe {
        向导图标规格 = (宽, 高);
    }
    true
}

/// 取安装向导大图标：返回 (像素 `宽×高×4`, 宽, 高)。
pub fn 取向导图标() -> Option<(&'static [u8], u32, u32)> {
    // SAFETY: 只读已发布的规格与像素。
    unsafe {
        let (宽, 高) = 向导图标规格;
        if 宽 == 0 || 高 == 0 {
            return None;
        }
        let 长 = (宽 as usize) * (高 as usize) * 4;
        let p = core::ptr::addr_of!(向导图标像素) as *const u8;
        Some((core::slice::from_raw_parts(p, 长), 宽, 高))
    }
}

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

// ---------- 文件管理器目录图标：应用自己的图标放应用目录，桌面自己的图标才在这里 ----------
// 应用自己的图标不在这里：它们放在各应用目录（源码 <应用>/图标/，运行时 /run/<应用>/图标/），
// 槽位表里直接写绝对路径，桌面只负责读。
pub const 目录图标数: usize = 38;
/// 池内存储边长：图标最大绘制尺寸不到 48px，128 足够清晰；
/// 每槽 64KB、38 槽共 2.4MB，远小于原来 256×256 的 9.5MB。
const 目录图标边: usize = 128;
const 目录图标像素: usize = 目录图标边 * 目录图标边;
static mut 目录图标: [[u32; 目录图标像素]; 目录图标数] =
    [[0u32; 目录图标像素]; 目录图标数];
static mut 目录图标宽: [u32; 目录图标数] = [0; 目录图标数];
static mut 目录图标高: [u32; 目录图标数] = [0; 目录图标数];
static mut 目录图标已装: usize = 0;

/// 各桌面传入的资源根目录（不含结尾 '/'），供按槽懒加载时拼完整路径。
static mut 资源根: [u8; 192] = [0; 192];
static mut 资源根长: usize = 0;

/// 38 个槽位对应的资源文件。相对路径 = 属于桌面自己（拼在各自桌面资源目录下）；
/// 以 '/' 开头 = 属于某个应用，直接按运行时绝对路径读（安装后就在应用自己的目录里）。
/// 槽号是桌面代码里的稳定编号（32=开始菜单、35=控制中心、21=任务管理器…），顺序不可调整。
pub const 目录图标文件: [&str; 目录图标数] = [
    // 0..6 = 文件管理器的用户目录图标与通用文件夹字形（源码 Aura桌面2.0/Aura桌面资源/Aura桌面图标/文件管理器/）
    "Aura桌面图标/文件管理器/用户目录文件图标/主文件夹.png",
    "Aura桌面图标/文件管理器/文件夹.png",
    "Aura桌面图标/文件管理器/用户目录文件图标/文档.png",
    "Aura桌面图标/文件管理器/用户目录文件图标/图片.png",
    "Aura桌面图标/文件管理器/用户目录文件图标/音乐.png",
    "Aura桌面图标/文件管理器/用户目录文件图标/下载.png",
    "Aura桌面图标/文件管理器/用户目录文件图标/视频.png",
    // 7 = 回收站（文件管理器的回收站目录条目）
    "Aura桌面图标/文件管理器/回收站.png",
    "Aura桌面图标/文本文档.png",
    // 9..20 = 设置应用的分页图标（源码 Aura桌面2.0/Aura桌面资源/Aura桌面图标/设置/设置里的功能的图标/）
    "Aura桌面图标/设置/设置里的功能的图标/主题.png",
    "Aura桌面图标/设置/设置里的功能的图标/时间.png",
    "Aura桌面图标/设置/设置里的功能的图标/显示设置.png",
    "Aura桌面图标/设置/设置里的功能的图标/睡眠与休眠.png",
    "Aura桌面图标/设置/设置里的功能的图标/系统.png",
    "Aura桌面图标/设置/设置里的功能的图标/系统升级.png",
    "Aura桌面图标/设置/设置里的功能的图标/设备与打印机.png",
    "Aura桌面图标/设置/设置里的功能的图标/设备与驱动 .png",
    "Aura桌面图标/设置/设置里的功能的图标/账户.png",
    "Aura桌面图标/设置/设置里的功能的图标/辅助与功能.png",
    "Aura桌面图标/设置/设置里的功能的图标/键盘.png",
    "Aura桌面图标/设置/设置里的功能的图标/鼠标.png",
    "Aura桌面图标/控制中心.png",
    "Aura桌面图标/任务管理器/任务管理器.png",
    "/run/Aura终端tty/图标/终端.png",
    "Aura桌面图标/设置/设置.png",
    "Aura桌面图标/文件管理器/此电脑.png",
    // 26/27/31 = 尚未实现的应用（可选源码/应用/<名>/图标/），安装后同样进 run/<应用>/图标/
    "/run/浏览器/图标/浏览器.png",
    "/run/照片/图标/照片.png",
    "Aura桌面图标/绘图.png",
    "/run/计算器/图标/计算器.png",
    "/run/记事本/图标/记事本.png",
    "/run/软件商店/图标/软件商店.png",
    "Aura桌面图标/开始菜单.png",
    "Aura桌面图标/任务视图.png",
    "Aura桌面图标/搜索.png",
    "Aura桌面图标/通知.png",
    "Aura桌面图标/电池.png",
    // 37 = 文件管理器的根目录(/ 磁盘)条目
    "Aura桌面图标/文件管理器/磁盘.png",
];

/// 启动后调用一次：通过运行时媒体解码器逐张解码 256×256 PNG；
/// 解码器 arena 可复用，因为每张结果已复制到此持久图标池。
///
/// 资源目录由各桌面自己传入：Aura 桌面传 `/run/Aura桌面2.0/Aura桌面资源`，
/// Material 桌面传 `/run/Material桌面/Aura桌面资源` —— 两套桌面只读各自目录，
/// 不跨目录共用图标。
pub fn 初始化目录图标(资源目录: &str) {
    // 记下资源根目录，供按槽懒加载拼完整路径。
    let 基 = 资源目录.trim_end_matches('/').as_bytes();
    unsafe {
        目录图标已装 = 0;
        let n = 基.len().min(资源根.len() - 1);
        let 缓 = &mut *core::ptr::addr_of_mut!(资源根);
        缓[..n].copy_from_slice(&基[..n]);
        for b in 缓[n..].iter_mut() { *b = 0; }
        资源根长 = n;
        目录图标宽 = [0; 目录图标数];
        目录图标高 = [0; 目录图标数];
        目录图标已装 = 1;
    }
    // 先只载入首屏必用的前 12 个；其余槽在第一次被绘制时懒加载。
    // 这样每次启动的解码量小、失败也不会连累整批（原来一次性解码 38 张，
    // 批次尾部会整批失败 —— 开始菜单/磁盘等图标就是这样丢的）。
    for i in 0..12 {
        let _ = 载入目录图标(i);
    }
}

pub fn 目录图标就绪() -> bool {
    unsafe { 目录图标已装 != 0 }
}

/// 解码并存放一个槽（已装则直接返回是否可用）。结果统一缩到 128×128。
fn 载入目录图标(序: usize) -> bool {
    if 序 >= 目录图标数 {
        return false;
    }
    unsafe {
        if 目录图标宽[序] != 0 {
            return true;
        }
    }
    let 相对 = 目录图标文件[序].as_bytes();
    let mut 路径 = [0u8; 256];
    let mut 长 = unsafe { 资源根长 };
    if 相对.first() == Some(&b'/') {
        // 应用自带图标：槽位表里就是运行时绝对路径（/run/<应用>/图标/…），
        // 与桌面自己的资源根无关 —— 应用装在哪，资源就在它的目录里。
        if 相对.len() >= 路径.len() {
            return false;
        }
        路径[..相对.len()].copy_from_slice(相对);
        长 = 相对.len();
    } else {
        if 长 == 0 || 长 + 相对.len() + 2 > 路径.len() {
            return false;
        }
        unsafe {
            let 缓 = &*core::ptr::addr_of!(资源根);
            路径[..长].copy_from_slice(&缓[..长]);
        }
        路径[长] = b'/';
        长 += 1;
        路径[长..长 + 相对.len()].copy_from_slice(相对);
        长 += 相对.len();
    }
    let Some((像素, w, h)) = aura_runtime_2::解码PNG(&路径[..=长]) else {
        return false;
    };
    if w == 0 || h == 0 || w > 4096 || h > 4096 {
        return false;
    }
    // 面积平均 + 预乘 alpha 的高质量缩放，任意源尺寸统一落到 128×128。
    let 出 = unsafe { &mut *core::ptr::addr_of_mut!(目录图标[序]) };
    if !aura_graphics_engine_2::图形渲染::缩放::缩放ARGB(
        像素,
        w,
        h,
        &mut 出[..],
        目录图标边 as u32,
        目录图标边 as u32,
    ) {
        return false;
    }
    unsafe {
        目录图标宽[序] = 目录图标边 as u32;
        目录图标高[序] = 目录图标边 as u32;
    }
    true
}

/// 返回可交给 `画布.图标` 的 BGRA 字节（ARGB u32 小端字节序即 B,G,R,A）。
/// 槽尚未载入时先补载一次；确实没有该槽（文件缺失/解码失败）才返回 None。
pub fn 取目录图标(序: usize) -> Option<(&'static [u8], u32, u32)> {
    if 序 >= 目录图标数 {
        return None;
    }
    unsafe {
        if 目录图标宽[序] == 0 && !载入目录图标(序) {
            return None;
        }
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
