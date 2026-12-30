//! # Aura 运行时 2.0
//!
//! 桌面 2.0 与各应用 2.0 **共用**的平台层。这里只放"和内核打交道"的东西，
//! 不含任何界面逻辑：
//!
//! ```text
//!   Aura图形引擎2.0     ← 纯逻辑：场景树/布局/光栅化（no_std，不碰内核）
//!   Aura运行时2.0       ← 内核 FFI + 全屏画布 + 输入 + 帧钟（本 crate）
//!   Aura桌面2.0         ← 桌面界面
//!   Aura任务管理器2.0   ← 三个应用各自一个 crate
//!   Aura文件管理器2.0
//!   Aura设置2.0
//! ```
//!
//! 每个可执行组件（桌面 / 各应用）**各自链成独立的 .aua**：引擎作为静态库被
//! 各自的包内联进去（本系统没有动态库/共享库装载器），但产物、包名、加载时机
//! 都是分开的 —— 桌面不会把三个应用一起装进自己的二进制。
//!
//! ## 输入位置直接用内核绝对值
//!
//! 与第 1 代 dt 转发器一致：位置只取 `mouse_get_position()`，本层不累计增量、
//! 不做跳变门限。坐标唯一副本是引擎的 `鼠标状态.指针`，钳位也在那里做。

#![no_std]
#![allow(non_snake_case)]

use core::ffi::c_void;

use aura_graphics_engine_2::图形结构::{点, 矩形};
use aura_graphics_engine_2::图形渲染::{变体选择符, 画布};
use aura_graphics_engine_2::图形渲染::缩放::轴抽头;
use aura_graphics_engine_2::图形样式::颜色;

/// 屏幕后备缓冲的 damage 瓦片边长（像素）。32×32 的小瓦片能覆盖光标这类
/// 几十像素的更新，又不会像“所有脏区合成一个包围盒”那样在鼠标快速跳跃时
/// 把两块之间的整片区域都复制到扫描输出。
const 待呈瓦边: i32 = 32;
const 待呈字数: usize = 128;
const 待呈位数: usize = 待呈字数 * 64;
/// 屏幕后备缓冲的预分配上限（覆盖分辨率档表最大档 2560×1600）。
///
/// ring3 的 kfree 是空实现：改分辨率时如果按新尺寸重新 kmalloc，旧块永久泄漏；
/// 再叠加 40MB 媒体缓冲会耗尽 64MB 堆窗，后备缓冲退化为 null → 直写 LFB。
/// 没有整帧提交边界后，悬停预选框/窗口内容的局部重绘会直接改可见缓冲而闪烁。
/// 因此启动时按档表上限一次分配，此后任何分辨率都复用同一块缓冲（只清当前字节）。
const 后备缓冲上限: usize = 2560 * 1600 * 4;

/// 纯 Rust 窗口共享区（槽表/事件队列/离屏缓冲），内核不再有窗口服务。
#[path = "共享窗口.rs"]
mod 共享窗口;

// 液态玻璃与核心光栅实现已下沉到独立共享服务
// run/aura系统服务/Aura图形引擎2.0/Aura图形引擎2.0.aua，两套桌面加载期绑定 aura_gfx_*。
/// 玻璃外侧投影/辉光的外扩范围（像素），供局部分损按它纳入重绘。
pub const 液态玻璃外扩: i32 = 16;

// ============================================================================
// 内核导出接口（g_kernel_exports）
// ============================================================================

extern "C" {
    // Aura 图形引擎 2.0 共享服务（run/aura系统服务/Aura图形引擎2.0/Aura图形引擎2.0.aua）
    fn aura_gfx_fill_rect(基址: *mut u32, 宽: u32, 高: u32, 跨距: u32,
                          x: i32, y: i32, w: u32, h: u32, argb: u32) -> i32;
    fn aura_gfx_liquid_glass(基址: *mut u32, 宽: u32, 高: u32, 跨距: u32,
                             盒x: i32, 盒y: i32, 盒宽: u32, 盒高: u32,
                             圆角: u32, 深色: u32,
                             裁剪x0: i32, 裁剪y0: i32, 裁剪x1: i32, 裁剪y1: i32) -> i32;
    /// Ring3 下由加载器重定向到本任务堆窗；窗口像素与屏幕后备缓冲都从这里分配。
    fn kmalloc(size: usize, flags: u32) -> *mut u8;
    fn fbcon_get_fb_info(w: *mut u32, h: *mut u32, p: *mut u32, v: *mut *mut u32) -> i32;
    /// 运行期改分辨率（Bochs VBE / VMware SVGA）；返回 0 成功、负值为内核错误码。
    fn fbcon_set_resolution(w: i32, h: i32) -> i32;
    fn fbcon_res_count() -> i32;
    fn fbcon_res_get(index: i32, w: *mut i32, h: *mut i32) -> i32;
    fn fbcon_zoom_count() -> i32;
    fn fbcon_zoom_get(index: i32, pct: *mut i32) -> i32;
    /// virtio-gpu已接管时提交扫描输出；线性帧缓冲后端返回-1，调用方忽略。
    fn aura_gpu_flush_rect(x: u32, y: u32, w: u32, h: u32) -> i32;
    fn fbcon_suspend();
    fn fbcon_char_width(cp: u32) -> i32;
    /// 字模【只读数据】查询：返回 32 字节 16x16 点阵，wide=1/2 列。
    /// fbcon 只提供字库数据；栅格化（写像素）全部由 Rust 画布完成。
    fn fbcon_lookup_glyph(cp: u32, 列宽: *mut i32) -> *const u8;
    /// 彩色字库位图查询（返回 B,G,R,A 顺序的字节，未命中返回空指针）。
    fn fbcon_color_lookup(cp: u32, 宽: *mut i32, 高: *mut i32) -> *const u8;

    fn mouse_get_position(x: *mut i16, y: *mut i16);
    fn mouse_get_buttons() -> u8;
    /// 内核已 mask IRQ1/IRQ12，8042 输出缓冲的唯一消费者。
    fn ps2_input_poll_ex() -> i32;
    fn usb_xhci_poll();
    fn kbd_read_char() -> i32;

    fn time_get_now(时: *mut i32, 分: *mut i32, 秒: *mut i32) -> i32;
    fn time_get_date(年: *mut i32, 月: *mut i32, 日: *mut i32) -> i32;
    fn platform_get_time_us() -> u64;
    fn platform_spin_wait(us: u32);
    fn sched_yield();
    /// 内部 `while (now < end) sched_run();` —— 不依赖时钟中断/AP 核，
    /// 是 BSP 主线上唯一能把应用任务泵起来的入口（见参考/桌面第一代.c 注释）。
    fn kapi_msleep(ms: u32);

    fn sys_listdir(
        path: *const u8,
        cb: extern "C" fn(*const u8, bool, *mut c_void),
        arg: *mut c_void,
    ) -> i32;
    fn sys_open(path: *const u8, flags: i32, mode: i32) -> i32;
    fn sys_read(fd: i32, buf: *mut u8, n: usize) -> isize;
    fn sys_lseek(fd: i32, 偏移: i64, 基准: i32) -> i64;
    fn sys_write(fd: i32, buf: *const u8, n: usize) -> isize;
    fn sys_mkdir(path: *const u8) -> i32;
    fn sys_close(fd: i32) -> i32;
    fn sys_unlink(path: *const u8) -> i32;
    fn sys_get_home_dir() -> *const u8;
    fn run_user_app(path: *const u8, argc: i32, argv: *mut *const u8) -> i32;
    fn run_app_as_task(path: *const u8, argc: i32, argv: *const *const u8, pri: i32) -> u32;
    fn app_task_alive(tid: u32) -> i32;
    /* ---- 窗口机制已全部 Rust 化（共享窗口.rs），内核不再导出 aura_win_* ---- */
    /* ---- 滚轮累计 ----
       系统设置下发 / 壁纸通知已下沉用户态，不再有 aura_*_setting
       与 aura_wallpaper_* 内核符号；见本文件"系统设置"一节。 */
    fn mouse_get_wheel_delta() -> i32;
    fn mouse_wheel_push(dz: i8);
    fn kapi_exit(code: i32) -> !;
    fn acpi_poweroff();
    fn acpi_reboot();

    /// 串口/内核日志（可变参 C 函数）。
    fn printk_impl(fmt: *const u8, ...) -> i32;
}

// ============================================================================
// 裸机缺省内存原语（每个独立 .aua 都要自带一份）
// ============================================================================

#[no_mangle]
pub unsafe extern "C" fn memcpy(d: *mut u8, s: *const u8, n: usize) -> *mut u8 {
    let mut i = 0;
    while i < n {
        *d.add(i) = *s.add(i);
        i += 1;
    }
    d
}

#[no_mangle]
pub unsafe extern "C" fn memmove(d: *mut u8, s: *const u8, n: usize) -> *mut u8 {
    if (d as usize) < (s as usize) {
        memcpy(d, s, n)
    } else {
        let mut i = n;
        while i > 0 {
            i -= 1;
            *d.add(i) = *s.add(i);
        }
        d
    }
}

#[no_mangle]
pub unsafe extern "C" fn memset(p: *mut u8, v: i32, n: usize) -> *mut u8 {
    let mut i = 0;
    while i < n {
        *p.add(i) = v as u8;
        i += 1;
    }
    p
}

#[no_mangle]
pub unsafe extern "C" fn memcmp(a: *const u8, b: *const u8, n: usize) -> i32 {
    let mut i = 0;
    while i < n {
        let x = *a.add(i);
        let y = *b.add(i);
        if x != y {
            return x as i32 - y as i32;
        }
        i += 1;
    }
    0
}

#[no_mangle]
pub unsafe extern "C" fn bcmp(a: *const u8, b: *const u8, n: usize) -> i32 {
    memcmp(a, b, n)
}

/// `panic = "abort"` 下 core 仍会引用它。
#[no_mangle]
pub extern "C" fn rust_eh_personality() {}

// ============================================================================
// 时间 / 日志
// ============================================================================

pub fn 微秒() -> u64 {
    unsafe { platform_get_time_us() }
}

pub fn 自旋等待(us: u32) {
    unsafe { platform_spin_wait(us) };
}

/// 让出 CPU（仅 panic / 无主循环场景使用；主循环不要用它做帧节奏）。
pub fn 让出() {
    unsafe { sched_yield() };
}

/// 泵调度器：`kapi_msleep` 内部是 `while (now < end) sched_run();`。
///
/// 从终端 `gui` 单核进桌面时，桌面跑在 BSP 主线上（`cpu->current == NULL`），
/// `sched_task_yield()` 会直接 return，应用任务永远得不到 CPU；时钟中断也
/// 不驱动这条主线。只有主动调 `sched_run()` 才能把窗口应用任务派发起来
/// （第一代 `桌面第一代.c` 的 launcher 用的正是这个办法）。
pub fn 泵调度(毫秒: u32) {
    unsafe { kapi_msleep(毫秒) };
}

pub fn 日志(fmt: *const u8, 参数: &[u64]) {
    // 可变参在 Rust 里只能逐个调用，按最常见的 0~2 个参数分档。
    unsafe {
        match 参数.len() {
            0 => {
                printk_impl(fmt);
            }
            1 => {
                printk_impl(fmt, 参数[0]);
            }
            2 => {
                printk_impl(fmt, 参数[0], 参数[1]);
            }
            _ => {
                printk_impl(fmt, 参数[0], 参数[1]);
            }
        }
    }
}

// ============================================================================
// 全屏画布
// ============================================================================

static mut FB宽: u32 = 0;
static mut FB高: u32 = 0;
static mut FB跨距: u32 = 0;
static mut FB基址: *mut u32 = core::ptr::null_mut();

/// 帧缓冲物理像素尺寸（桌面布局用的 `FB宽/高` 是除以界面缩放后的逻辑尺寸）。
static mut 物理宽: u32 = 0;
static mut 物理高: u32 = 0;
/// 分辨率每成功切换一次 +1，桌面入口据此刷新屏幕画布与偏置。
static mut 屏幕代数计: u32 = 0;
/// 桌面界面缩放百分比：逻辑尺寸 = 物理尺寸 × 100 / 界面缩放。
static mut 界面缩放值: u32 = 100;
/// 屏幕后备缓冲容量（字节）；ring3 的 kfree 是空实现，只能按容量复用避免反复泄漏。
static mut 后备缓冲容量: usize = 0;
/// 界面缩放时桌面离屏逻辑画布的后备内存（同样按容量复用）。
static mut 逻辑缓冲指针: *mut u32 = core::ptr::null_mut();
static mut 逻辑缓冲容量: usize = 0;

pub fn 屏宽() -> u32 {
    unsafe { FB宽 }
}

pub fn 屏高() -> u32 {
    unsafe { FB高 }
}

/// 绘制热路径里每这么多像素排空一次 8042。
///
/// 8042 输出缓冲只有 1 字节深：一帧光栅化十几毫秒，这期间不取就会丢字节，
/// 3 字节鼠标包错位 → 指针乱飘。旧阈值 256 会让满屏填充每行(甚至每个字形)
/// 都触发一次端口 I/O 排空（一帧上千次内核调用），本身成了卡顿源。
/// 8192 像素只相当于几千次 u64 写（几十微秒级绘制），离 PS/2 字节到达周期
/// 仍有百倍以上余量，既保证不丢包又把每帧排空次数降一个量级。
const 排空间隔: u32 = 8192;

/// 像素中心是否落在圆角矩形内（四角按四分之一圆裁）。
#[inline]
fn 圆角内(x: i32, y: i32, 盒: 矩形, r: i32) -> bool {
    if r <= 0 {
        return true;
    }
    let 左 = x < 盒.x + r;
    let 右 = x >= 盒.x + 盒.宽 as i32 - r;
    let 上 = y < 盒.y + r;
    let 下 = y >= 盒.y + 盒.高 as i32 - r;
    if !((左 || 右) && (上 || 下)) {
        return true;
    }
    let cx = if 左 { 盒.x + r } else { 盒.x + 盒.宽 as i32 - r - 1 };
    let cy = if 上 { 盒.y + r } else { 盒.y + 盒.高 as i32 - r - 1 };
    let dx = x - cx;
    let dy = y - cy;
    dx * dx + dy * dy <= r * r
}

/// 给即时绘制的面板/窗口加真圆角（逐行实心填充，仍走画布的裁剪与 alpha 混合）。
pub fn 填圆角矩形(目标: &mut dyn 画布, 盒: 矩形, 圆角: u32, 色: 颜色) {
    if 盒.空() || 色.a == 0 {
        return;
    }
    let r = (圆角 as i32)
        .min(盒.宽 as i32 / 2)
        .min(盒.高 as i32 / 2);
    if r <= 0 {
        目标.填矩形(盒, 色);
        return;
    }
    let mut y = 0i32;
    while y < 盒.高 as i32 {
        let 行y = 盒.y + y;
        let mut 左 = 0i32;
        while 左 < r && !圆角内(盒.x + 左, 行y, 盒, r) {
            左 += 1;
        }
        let mut 右 = 0i32;
        while 右 < r && !圆角内(盒.右() as i32 - 1 - 右, 行y, 盒, r) {
            右 += 1;
        }
        let 宽 = 盒.宽 as i32 - 左 - 右;
        if 宽 > 0 {
            目标.填矩形(
                矩形::新(盒.x + 左, 行y, 宽 as u32, 1),
                色,
            );
        }
        y += 1;
    }
}

/// 只把上方两角做圆角（窗口标题栏用）：下半部分仍是完整实心矩形。
pub fn 填上圆角矩形(目标: &mut dyn 画布, 盒: 矩形, 圆角: u32, 色: 颜色) {
    if 盒.空() || 色.a == 0 {
        return;
    }
    let r = (圆角 as i32)
        .min(盒.宽 as i32 / 2)
        .min(盒.高 as i32 / 2);
    if r <= 0 {
        目标.填矩形(盒, 色);
        return;
    }
    let mut y = 0i32;
    while y < 盒.高 as i32 {
        let 行y = 盒.y + y;
        let mut 左 = 0i32;
        let mut 右 = 0i32;
        if y < r {
            while 左 < r && !圆角内(盒.x + 左, 行y, 矩形::新(盒.x, 盒.y, 盒.宽, r as u32 * 2), r) {
                左 += 1;
            }
            while 右 < r
                && !圆角内(
                    盒.右() as i32 - 1 - 右,
                    行y,
                    矩形::新(盒.x, 盒.y, 盒.宽, r as u32 * 2),
                    r,
                )
            {
                右 += 1;
            }
        }
        let 宽 = 盒.宽 as i32 - 左 - 右;
        if 宽 > 0 {
            目标.填矩形(矩形::新(盒.x + 左, 行y, 宽 as u32, 1), 色);
        }
        y += 1;
    }
}

/// 下圆角在某一行的左/右缩进（窗口内容按行拷贝时用来剪掉方角）。
pub fn 底边圆角缩进(宽: u32, 高: u32, 圆角: u32, 行: i32) -> u32 {
    let r = (圆角 as i32).min(宽 as i32 / 2).min(高 as i32 / 2);
    if r <= 0 || 行 < 高 as i32 - r || 行 < 0 || 行 >= 高 as i32 {
        return 0;
    }
    let 盒 = 矩形::新(0, 高 as i32 - r * 2, 宽, r as u32 * 2);
    let cy = 盒.y + r - 1;
    let dy = 行 - cy;
    let mut 缩 = 0i32;
    while 缩 < r {
        let dx = 缩 - r;
        if dx * dx + dy * dy <= r * r {
            break;
        }
        缩 += 1;
    }
    缩 as u32
}

pub struct 屏幕画布 {
    宽: u32,
    高: u32,
    跨距像素: u32,
    /// 实际绘制目标。屏幕双缓冲开启时指向隐藏后备缓冲，否则与输出相同。
    基址: *mut u32,
    /// 最终扫描输出地址（LFB）。窗口画布等于自己的共享像素缓冲。
    输出基址: *mut u32,
    输出跨距像素: u32,
    /// 屏幕后备缓冲；窗口画布为 null。进程生命周期内不释放。
    后备缓冲: *mut u32,
    /// true 时所有绘制写隐藏缓冲，最后只把损坏矩形 blit 到输出。
    双缓冲: bool,
    /// 自上次呈现以来后备缓冲被写过的瓦片位图（避免大包围盒过度提交）。
    待呈位图: [u64; 待呈字数],
    /// 极端超大分辨率（瓦片数超过位图容量）的保守兜底：每次呈现都整屏复制。
    待呈全: bool,
    /// O(1) 判断有没有待提交瓦片。主循环空闲时每圈都会调呈现，不能每次先扫 2040 个瓦片。
    待呈有: bool,
    /// 裁剪矩形拆成 4 个 int：热路径每像素少一次跨 crate 的 `矩形::包含` 调用。
    裁剪x0: i32,
    裁剪y0: i32,
    裁剪x1: i32,
    裁剪y1: i32,
    绘制计数: u32,
    /// 窗口离屏画布：输入 8042 由桌面任务独占，应用绘制时不能排空。
    不排空: bool,
    /// 「盒子」模式：true = 窗口离屏缓冲，所有绘制（含文字/图标）必须写
    /// `self.基址` 并受 `裁剪` 约束，绝不能调 fbcon 的 LFB 直写接口。
    容器: bool,
}

/// ASCII 码点在内核字库里恒为 1 列（`fbcon_char_width` 对 cp<0x80 直接返回 1），
/// 免掉每个字符一次导出符号调用；中文/emoji 仍走内核查询。
#[inline]
fn 字形列宽(码: u32) -> i32 {
    if 码 < 0x80 {
        1
    } else {
        unsafe { fbcon_char_width(码) }
    }
}

/// 取得帧缓冲并挂起内核控制台输出。返回 `None` = 没有可用帧缓冲。
pub fn 打开屏幕() -> Option<屏幕画布> {
    let mut 宽 = 0u32;
    let mut 高 = 0u32;
    let mut 跨距 = 0u32;
    let mut 基址: *mut u32 = core::ptr::null_mut();
    unsafe {
        if fbcon_get_fb_info(&mut 宽, &mut 高, &mut 跨距, &mut 基址) != 0
            || 基址.is_null()
            || 宽 == 0
            || 高 == 0
        {
            return None;
        }
        FB宽 = (宽 * 100 / 界面缩放值.max(1)).max(1);
        FB高 = (高 * 100 / 界面缩放值.max(1)).max(1);
        FB跨距 = 跨距;
        FB基址 = 基址;
        物理宽 = 宽;
        物理高 = 高;
        // 接管屏幕：先拿到 LFB，再挂起控制台，避免日志与界面抢像素。
        fbcon_suspend();
    }
    let 输出跨距像素 = 跨距 / 4;
    // Chromium/Android 的合成器不会把半成品直接光栅到扫描输出：先画到后备缓冲，
    // 一整帧（场景 + 即时层 + 窗口 + 光标）结束后再按损坏瓦片提交。这样帧内
    // “先铺背景再画菜单/先撤光标再盖章”的中间状态永远不可见。
    // 按档表最大分辨率一次分配，避免改分辨率时重新 kmalloc（ring3 不能释放旧块）。
    // 极端分辨率或堆不足时后备缓冲为 null，继续用直接 LFB 画（功能不丢，退回旧模式）。
    let 影子字节 = match (宽 as usize)
        .checked_mul(高 as usize)
        .and_then(|n| n.checked_mul(4))
    {
        Some(字节) if 字节 != 0 => 字节,
        _ => 0usize,
    };
    let 初始容量 = 影子字节.max(后备缓冲上限);
    let mut 后备缓冲 = core::ptr::null_mut::<u32>();
    let mut 后备容量 = 0usize;
    if 影子字节 != 0 {
        // 先按上限申请；老 32MB 桌面包放不下时退回按当前尺寸申请。
        unsafe {
            let p = kmalloc(初始容量, 1) as *mut u32;
            if !p.is_null() {
                core::ptr::write_bytes(p as *mut u8, 0, 影子字节);
                后备缓冲 = p;
                后备容量 = 初始容量;
            } else {
                let q = kmalloc(影子字节, 1) as *mut u32;
                if !q.is_null() {
                    core::ptr::write_bytes(q as *mut u8, 0, 影子字节);
                    后备缓冲 = q;
                    后备容量 = 影子字节;
                }
            }
        }
    }
    let 双缓冲 = !后备缓冲.is_null();
    unsafe {
        后备缓冲容量 = 后备容量;
    }
    if 双缓冲 {
        日志(b"[GFX] screen shadow buffer ready: draw offscreen, present by damage\n\0".as_ptr(), &[]);
    } else {
        日志(b"[GFX] screen shadow buffer unavailable: fallback to direct LFB\n\0".as_ptr(), &[]);
    }
    Some(屏幕画布 {
        宽,
        高,
        跨距像素: if 双缓冲 { 宽 } else { 输出跨距像素 },
        基址: if 双缓冲 { 后备缓冲 } else { 基址 },
        输出基址: 基址,
        输出跨距像素,
        后备缓冲,
        双缓冲,
        待呈位图: [0u64; 待呈字数],
        待呈全: false,
        待呈有: false,
        裁剪x0: 0,
        裁剪y0: 0,
        裁剪x1: 宽 as i32,
        裁剪y1: 高 as i32,
        绘制计数: 0,
        不排空: false,
        容器: false,
    })
}

/// 桌面进程复用的离屏窗口纹理：最小化/还原时抓取窗口画面，再按快照缩放动画。
/// 借用完整画布接口（含文本/图标），只借出画布不导出帧缓冲指针。
pub struct 动效纹理(屏幕画布);
impl 动效纹理 {
    pub fn 新(w: u32, h: u32) -> Option<Self> {
        let n = (w as usize).checked_mul(h as usize)?;
        if n == 0 || n > 4096 * 2160 {
            return None;
        }
        let p = unsafe { kmalloc(n * 4, 1) as *mut u32 };
        if p.is_null() {
            return None;
        }
        unsafe {
            core::ptr::write_bytes(p as *mut u8, 0, n * 4);
        }
        Some(Self(屏幕画布 {
            宽: w,
            高: h,
            跨距像素: w,
            基址: p,
            输出基址: p,
            输出跨距像素: w,
            后备缓冲: core::ptr::null_mut(),
            双缓冲: false,
            待呈位图: [0u64; 待呈字数],
            待呈全: false,
            待呈有: false,
            裁剪x0: 0,
            裁剪y0: 0,
            裁剪x1: w as i32,
            裁剪y1: h as i32,
            绘制计数: 0,
            不排空: true,
            容器: true,
        }))
    }
    pub fn 匹配(&self, w: u32, h: u32) -> bool {
        self.0.宽 == w && self.0.高 == h
    }
    pub fn 目标(&mut self) -> &mut dyn 画布 {
        &mut self.0
    }
    /// 从画布抓取一块已呈现的最终像素作为动画快照。
    /// 直接复制屏幕像素（而不是在纯色离屏底上重画窗口），才能保住液态玻璃的
    /// 壁纸折射、模糊透射与高光；底图抓取同时用于离屏重画时的折射源。
    pub fn 抓区域(&mut self, 源: &dyn 画布, 全区: 矩形) -> bool {
        if 全区.空()
            || 全区.x < 0
            || 全区.y < 0
            || 全区.宽 != self.0.宽
            || 全区.高 != self.0.高
            || 全区.右() as u32 > 源.宽()
            || 全区.下() as u32 > 源.高()
        {
            return false;
        }
        let 行宽 = self.0.宽 as usize;
        let 跨距 = self.0.跨距像素 as usize;
        let mut 行 = [0u32; 512];
        let mut y = 0usize;
        while y < 全区.高 as usize {
            let mut x = 0usize;
            while x < 行宽 {
                let 段 = (行宽 - x).min(行.len());
                if !源.读行(全区.x + x as i32, 全区.y + y as i32, &mut 行[..段]) {
                    return false;
                }
                let 目 = unsafe {
                    core::slice::from_raw_parts_mut(
                        self.0.基址.add(y * 跨距 + x),
                        段,
                    )
                };
                目.copy_from_slice(&行[..段]);
                x += 段;
            }
            y += 1;
        }
        self.0.待呈位图 = [0u64; 待呈字数];
        self.0.待呈全 = false;
        self.0.待呈有 = false;
        true
    }
    pub fn 数据(&self) -> (&[u32], usize) {
        let w = self.0.宽 as usize;
        (
            unsafe { core::slice::from_raw_parts(self.0.基址, w * self.0.高 as usize) },
            w,
        )
    }
}

/// 当前帧缓冲物理尺寸（不打开屏幕也可查询）。
pub fn 当前物理尺寸() -> (u32, u32) {
    let mut 宽 = 0u32;
    let mut 高 = 0u32;
    let mut 跨距 = 0u32;
    let mut 基址: *mut u32 = core::ptr::null_mut();
    unsafe {
        if fbcon_get_fb_info(&mut 宽, &mut 高, &mut 跨距, &mut 基址) != 0 {
            return (物理宽, 物理高);
        }
    }
    (宽, 高)
}

pub fn 物理屏宽() -> u32 {
    unsafe { 物理宽 }
}

pub fn 物理屏高() -> u32 {
    unsafe { 物理高 }
}

pub fn 界面缩放() -> u32 {
    unsafe { 界面缩放值.max(1) }
}

pub fn 屏幕代数() -> u32 {
    unsafe { 屏幕代数计 }
}

/// 缩放预设档位总数（来自内核显示驱动单一真值源）。
pub fn 缩放档数() -> u32 {
    unsafe { fbcon_zoom_count().max(1) as u32 }
}

/// 第 `i` 档缩放百分比（0 起）。
pub fn 缩放档(i: u32) -> Option<u32> {
    let mut pct = 0i32;
    unsafe {
        if fbcon_zoom_get(i as i32 + 1, &mut pct) == 1 && pct >= 50 && pct <= 400 {
            Some(pct as u32)
        } else {
            None
        }
    }
}

/// 分辨率预设档位总数（来自内核显示驱动单一真值源）。
pub fn 分辨率档数() -> u32 {
    unsafe { fbcon_res_count().max(1) as u32 }
}

/// 第 `i` 档分辨率（0 起）。
pub fn 分辨率档(i: u32) -> Option<(u32, u32)> {
    let mut w = 0i32;
    let mut h = 0i32;
    unsafe {
        if fbcon_res_get(i as i32 + 1, &mut w, &mut h) == 1 && w > 0 && h > 0 {
            Some((w as u32, h as u32))
        } else {
            None
        }
    }
}

/// 设置界面缩放百分比（50..400）。只改逻辑尺寸，不碰内核控制台缩放；
/// 桌面入口每帧据此重建逻辑画布并把画面等比放大到物理帧缓冲。
pub fn 设界面缩放(pct: u32) -> i32 {
    if !(50..=400).contains(&pct) {
        return -2;
    }
    unsafe {
        界面缩放值 = pct;
        if 物理宽 > 0 && 物理高 > 0 {
            FB宽 = (物理宽 * 100 / pct).max(1);
            FB高 = (物理高 * 100 / pct).max(1);
        }
    }
    0
}

/// 立即切换物理分辨率。成功返回 0，之后桌面入口会在下一帧刷新屏幕画布几何。
pub fn 设分辨率(w: u32, h: u32) -> i32 {
    if w == 0 || h == 0 {
        return -2;
    }
    let rc = unsafe { fbcon_set_resolution(w as i32, h as i32) };
    if rc != 0 {
        return rc;
    }
    // 改分辨率会唤醒控制台重绘；立刻再次挂起，避免内核日志盖住桌面。
    unsafe { fbcon_suspend(); }
    let (nw, nh) = 当前物理尺寸();
    unsafe {
        if nw > 0 && nh > 0 {
            物理宽 = nw;
            物理高 = nh;
        }
        let pct = 界面缩放值.max(1);
        FB宽 = (物理宽 * 100 / pct).max(1);
        FB高 = (物理高 * 100 / pct).max(1);
        屏幕代数计 = 屏幕代数计.wrapping_add(1);
    }
    0
}

/// 分辨率切换后刷新物理屏幕画布（尺寸 / 跨距 / 输出基址 / 后备缓冲 / 裁剪）。
pub fn 刷新物理画布(画布: &mut 屏幕画布) -> bool {
    let mut 宽 = 0u32;
    let mut 高 = 0u32;
    let mut 跨距 = 0u32;
    let mut 基址: *mut u32 = core::ptr::null_mut();
    unsafe {
        if fbcon_get_fb_info(&mut 宽, &mut 高, &mut 跨距, &mut 基址) != 0
            || 基址.is_null()
            || 宽 == 0
            || 高 == 0
            || 跨距 == 0
        {
            return false;
        }
        物理宽 = 宽;
        物理高 = 高;
        let pct = 界面缩放值.max(1);
        FB宽 = (宽 * 100 / pct).max(1);
        FB高 = (高 * 100 / pct).max(1);
        FB跨距 = 跨距;
        FB基址 = 基址;
        let 输出跨距像素 = 跨距 / 4;
        let 影子字节 = match (宽 as usize)
            .checked_mul(高 as usize)
            .and_then(|n| n.checked_mul(4))
        {
            Some(字节) if 字节 != 0 => 字节,
            _ => 0usize,
        };
        let mut 后备 = 画布.后备缓冲;
        if 影子字节 == 0 {
            后备 = core::ptr::null_mut();
            后备缓冲容量 = 0;
        } else if 后备.is_null() || 后备缓冲容量 < 影子字节 {
            // 正常启动已按 后备缓冲上限 一次分配，档表内任何分辨率都走复用分支；
            // 只有超过档表上限（或启动时堆紧张退回过按尺寸申请）才会重新申请。
            // ring3 无法归还旧块，申请失败就如实退回直写 LFB（写诊断日志）。
            let 申请量 = 影子字节.max(后备缓冲上限);
            let mut p = kmalloc(申请量, 1) as *mut u32;
            let mut 新容量 = 申请量;
            if p.is_null() && 申请量 != 影子字节 {
                p = kmalloc(影子字节, 1) as *mut u32;
                新容量 = 影子字节;
            }
            if p.is_null() {
                后备 = core::ptr::null_mut();
                后备缓冲容量 = 0;
            } else {
                core::ptr::write_bytes(p as *mut u8, 0, 影子字节);
                后备 = p;
                后备缓冲容量 = 新容量;
            }
        } else {
            core::ptr::write_bytes(后备 as *mut u8, 0, 影子字节);
        }
        if 后备.is_null() {
            日志(b"[GFX] resize: shadow buffer unavailable, fallback to direct LFB\n\0".as_ptr(), &[]);
        }
        let 双缓冲 = !后备.is_null();
        画布.宽 = 宽;
        画布.高 = 高;
        画布.跨距像素 = if 双缓冲 { 宽 } else { 输出跨距像素 };
        画布.基址 = if 双缓冲 { 后备 } else { 基址 };
        画布.输出基址 = 基址;
        画布.输出跨距像素 = 输出跨距像素;
        画布.后备缓冲 = 后备;
        画布.双缓冲 = 双缓冲;
        画布.待呈位图 = [0u64; 待呈字数];
        画布.待呈全 = 双缓冲;
        画布.待呈有 = 双缓冲;
        画布.裁剪x0 = 0;
        画布.裁剪y0 = 0;
        画布.裁剪x1 = 宽 as i32;
        画布.裁剪y1 = 高 as i32;
        画布.绘制计数 = 0;
    }
    true
}

/// 界面缩放 != 100 时的逻辑画布（桌面按缩小后的逻辑尺寸布局并绘制）。
/// 缓冲按最大需求复用，避免反复切换缩放把 ring3 堆吃光。
pub fn 准备逻辑画布(宽: u32, 高: u32) -> Option<屏幕画布> {
    if 宽 == 0 || 高 == 0 {
        return None;
    }
    let 像素 = (宽 as usize).checked_mul(高 as usize)?;
    if 像素 == 0 {
        return None;
    }
    let 字节 = 像素.checked_mul(4)?;
    unsafe {
        if 逻辑缓冲指针.is_null() || 逻辑缓冲容量 < 字节 {
            let p = kmalloc(字节, 1) as *mut u32;
            if p.is_null() {
                return None;
            }
            逻辑缓冲指针 = p;
            逻辑缓冲容量 = 字节;
        }
        core::ptr::write_bytes(逻辑缓冲指针 as *mut u8, 0, 字节);
        Some(屏幕画布 {
            宽,
            高,
            跨距像素: 宽,
            基址: 逻辑缓冲指针,
            输出基址: 逻辑缓冲指针,
            输出跨距像素: 宽,
            后备缓冲: core::ptr::null_mut(),
            双缓冲: false,
            待呈位图: [0u64; 待呈字数],
            待呈全: false,
            待呈有: false,
            裁剪x0: 0,
            裁剪y0: 0,
            裁剪x1: 宽 as i32,
            裁剪y1: 高 as i32,
            绘制计数: 0,
            不排空: false,
            容器: false,
        })
    }
}

/// 把逻辑画布上的一块源区域等比放大（最近邻）写入物理画布并标记目标脏瓦片。
/// 垂直方向相邻物理行常映射到同一逻辑行，直接复用上一行结果减少计算。
fn 缩放区域(
    源: &屏幕画布,
    目: &mut 屏幕画布,
    sx0: usize,
    sy0: usize,
    sx1: usize,
    sy1: usize,
) {
    let 源宽 = 源.宽 as usize;
    let 源高 = 源.高 as usize;
    let 目宽 = 目.宽 as usize;
    let 目高 = 目.高 as usize;
    if 源宽 == 0 || 源高 == 0 || 目宽 == 0 || 目高 == 0 {
        return;
    }
    let sx0 = sx0.min(源宽);
    let sx1 = sx1.min(源宽);
    let sy0 = sy0.min(源高);
    let sy1 = sy1.min(源高);
    if sx1 <= sx0 || sy1 <= sy0 {
        return;
    }
    // 目标区间保守向两侧取整，保证源区域对应的目标像素全覆盖。
    let dx0 = ((sx0 * 目宽) / 源宽).min(目宽);
    let dx1 = (((sx1 * 目宽) + 源宽 - 1) / 源宽).min(目宽);
    let dy0 = ((sy0 * 目高) / 源高).min(目高);
    let dy1 = (((sy1 * 目高) + 源高 - 1) / 源高).min(目高);
    if dx1 <= dx0 || dy1 <= dy0 {
        return;
    }
    let 目跨距 = 目.跨距像素 as usize;
    let 源跨距 = 源.跨距像素 as usize;
    let mut 上sy = usize::MAX;
    let mut py = dy0;
    unsafe {
        while py < dy1 {
            let mut sy = (py * 源高) / 目高;
            if sy >= 源高 {
                sy = 源高 - 1;
            }
            let 目行 = 目.基址.add(py * 目跨距);
            if sy == 上sy && py > dy0 {
                let 上行 = 目.基址.add((py - 1) * 目跨距);
                core::ptr::copy_nonoverlapping(上行.add(dx0), 目行.add(dx0), dx1 - dx0);
            } else {
                上sy = sy;
                let 源行 = 源.基址.add(sy * 源跨距);
                let mut px = dx0;
                while px < dx1 {
                    let mut sx = (px * 源宽) / 目宽;
                    if sx >= 源宽 {
                        sx = 源宽 - 1;
                    }
                    *目行.add(px) = *源行.add(sx);
                    px += 1;
                }
            }
            py += 1;
        }
    }
    目.标待呈(dx0 as i32, dy0 as i32, dx1 as i32, dy1 as i32);
}

/// 把逻辑画布自上次呈现以来写过的脏瓦片等比放大到物理画布并标记提交。
/// 缩放 != 100 时桌面只在有绘制/光标移动时提交（空闲帧是 O(1) no-op）。
pub fn 缩放呈现(源: &mut 屏幕画布, 目: &mut 屏幕画布) {
    if 源.基址.is_null()
        || 目.基址.is_null()
        || 源.宽 == 0
        || 源.高 == 0
        || 目.宽 == 0
        || 目.高 == 0
    {
        源.待呈全 = false;
        源.待呈有 = false;
        源.待呈位图 = [0u64; 待呈字数];
        return;
    }
    if !源.待呈有 && !源.待呈全 {
        return;
    }
    let 网格 = 源.待呈网格();
    if 源.待呈全 || 网格.is_none() {
        缩放区域(源, 目, 0, 0, 源.宽 as usize, 源.高 as usize);
    } else if let Some((列数, 行数)) = 网格 {
        let 瓦 = 待呈瓦边 as usize;
        let 源宽 = 源.宽 as usize;
        let 源高 = 源.高 as usize;
        let mut 行 = 0usize;
        while 行 < 行数 {
            let mut 列 = 0usize;
            while 列 < 列数 {
                let idx = 行 * 列数 + 列;
                if (源.待呈位图[idx >> 6] >> (idx & 63)) & 1 == 0 {
                    列 += 1;
                    continue;
                }
                let 起列 = 列;
                while 列 < 列数 {
                    let j = 行 * 列数 + 列;
                    if (源.待呈位图[j >> 6] >> (j & 63)) & 1 == 0 {
                        break;
                    }
                    列 += 1;
                }
                let sx0 = 起列 * 瓦;
                let sx1 = (列 * 瓦).min(源宽);
                let sy0 = 行 * 瓦;
                let sy1 = ((行 + 1) * 瓦).min(源高);
                缩放区域(源, 目, sx0, sy0, sx1, sy1);
            }
            行 += 1;
        }
    }
    源.待呈位图 = [0u64; 待呈字数];
    源.待呈全 = false;
    源.待呈有 = false;
}

/// 应用窗口的离屏画布：像素来自 Rust 共享区用 kmalloc 分配的缓冲，不是 LFB。
///
/// 参考第一代 `window_create` 的 `back_buffer`：应用只管往这块内存画，
/// 桌面任务按 Z 序合成到 LFB。这样窗口之间不会互相覆盖，桌面也不必停摆。
pub fn 打开窗口画布() -> Option<(u32, 屏幕画布)> {
    let 号 = 共享窗口::认领();
    if 号 == 无窗口号 {
        return None;
    }
    let mut w = 0u32;
    let mut h = 0u32;
    unsafe {
        let mut x0 = 0i32;
        let mut y0 = 0i32;
        if 共享窗口::几何(号, &mut x0, &mut y0, &mut w, &mut h) == 0 {
            return None;
        }
        let p = 共享窗口::像素(号);
        if p.is_null() || w == 0 || h == 0 {
            return None;
        }
        // 应用里的 `屏宽/屏高` 语义变成"客户区尺寸"，布局自动跟着窗口走。
        FB宽 = w;
        FB高 = h;
        FB跨距 = w * 4;
        FB基址 = p;
    Some((
        号,
        屏幕画布 {
                宽: w,
                高: h,
                跨距像素: w,
                基址: p,
                输出基址: p,
                输出跨距像素: w,
                后备缓冲: core::ptr::null_mut(),
                双缓冲: false,
                待呈位图: [0u64; 待呈字数],
                待呈全: false,
                待呈有: false,
                裁剪x0: 0,
                裁剪y0: 0,
                裁剪x1: w as i32,
                裁剪y1: h as i32,
                绘制计数: 0,
                不排空: true,
                容器: true,
            },
        ))
    }
}

/// 内核窗口槽的无效号。
pub const 无窗口号: u32 = u32::MAX;
/// 窗口状态（与 Rust 共享区 共享窗口.rs 一致）。
pub const 窗口正常: u32 = 0;
pub const 窗口最小化: u32 = 1;
pub const 窗口请求关闭: u32 = 2;

/// 窗口事件类型（桌面向槽投递、应用从槽取出）。
pub const 事件移动: u32 = 1;
pub const 事件按下: u32 = 2;
pub const 事件抬起: u32 = 3;
pub const 事件滚轮: u32 = 4;
pub const 事件键盘: u32 = 5;
pub const 事件离开: u32 = 6;

/// 读窗口当前几何。
pub fn 窗口几何(号: u32) -> (i32, i32, u32, u32) {
    let mut x = 0i32;
    let mut y = 0i32;
    let mut w = 0u32;
    let mut h = 0u32;
    共享窗口::几何(号, &mut x, &mut y, &mut w, &mut h);
    (x, y, w, h)
}

pub fn 窗口状态(号: u32) -> u32 {
    共享窗口::状态(号)
}

pub fn 窗口标脏(号: u32) {
    共享窗口::标脏(号)
}

/// 应用按 (宽, 高) 完整绘制完一帧后提交布局尺寸与脏位。
pub fn 窗口标脏布局(号: u32, 宽: u32, 高: u32) {
    共享窗口::标脏布局(号, 宽, 高)
}

/* ---- 桌面侧：窗口槽的创建/几何/状态/事件/像素读取（纯 Rust 共享区） ---- */

pub fn 窗口创建(号: u32, x: i32, y: i32, 宽: u32, 高: u32, 标题: &[u8]) -> bool {
    共享窗口::创建(号, x, y, 宽, 高, 标题) != 0
}

pub fn 窗口销毁(号: u32) {
    共享窗口::销毁(号);
}

pub fn 窗口设几何(号: u32, x: i32, y: i32, 宽: u32, 高: u32) {
    共享窗口::设几何(号, x, y, 宽, 高);
}

pub fn 窗口设状态(号: u32, 状态: u32) {
    共享窗口::设状态(号, 状态);
}

pub fn 窗口设焦点(号: u32) {
    共享窗口::设焦点(号);
}

pub fn 窗口投递(号: u32, 类型: u32, x: i32, y: i32, 数据: u32) {
    共享窗口::投递(号, 类型, x, y, 数据);
}

pub fn 窗口列表(出: &mut [u32; 8]) -> usize {
    let mut n = 0;
    while n < 出.len() {
        let 号 = 共享窗口::枚举(n as u32);
        if 号 == 无窗口号 {
            break;
        }
        出[n] = 号;
        n += 1;
    }
    n
}

pub fn 窗口标题(号: u32, 出: &mut [u8]) -> usize {
    共享窗口::标题(号, 出) as usize
}

/// 窗口绑定的应用任务 tid（注意：某些应用任务上下文里它可能是 0）。
pub fn 窗口任务(号: u32) -> u32 {
    共享窗口::tid(号)
}

/// 应用是否已经认领该窗口槽。判断"应用有没有跑起来"必须用它，
/// 不能用 tid 是否为 0 —— 实测应用任务里 sched_current_tid() 会返回 0，
/// 导致桌面误判"未启动"并每帧拿提示覆盖掉应用的正常内容。
pub fn 窗口已认领(号: u32) -> bool {
    共享窗口::已认领(号) != 0
}

pub fn 任务存活(tid: u32) -> bool {
    unsafe { app_task_alive(tid) != 0 }
}

pub fn 窗口脏(号: u32) -> bool {
    共享窗口::脏(号) != 0
}

pub fn 窗口清脏(号: u32) {
    共享窗口::清脏(号);
}

/// 请求关闭一个窗口（任务管理器的"结束窗口"用）。
/// 只置共享区状态，应用主循环看到后自行退出，桌面随后回收槽。
pub fn 请求关闭窗口(号: u32) -> bool {
    共享窗口::请求关闭(号) != 0
}

/// 窗口是否持有焦点。
pub fn 窗口聚焦(号: u32) -> bool {
    共享窗口::聚焦(号) != 0
}

/// 该窗口绑定的任务是否还在（0 = 尚未认领）。
pub fn 窗口任务号(号: u32) -> u32 {
    窗口任务(号)
}

/* ---- 系统设置：纯用户态 ----
 * 原来由内核 `Aura内核/系统设置.c` 提供 g_sys[16] 全局区，本质是
 * "两个独立任务没有 IPC 时的补丁"。现已全部搬到应用层：
 *   · 唯一持久化载体 = `<家目录>/settings.json`（设置应用写，桌面/图形引擎读）；
 *   · 进程内保留一份缓存，让"设键 → 取键"在本进程立即闭环（如滚轮调音量）；
 *   · 跨进程更新靠按需重读该文件（SET_REFRESH_US 节流），设置应用一改即可见；
 *   · 壁纸版本改为对 `<家目录>/wallpaper.cfg` 内容做哈希（同样节流），
 *     内核不再有壁纸计数器，也就不存在"键号越界导致版本号永远 0"的隐患。
 */

pub const 键主题: u32 = 0;
pub const 键音量: u32 = 1;
pub const 键静音: u32 = 2;
pub const 键亮度: u32 = 3;
pub const 键鼠标速度: u32 = 4;
pub const 键键盘速度: u32 = 5;
pub const 键触控板: u32 = 6;
pub const 键强调色: u32 = 7;
pub const 键壁纸: u32 = 8;

const 设置键数: usize = 9;
/// 重读 settings.json / wallpaper.cfg 的最小间隔（微秒）：300ms。
const 设置刷新微秒: u64 = 300_000;
/// 本进程设过的键在这么久内不被文件值覆盖（避免滚轮调音量被旧文件顶回去）。
const 设置本地保护微秒: u64 = 2_000_000;

const 设置默认: [u32; 设置键数] = [2, 60, 0, 80, 50, 50, 1, 0, 0];
const 设置字段名: [&[u8]; 设置键数] = [
    b"theme",
    b"volume",
    b"mute",
    b"brightness",
    b"mouse_speed",
    b"kb_speed",
    b"touchpad",
    b"accent",
    b"wallpaper",
];

static mut 设置值: [u32; 设置键数] = 设置默认;
static mut 设置有效: [bool; 设置键数] = [false; 设置键数];
static mut 设置本地时刻: [u64; 设置键数] = [0; 设置键数];
static mut 设置时刻: u64 = 0;
static mut 壁纸哈希: u32 = 0;
static mut 壁纸时刻: u64 = 0;

/// 拼 `<家目录>/<名>` 到缓冲（含结尾 0），返回字节长度。
fn 家路径(缓冲: &mut [u8], 名: &[u8]) -> usize {
    let mut n = 0usize;
    unsafe {
        let 家 = 家目录();
        if !家.is_null() {
            let mut i = 0isize;
            while *家.offset(i) != 0 && n + 1 < 缓冲.len() {
                缓冲[n] = *家.offset(i);
                n += 1;
                i += 1;
            }
        }
    }
    for &b in 名 {
        if n + 1 >= 缓冲.len() {
            break;
        }
        缓冲[n] = b;
        n += 1;
    }
    缓冲[n] = 0;
    n
}

/// 在扁平 JSON 里找 `"名": 值`，返回值片段（到 , } 换行 为止）。
fn 找字段<'a>(源: &'a [u8], 名: &[u8]) -> Option<&'a [u8]> {
    let mut i = 0usize;
    while i + 名.len() + 1 < 源.len() {
        if 源[i] != b'"' {
            i += 1;
            continue;
        }
        let mut j = i + 1;
        while j < 源.len() && 源[j] != b'"' {
            j += 1;
        }
        if j >= 源.len() {
            break;
        }
        if &源[i + 1..j] == 名 {
            let mut k = j + 1;
            while k < 源.len()
                && (源[k] == b' '
                    || 源[k] == b'\t'
                    || 源[k] == b'\r'
                    || 源[k] == b'\n'
                    || 源[k] == b':')
            {
                k += 1;
            }
            let mut e = k;
            while e < 源.len()
                && 源[e] != b','
                && 源[e] != b'}'
                && 源[e] != b'\n'
                && 源[e] != b'\r'
            {
                e += 1;
            }
            return Some(&源[k..e]);
        }
        i = j + 1;
    }
    None
}

/// `true/false` 或十进制整数 → u32。
fn 字段值(片: &[u8]) -> u32 {
    if 片.len() >= 4 && &片[..4] == b"true" {
        return 1;
    }
    if 片.len() >= 5 && &片[..5] == b"false" {
        return 0;
    }
    let mut v: u32 = 0;
    let mut 有 = false;
    for &c in 片 {
        if c.is_ascii_digit() {
            v = v.saturating_mul(10).saturating_add((c - b'0') as u32);
            有 = true;
        } else if 有 {
            break;
        }
    }
    v
}

fn 设置重载(现在: u64) {
    unsafe {
        设置时刻 = 现在;
        let mut 路径 = [0u8; 256];
        let n = 家路径(&mut 路径, b"/settings.json");
        let mut 缓冲 = [0u8; 1024];
        let 读 = 读文件(&路径[..n], &mut 缓冲);
        if 读 == 0 {
            return; /* 没有设置文件：保留默认值 */
        }
        let 长 = 读.min(缓冲.len());
        let 源 = &缓冲[..长];
        let mut i = 0usize;
        while i < 设置键数 {
            if 现在.wrapping_sub(设置本地时刻[i]) > 设置本地保护微秒 {
                if let Some(片) = 找字段(源, 设置字段名[i]) {
                    设置值[i] = 字段值(片);
                    设置有效[i] = true;
                }
            }
            i += 1;
        }
    }
}

/// 本进程内即时生效；跨进程由设置应用改写 settings.json 后自然同步。
pub fn 设键(键: u32, 值: u32) {
    let i = 键 as usize;
    if i >= 设置键数 {
        return;
    }
    unsafe {
        设置值[i] = 值;
        设置有效[i] = true;
        设置本地时刻[i] = 微秒();
    }
}

pub fn 取键(键: u32) -> u32 {
    let i = 键 as usize;
    if i >= 设置键数 {
        return 0;
    }
    unsafe {
        let 现在 = 微秒();
        // 只按时间节流：旧实现把 `!设置有效[i]` 也作为立即重载条件，文件不存在
        // 或缺少某个键时，桌面每帧 4 次取键都会完整重读一次 settings.json。
        if 设置时刻 == 0 || 现在.wrapping_sub(设置时刻) > 设置刷新微秒 {
            设置重载(现在);
        }
        if 设置有效[i] {
            设置值[i]
        } else {
            设置默认[i]
        }
    }
}

fn 哈希32(数据: &[u8]) -> u32 {
    let mut h: u32 = 2_166_136_261; /* FNV-1a */
    for &b in 数据 {
        h ^= b as u32;
        h = h.wrapping_mul(16_777_619);
    }
    h
}

/// 设置应用写完 `<家目录>/wallpaper.cfg` 后调用；对其它进程无副作用，
/// 它们靠 300ms 的内容哈希轮询发现变化。
pub fn 壁纸已变更() {
    unsafe { 壁纸时刻 = 0 };
}

/// 壁纸版本 = wallpaper.cfg 内容哈希（无文件时为 0，桌面据此跳过重载）。
pub fn 壁纸版本() -> u32 {
    unsafe {
        let 现在 = 微秒();
        if 壁纸时刻 == 0 || 现在.wrapping_sub(壁纸时刻) > 设置刷新微秒 {
            壁纸时刻 = 现在;
            let mut 路径 = [0u8; 256];
            let n = 家路径(&mut 路径, b"/wallpaper.cfg");
            let mut 缓冲 = [0u8; 256];
            let 读 = 读文件(&路径[..n], &mut 缓冲);
            壁纸哈希 = if 读 > 0 {
                哈希32(&缓冲[..读.min(缓冲.len())])
            } else {
                0
            };
        }
        壁纸哈希
    }
}

/// 手动注入滚轮档数（供 USB HID 等外部输入源；PS/2 中键拖动在内核侧注入）。
pub fn 推滚轮(档: i8) {
    unsafe { mouse_wheel_push(档) };
}

pub fn 取滚轮() -> i32 {
    unsafe { mouse_get_wheel_delta() }
}

/// 取窗口离屏像素（B,G,R,A 字节序，即小端 ARGB u32）供桌面合成。
/// 返回的 (宽, 高) 是内容缓冲实际布局尺寸（应用上次完整绘制时的尺寸），
/// 不一定等于当前窗口几何 —— 合成器必须按布局尺寸读缓冲，布局≠几何时
/// 自行缩放预览，绝不能按新几何逐行硬读旧布局像素。
/// 缓冲由 Rust 共享区用 kmalloc 持有，直到窗口销毁。
pub fn 窗口像素(号: u32) -> Option<(&'static [u8], u32, u32)> {
    let mut w = 0u32;
    let mut h = 0u32;
    if 共享窗口::布局尺寸(号, &mut w, &mut h) == 0 {
        return None;
    }
    let n = (w as usize).checked_mul(h as usize)?.checked_mul(4)?;
    let p = 共享窗口::像素(号) as *const u8;
    if p.is_null() || n == 0 {
        return None;
    }
    Some((unsafe { core::slice::from_raw_parts(p, n) }, w, h))
}

/// 从窗口事件队列取一条，转成引擎的 `事件`（坐标已是客户区相对坐标）。
pub fn 窗口取事件(号: u32) -> Option<事件> {
    let mut 类型 = 0u32;
    let mut x = 0i32;
    let mut y = 0i32;
    let mut 数据 = 0u32;
    if 共享窗口::取事件(号, &mut 类型, &mut x, &mut y, &mut 数据) == 0 {
        return None;
    }
    let 位置 = 点::新(x, y);
    match 类型 {
        事件移动 => Some(事件::移动(位置)),
        事件按下 => Some(事件::按下 {
            位置,
            键: 按键::从码((数据 & 0xFF) as u8),
            双击: 数据 & 0x100 != 0,
            修饰: 修饰键::无,
        }),
        事件抬起 => Some(事件::抬起 {
            位置,
            键: 按键::从码((数据 & 0xFF) as u8),
            修饰: 修饰键::无,
        }),
        事件滚轮 => Some(事件::滚轮 {
            位置,
            增量: (数据 as i32) as i16,
            修饰: 修饰键::无,
        }),
        事件键盘 => Some(事件::键盘 {
            码: 数据 & 0xFFFF,
            按下: 数据 & 0x10000 != 0,
            修饰: 修饰键::无,
            重复: false,
        }),
        事件离开 => Some(事件::离开),
        _ => None,
    }
}

impl 屏幕画布 {
    #[inline]
    fn 待呈网格(&self) -> Option<(usize, usize)> {
        let 列 = ((self.宽 as usize) + (待呈瓦边 as usize - 1)) / (待呈瓦边 as usize);
        let 行 = ((self.高 as usize) + (待呈瓦边 as usize - 1)) / (待呈瓦边 as usize);
        if 列 == 0 || 行 == 0 || 列.saturating_mul(行) > 待呈位数 {
            None
        } else {
            Some((列, 行))
        }
    }

    /// 记录后备缓冲实际被写到的像素范围。只置位 32×32 瓦片：
    /// 多块不相邻的 damage（例如光标旧位置和新位置）不会被一个覆盖全屏的
    /// 包围盒合并，呈现时只复制真正写过的瓦片。
    #[inline]
    fn 标待呈(&mut self, x0: i32, y0: i32, x1: i32, y1: i32) {
        if self.待呈全 {
            return;
        }
        let 宽 = self.宽 as i32;
        let 高 = self.高 as i32;
        let x0 = x0.max(0);
        let y0 = y0.max(0);
        let x1 = x1.min(宽);
        let y1 = y1.min(高);
        if x1 <= x0 || y1 <= y0 {
            return;
        }
        let (列数, _) = match self.待呈网格() {
            Some(v) => v,
            None => {
                self.待呈全 = true;
                self.待呈有 = true;
                return;
            }
        };
        let 瓦 = 待呈瓦边;
        let 列0 = (x0 / 瓦) as usize;
        let 列1 = ((x1 - 1) / 瓦) as usize;
        let 行0 = (y0 / 瓦) as usize;
        let 行1 = ((y1 - 1) / 瓦) as usize;
        let mut 行 = 行0;
        while 行 <= 行1 {
            let mut 列 = 列0;
            while 列 <= 列1 {
                let idx = 行 * 列数 + 列;
                self.待呈位图[idx >> 6] |= 1u64 << (idx & 63);
                列 += 1;
            }
            行 += 1;
        }
        self.待呈有 = true;
    }

    /// 将一个已经完成合成的矩形从隐藏缓冲刷到扫描输出。按 64 位批量写，
    /// 并在每行之后继续排空 8042：呈现期间也绝不能让鼠标输入丢包。
    fn 刷出(&mut self, x0: i32, y0: i32, x1: i32, y1: i32) {
        let 宽 = (x1 - x0) as usize;
        if 宽 == 0 {
            return;
        }
        let mut y = y0;
        while y < y1 {
            unsafe {
                let mut 源 = self
                    .基址
                    .add(y as usize * self.跨距像素 as usize + x0 as usize);
                let mut 目 = self
                    .输出基址
                    .add(y as usize * self.输出跨距像素 as usize + x0 as usize);
                let mut i = 0usize;
                while i + 2 <= 宽 {
                    let v = core::ptr::read_unaligned(源 as *const u64);
                    core::ptr::write_unaligned(目 as *mut u64, v);
                    源 = 源.add(2);
                    目 = 目.add(2);
                    i += 2;
                }
                if i < 宽 {
                    *目 = *源;
                }
            }
            self.排空累计(宽 as u32);
            y += 1;
        }
        unsafe { aura_gpu_flush_rect(x0 as u32, y0 as u32, 宽 as u32, (y1 - y0) as u32); }
    }

    fn 清待呈位图(&mut self) {
        let mut i = 0;
        while i < 待呈字数 {
            self.待呈位图[i] = 0;
            i += 1;
        }
        self.待呈有 = false;
    }

    /// 把自上次呈现以来写过的瓦片提交到扫描输出。
    ///
    /// 调用时机：必须等场景、即时层、窗口合成、软件光标全部画完之后。
    /// 返回 true 表示真的复制了像素；没有新绘制时是 O(1) 的 no-op。
    /// 后备缓冲分配失败时 `双缓冲=false`，本函数也是 no-op，调用方直接画在 LFB 上。
    pub fn 呈现(&mut self) -> bool {
        if !self.双缓冲 || self.输出基址.is_null() || self.后备缓冲.is_null() {
            return false;
        }
        if !self.待呈有 && !self.待呈全 {
            return false;
        }
        if self.待呈全 {
            self.待呈全 = false;
            self.清待呈位图();
            self.刷出(0, 0, self.宽 as i32, self.高 as i32);
            return true;
        }
        let (列数, 行数) = match self.待呈网格() {
            Some(v) => v,
            None => return false,
        };
        let mut 有 = false;
        let 瓦 = 待呈瓦边;
        let mut 行 = 0usize;
        while 行 < 行数 {
            let mut 列 = 0usize;
            while 列 < 列数 {
                let idx = 行 * 列数 + 列;
                let 已脏 = (self.待呈位图[idx >> 6] >> (idx & 63)) & 1 != 0;
                if !已脏 {
                    列 += 1;
                    continue;
                }
                let 起列 = 列;
                while 列 < 列数 {
                    let j = 行 * 列数 + 列;
                    if (self.待呈位图[j >> 6] >> (j & 63)) & 1 == 0 {
                        break;
                    }
                    列 += 1;
                }
                let x0 = 起列 as i32 * 瓦;
                let x1 = ((列 as i32) * 瓦).min(self.宽 as i32);
                let y0 = 行 as i32 * 瓦;
                let y1 = ((行 as i32 + 1) * 瓦).min(self.高 as i32);
                self.刷出(x0, y0, x1, y1);
                有 = true;
            }
            行 += 1;
        }
        self.清待呈位图();
        有
    }

    pub fn 是否双缓冲(&self) -> bool {
        self.双缓冲
    }

    #[inline]
    fn 排空累计(&mut self, 像素: u32) {
        if self.不排空 {
            return;
        }
        self.绘制计数 += 像素;
        if self.绘制计数 >= 排空间隔 {
            self.绘制计数 = 0;
            // 内核接口每次只取 1 字节；必须像输入.每圈那样一直取到空。
            // 只调用一次会在两字节之间留下空窗，下一字节覆盖未读包 → 鼠标
            // 相对位移错位成几百像素的跳变。
            let mut 次 = 0u32;
            while 次 < 128 {
                次 += 1;
                if unsafe { ps2_input_poll_ex() } == 0 {
                    break;
                }
            }
        }
    }

    fn 取像素(&self, x: i32, y: i32) -> u32 {
        if x < 0 || y < 0 || x as u32 >= self.宽 || y as u32 >= self.高 {
            return 0;
        }
        unsafe { *self.基址.add(y as usize * self.跨距像素 as usize + x as usize) }
    }

    /* ===== 「盒子」渲染：只写 self.基址（窗口离屏缓冲），逐像素裁剪 =====
       背景：fbcon_draw_glyph / fbcon_draw_color_scaled 是直写内核 LFB 的，
       窗口应用一调，文字就按应用坐标(0,0)跑到屏幕左上角，还会越界 #PF。 */

    #[inline]
    #[allow(dead_code)]
    fn 盒内点(&mut self, x: i32, y: i32, 色: u32) {
        if x < self.裁剪x0 || y < self.裁剪y0 || x >= self.裁剪x1 || y >= self.裁剪y1 {
            return;
        }
        if x < 0 || y < 0 || x as u32 >= self.宽 || y as u32 >= self.高 {
            return;
        }
        unsafe {
            *self.基址.add(y as usize * self.跨距像素 as usize + x as usize) = 色;
        }
    }

    /// 把 B,G,R,A 位图缩放到盒子并 alpha 混合。
    ///
    /// 缩小用面积覆盖平均（盒式低通，抗锯齿），放大用双线性插值；颜色按
    /// 预乘 alpha 加权，透明边缘不会出现暗边/白边。同尺寸走逐像素快速路径。
    fn 盒内位图(&mut self, 源: &[u8], sw: u32, sh: u32, dx: i32, dy: i32, dw: u32, dh: u32) {
        if sw == 0 || sh == 0 || dw == 0 || dh == 0 || self.基址.is_null() {
            return;
        }
        if 源.len() < (sw as usize) * (sh as usize) * 4 {
            return;
        }
        /* 只扫描当前裁剪区内的目标像素，避免按整张源图空转。 */
        let x0 = dx.max(self.裁剪x0);
        let y0 = dy.max(self.裁剪y0);
        let x1 = dx.saturating_add(dw as i32).min(self.裁剪x1);
        let y1 = dy.saturating_add(dh as i32).min(self.裁剪y1);
        if x1 <= x0 || y1 <= y0 {
            return;
        }
        self.标待呈(x0, y0, x1, y1);
        let 跨距 = self.跨距像素 as usize;
        let 基 = self.基址 as *mut u32;
        let 宽 = (x1 - x0) as u32;
        let 源指针 = 源.as_ptr();

        if sw == dw && sh == dh {
            let mut py = y0;
            while py < y1 {
                let sy = (py - dy) as usize;
                let 源行 = sy * sw as usize * 4;
                let 目行 = py as usize * 跨距;
                let mut px = x0;
                while px < x1 {
                    let sx = (px - dx) as usize;
                    let si = 源行 + sx * 4;
                    let a = unsafe { *源指针.add(si + 3) };
                    if a != 0 {
                        let b = unsafe { *源指针.add(si) } as u32;
                        let g = unsafe { *源指针.add(si + 1) } as u32;
                        let r = unsafe { *源指针.add(si + 2) } as u32;
                        unsafe { 写入混合像素(基, 目行 + px as usize, r, g, b, a as u32); }
                    }
                    px += 1;
                }
                self.排空累计(宽);
                py += 1;
            }
            return;
        }

        let mut py = y0;
        while py < y1 {
            let ty = (py - dy) as u32;
            let 目行 = py as usize * 跨距;
            let mut px = x0;
            while px < x1 {
                let tx = (px - dx) as u32;
                let mut 权重和 = 0u64;
                let mut 和a = 0u64;
                let mut 和r = 0u64;
                let mut 和g = 0u64;
                let mut 和b = 0u64;
                let mut 纵 = 轴抽头::新建(ty, sh, dh);
                while let Some((sy, wy)) = 纵.下一个() {
                    let 源行 = sy as usize * sw as usize * 4;
                    let mut 横 = 轴抽头::新建(tx, sw, dw);
                    while let Some((sx, wx)) = 横.下一个() {
                        let w = wy as u64 * wx as u64;
                        权重和 += w;
                        let si = 源行 + sx as usize * 4;
                        let a = unsafe { *源指针.add(si + 3) } as u64;
                        if a != 0 {
                            let aw = a * w;
                            和a += aw;
                            和b += unsafe { *源指针.add(si) } as u64 * aw;
                            和g += unsafe { *源指针.add(si + 1) } as u64 * aw;
                            和r += unsafe { *源指针.add(si + 2) } as u64 * aw;
                        }
                    }
                }
                if 权重和 != 0 && 和a != 0 {
                    let a = ((和a + (权重和 >> 1)) / 权重和).min(255) as u32;
                    if a != 0 {
                        let r = ((和r + (和a >> 1)) / 和a).min(255) as u32;
                        let g = ((和g + (和a >> 1)) / 和a).min(255) as u32;
                        let b = ((和b + (和a >> 1)) / 和a).min(255) as u32;
                        unsafe { 写入混合像素(基, 目行 + px as usize, r, g, b, a); }
                    }
                }
                px += 1;
            }
            // 按行让出一次 8042 轮询，大位图不会饿死输入。
            self.排空累计(宽);
            py += 1;
        }
    }

    /// 在盒子内画一个字：铺格底 → 彩色字库优先 → 16x16 单色点阵。
    fn 盒内字形(&mut self, cp: u32, x: i32, y: i32, 宽: i32, fg: u32, bg: u32) {
        // 字格底走裁剪后的批量矩形，不再为裁剪区外逐像素空转。
        self.填矩形(矩形::新(x, y, 宽.max(0) as u32, 16), 颜色::从ARGB(bg));
        // 字模只从 fbcon 取【只读数据】，栅格化（写哪个缓冲、怎么裁剪）
        // 全部由 Rust 决定；fbcon 不再参与任何像素写入。
        let mut 彩宽 = 0i32;
        let mut 彩高 = 0i32;
        let 彩源 = unsafe { fbcon_color_lookup(cp, &mut 彩宽, &mut 彩高) };
        if !彩源.is_null() && 彩宽 > 0 && 彩高 > 0 {
            // 只有命中彩色字库才需要 4KB 本地缓冲（旧实现每个字都清零 4KB）。
            let n = (彩宽 as usize) * (彩高 as usize) * 4;
            if n <= 32 * 32 * 4 {
                let mut 彩 = [0u8; 32 * 32 * 4];
                unsafe { core::ptr::copy_nonoverlapping(彩源, 彩.as_mut_ptr(), n) };
                self.盒内位图(&彩[..n], 彩宽 as u32, 彩高 as u32, x, y, 宽 as u32, 16);
                return;
            }
        }
        let mut 列 = 1i32;
        let 模 = unsafe { fbcon_lookup_glyph(cp, &mut 列) };
        if 模.is_null() {
            return;
        }
        let mut 位图 = [0u8; 32];
        unsafe { core::ptr::copy_nonoverlapping(模, 位图.as_mut_ptr(), 32) };
        let 点宽 = if 列 == 2 { 16 } else { 8 };
        // 每行先裁剪一次，再把连续点亮的列按“段”直写（旧实现逐像素调用 盒内点）。
        let px0 = x.max(self.裁剪x0).max(0);
        let px1 = (x + 点宽).min(self.裁剪x1).min(self.宽 as i32);
        if px1 <= px0 {
            return;
        }
        let 基 = self.基址 as *mut u32;
        let 跨距 = self.跨距像素 as usize;
        let mut row = 0i32;
        while row < 16 {
            let py = y + row;
            if py >= self.裁剪y0 && py < self.裁剪y1 && py >= 0 && py < self.高 as i32 {
                let 行 = ((位图[row as usize * 2] as u16) << 8)
                    | 位图[row as usize * 2 + 1] as u16;
                let 目行 = unsafe { 基.add(py as usize * 跨距) };
                let mut col = px0 - x;
                let 末 = px1 - x;
                while col < 末 {
                    if (行 >> (15 - col)) & 1 != 0 {
                        let 起 = x + col;
                        while col < 末 && (行 >> (15 - col)) & 1 != 0 {
                            col += 1;
                        }
                        let mut px = 起;
                        while px < x + col {
                            unsafe { *目行.add(px as usize) = fg };
                            px += 1;
                        }
                    } else {
                        col += 1;
                    }
                }
            }
            row += 1;
        }
    }

    /// 盒子模式的彩色字形：字模拷进本地缓冲后等比居中贴入盒子。
    fn 盒内彩色字形(&mut self, 盒: 矩形, 码: u32, 底色: 颜色, 镜像: bool) {
        let mut 图 = [0u8; 32 * 32 * 4];
        let mut 源宽 = 0i32;
        let mut 源高 = 0i32;
        let 源 = unsafe { fbcon_color_lookup(码, &mut 源宽, &mut 源高) };
        if 源.is_null() || 源宽 <= 0 || 源高 <= 0 {
            return;
        }
        let n = (源宽 as usize) * (源高 as usize) * 4;
        if n > 图.len() {
            return;
        }
        unsafe { core::ptr::copy_nonoverlapping(源, 图.as_mut_ptr(), n) };
        // 不可在这里重置裁剪：绘制层可能正处于 damage clip 中。旧实现每次画
        // 开始按钮都设成全屏裁剪，导致后续图标/浮层整屏直绘并重复叠加半透明
        // 像素；右键菜单悬停时就会闪来闪去。裁剪由调用方统一恢复。
        self.填矩形(盒, 底色);
        let 盒宽 = 盒.宽 as i32;
        let 盒高 = 盒.高 as i32;
        let mut 宽 = 盒宽;
        let mut 高 = (源高 as i64 * 盒宽 as i64 / 源宽 as i64) as i32;
        if 高 > 盒高 {
            高 = 盒高;
            宽 = (源宽 as i64 * 盒高 as i64 / 源高 as i64) as i32;
        }
        if 宽 <= 0 || 高 <= 0 {
            return;
        }
        let px = 盒.x + (盒宽 - 宽) / 2;
        let py = 盒.y + (盒高 - 高) / 2;
        if 镜像 {
            let 行 = 源宽 as usize * 4;
            let mut 翻 = [0u8; 32 * 32 * 4];
            for y in 0..源高 as usize {
                for x in 0..源宽 as usize {
                    let a = y * 行 + x * 4;
                    let b = y * 行 + (源宽 as usize - 1 - x) * 4;
                    翻[b..b + 4].copy_from_slice(&图[a..a + 4]);
                }
            }
            self.盒内位图(&翻[..n], 源宽 as u32, 源高 as u32, px, py, 宽 as u32, 高 as u32);
        } else {
            self.盒内位图(&图[..n], 源宽 as u32, 源高 as u32, px, py, 宽 as u32, 高 as u32);
        }
    }

    /// 彩色字形贴图；`镜像` 为真时用户态左右翻转一份再贴，字库不动。
    /// 全屏与窗口统一走 Rust 盒内渲染（写 self.基址 + 逐像素裁剪）。
    fn 彩色字形绘制(&mut self, 盒: 矩形, 码: u32, 底色: 颜色, 镜像: bool) {
        if 盒.空() {
            return;
        }
        self.盒内彩色字形(盒, 码, 底色, 镜像);
    }
}

// ============================================================================
// 彩色字形圆盘（U+262F 的绘制层重建 + 旋转）
// ============================================================================

/// 源图尺寸上限：字库里 U+262F 是 32×32。
const 圆盘格: usize = 32;
const 圆盘字节: usize = 圆盘格 * 圆盘格 * 4;

/// 重建后的源图（B,G,R,A），只随 (码, 镜像) 变一次。
static mut 圆盘源: [u8; 圆盘字节] = [0; 圆盘字节];
/// 当前角度的旋转结果；`帧角度 = 0xFFFF` 表示未生成。
static mut 圆盘帧: [u8; 圆盘字节] = [0; 圆盘字节];
static mut 圆盘宽: u32 = 0;
static mut 圆盘高: u32 = 0;
static mut 圆盘码: u32 = 0;
static mut 圆盘镜像: bool = false;
static mut 帧角度: u16 = 0xFFFF;

/// 15° 一档的 (sin, cos)，定点 1<<16。
const 三角表: [(i32, i32); 24] = [
    (0, 65536),
    (16962, 63303),
    (32768, 56756),
    (46341, 46341),
    (56756, 32768),
    (63303, 16962),
    (65536, 0),
    (63303, -16962),
    (56756, -32768),
    (46341, -46341),
    (32768, -56756),
    (16962, -63303),
    (0, -65536),
    (-16962, -63303),
    (-32768, -56756),
    (-46341, -46341),
    (-56756, -32768),
    (-63303, -16962),
    (-65536, 0),
    (-63303, 16962),
    (-56756, 32768),
    (-46341, 46341),
    (-32768, 56756),
    (-16962, 63303),
];

/// 整数平方根（向下取整）：遮罩距离最多 32 像素，不值得为它链 libm。
fn 整数开方(v: u32) -> u32 {
    let mut 余 = v;
    let mut 根 = 0u32;
    let mut 位 = 1u32 << 30;
    while 位 > 余 {
        位 >>= 2;
    }
    while 位 != 0 {
        if 余 >= 根 + 位 {
            余 -= 根 + 位;
            根 = (根 >> 1) + 位;
        } else {
            根 >>= 1;
        }
        位 >>= 2;
    }
    根
}

/// 把字库位图重建成黑底白纹圆盘并缓存。
///
/// 字库里底色是紫(146,102,204)、纹样是白(255,255,255)，抗锯齿像素是两者的线性混合。
/// 逐像素投影到这条紫→白连线上取灰度：等价于"容差覆盖全段"，不会在容差外留下紫边。
/// 圆外 alpha 置 0，边沿按 1/4 像素距离淡出。返回 false = 位图缺失或超尺寸。
fn 重建圆盘(码: u32, 镜像: bool) -> bool {
    unsafe {
        if 圆盘宽 != 0 && 圆盘码 == 码 && 圆盘镜像 == 镜像 {
            return true;
        }
        let mut 宽 = 0i32;
        let mut 高 = 0i32;
        let 图 = fbcon_color_lookup(码, &mut 宽, &mut 高);
        if 图.is_null() || 宽 <= 0 || 高 <= 0 || 宽 as usize > 圆盘格 || 高 as usize > 圆盘格 {
            return false;
        }
        let (w, h) = (宽 as usize, 高 as usize);
        let 目 = core::ptr::addr_of_mut!(圆盘源[0]);
        let mut y = 0usize;
        while y < h {
            let mut x = 0usize;
            while x < w {
                let sx = if 镜像 { w - 1 - x } else { x };
                let o = (y * w + sx) * 4;
                let b = *图.add(o) as i64;
                let g = *图.add(o + 1) as i64;
                let r = *图.add(o + 2) as i64;
                let a = *图.add(o + 3) as i64;
                // 分母 3×109×153×51 = 2551581，白点正好落在 255。
                let 投 = (r - 146) * 7803 + (g - 102) * 5559 + (b - 204) * 16677;
                let 灰 = (投 * 255 / 2551581).clamp(0, 255) as u8;
                // 内切圆：半径 = 宽/2；按 1/4 像素单位算距离，边沿 5 档淡出。
                let qx = (4 * x + 2) as i32 - 2 * w as i32;
                let qy = (4 * y + 2) as i32 - 2 * h as i32;
                let 距 = 整数开方((qx * qx + qy * qy) as u32) as i32;
                let 覆 = (2 * w as i32 + 2 - 距).clamp(0, 4);
                let 新a = (a * 覆 as i64 / 4) as u8;
                let q = (y * 圆盘格 + x) * 4;
                *目.add(q) = 灰;
                *目.add(q + 1) = 灰;
                *目.add(q + 2) = 灰;
                *目.add(q + 3) = 新a;
                x += 1;
            }
            y += 1;
        }
        圆盘宽 = w as u32;
        圆盘高 = h as u32;
        圆盘码 = 码;
        圆盘镜像 = 镜像;
        帧角度 = 0xFFFF;
        true
    }
}

/// 按角度把源图双线性旋转进帧缓存（顺时针，`角度` 取 0..360）。
///
/// 采样用预乘 alpha 插值，透明边缘不会渗出黑边；圆盘内切于源图，旋转后不出界。
fn 旋转圆盘(角度: u16) {
    unsafe {
        if 帧角度 == 角度 {
            return;
        }
        let (sin, cos) = 三角表[(角度 / 15) as usize % 24];
        let w = 圆盘宽 as usize;
        let h = 圆盘高 as usize;
        let 源 = core::ptr::addr_of!(圆盘源[0]);
        let 帧 = core::ptr::addr_of_mut!(圆盘帧[0]);
        let mut y = 0usize;
        while y < h {
            let mut x = 0usize;
            while x < w {
                // 目的像素中心（半像素单位）反向旋转到源坐标。
                let dx = (2 * x + 1) as i64 - w as i64;
                let dy = (2 * y + 1) as i64 - h as i64;
                let sx = cos as i64 * dx + sin as i64 * dy;
                let sy = cos as i64 * dy - sin as i64 * dx;
                // 半像素坐标 -> 像素坐标（1/65536 精度），像素中心在 i+0.5。
                let u = ((sx + (w as i64 - 1) * 65536) / 2) as i32;
                let v = ((sy + (h as i64 - 1) * 65536) / 2) as i32;
                let (ux, vx) = (u >> 16, v >> 16);
                let fu = ((u >> 8) & 0xFF) as u64;
                let fv = ((v >> 8) & 0xFF) as u64;
                let 权 = [
                    (ux, vx, (256 - fu) * (256 - fv)),
                    (ux + 1, vx, fu * (256 - fv)),
                    (ux, vx + 1, (256 - fu) * fv),
                    (ux + 1, vx + 1, fu * fv),
                ];
                let (mut 累计a, mut 累计b, mut 累计g, mut 累计r) = (0u64, 0u64, 0u64, 0u64);
                let mut i = 0;
                while i < 4 {
                    let (ix, iy, wt) = 权[i];
                    if wt != 0 && ix >= 0 && iy >= 0 && (ix as usize) < w && (iy as usize) < h {
                        let p = (iy as usize * 圆盘格 + ix as usize) * 4;
                        let a = *源.add(p + 3) as u64;
                        累计a += a * wt;
                        累计b += *源.add(p) as u64 * a * wt;
                        累计g += *源.add(p + 1) as u64 * a * wt;
                        累计r += *源.add(p + 2) as u64 * a * wt;
                    }
                    i += 1;
                }
                let q = (y * 圆盘格 + x) * 4;
                if 累计a == 0 {
                    *帧.add(q) = 0;
                    *帧.add(q + 1) = 0;
                    *帧.add(q + 2) = 0;
                    *帧.add(q + 3) = 0;
                } else {
                    *帧.add(q) = (累计b / 累计a) as u8;
                    *帧.add(q + 1) = (累计g / 累计a) as u8;
                    *帧.add(q + 2) = (累计r / 累计a) as u8;
                    *帧.add(q + 3) = (累计a / 65536) as u8;
                }
                x += 1;
            }
            y += 1;
        }
        帧角度 = 角度;
    }
}

/// 把一个已解预乘的 BGRA 目标像素以 source-over 写回后备缓冲。
#[inline]
unsafe fn 写入混合像素(基: *mut u32, 偏移: usize, r: u32, g: u32, b: u32, a: u32) {
    let 目 = 基.add(偏移);
    if a >= 255 {
        *目 = 0xFF00_0000 | (r << 16) | (g << 8) | b;
    } else {
        let 旧 = *目;
        let ia = 255 - a;
        let nr = (r * a + ((旧 >> 16) & 0xFF) * ia) / 255;
        let ng = (g * a + ((旧 >> 8) & 0xFF) * ia) / 255;
        let nb = (b * a + (旧 & 0xFF) * ia) / 255;
        *目 = 0xFF00_0000 | (nr << 16) | (ng << 8) | nb;
    }
}

impl 画布 for 屏幕画布 {
    fn 宽(&self) -> u32 {
        self.宽
    }

    fn 高(&self) -> u32 {
        self.高
    }

    fn 填像素(&mut self, x: i32, y: i32, 色: 颜色) {
        if 色.a == 0 {
            return;                              // 透明不写屏：0x00000000 直写就是黑
        }
        // 裁剪已与屏幕求过交，这里只比 4 个 int。
        if x < self.裁剪x0 || y < self.裁剪y0 || x >= self.裁剪x1 || y >= self.裁剪y1 {
            return;
        }
        self.排空累计(1);
        self.标待呈(x, y, x + 1, y + 1);
        unsafe {
            *self
                .基址
                .add(y as usize * self.跨距像素 as usize + x as usize) = 色.到ARGB();
        }
    }

    /// 光标还原用：透明像素也照写，帧缓冲保留原来的 ARGB（硬件只看 RGB）。
    fn 填像素原样(&mut self, x: i32, y: i32, 色: 颜色) {
        if x < self.裁剪x0 || y < self.裁剪y0 || x >= self.裁剪x1 || y >= self.裁剪y1 {
            return;
        }
        self.标待呈(x, y, x + 1, y + 1);
        unsafe {
            *self
                .基址
                .add(y as usize * self.跨距像素 as usize + x as usize) = 色.到ARGB();
        }
    }

    /// 实色矩形按行直写，行内按 8 字节（2 像素）批量落。
    ///
    /// 背景铺底、任务栏、光栅器的"满覆盖段"全部走这里：默认实现是逐像素虚调用，
    /// 一帧 80 万次；按行写只剩 768 次循环，是整屏重绘最大的单点收益。
    fn 填矩形(&mut self, 盒: 矩形, 色: 颜色) {
        if 盒.空() || 色.a == 0 {
            return;
        }
        let x0 = 盒.x.max(self.裁剪x0);
        let y0 = 盒.y.max(self.裁剪y0);
        let x1 = 盒.右().min(self.裁剪x1 as i64) as i32;
        let y1 = 盒.下().min(self.裁剪y1 as i64) as i32;
        if x1 <= x0 || y1 <= y0 {
            return;
        }
        self.标待呈(x0, y0, x1, y1);
        // 光栅化（实色批写 / 半透明 source-over）由共享图形引擎服务完成。
        unsafe {
            aura_gfx_fill_rect(self.基址, self.宽, self.高, self.跨距像素,
                               x0, y0, (x1 - x0) as u32, (y1 - y0) as u32,
                               色.到ARGB());
        }
        // 一行最多屏宽像素，按行排空即可保证 8042 不丢包。
        let mut y = y0;
        while y < y1 {
            self.排空累计((x1 - x0) as u32);
            y += 1;
        }
    }

    fn 读像素(&self, x: i32, y: i32) -> Option<颜色> {
        Some(颜色::从ARGB(self.取像素(x, y)))
    }

    /// 整行回读：液态玻璃模糊与窗口动画快照都按行取像素，避免逐像素虚调用。
    fn 读行(&self, x: i32, y: i32, 出: &mut [u32]) -> bool {
        if y < 0
            || y >= self.高 as i32
            || x < 0
            || x as usize + 出.len() > self.跨距像素 as usize
        {
            return false;
        }
        let 源 = unsafe {
            core::slice::from_raw_parts(
                self.基址
                    .add(y as usize * self.跨距像素 as usize + x as usize),
                出.len(),
            )
        };
        出.copy_from_slice(源);
        true
    }

    /// 合成一行窗口动画像素，透明度 0..=256（窗口最小化/还原的淡入淡出）。
    fn 合成行(&mut self, x: i32, y: i32, 行: &[u32], 透明度: u32) {
        if y < self.裁剪y0 || y >= self.裁剪y1 || 透明度 == 0 || 行.is_empty() {
            return;
        }
        let l = x.max(self.裁剪x0);
        let r = (x + 行.len() as i32).min(self.裁剪x1);
        if r <= l {
            return;
        }
        self.标待呈(l, y, r, y + 1);
        let n = (r - l) as usize;
        let src = &行[(l - x) as usize..][..n];
        let dst = unsafe {
            core::slice::from_raw_parts_mut(
                self.基址
                    .add(y as usize * self.跨距像素 as usize + l as usize),
                n,
            )
        };
        if 透明度 >= 256 {
            dst.copy_from_slice(src);
        } else {
            let a = 透明度;
            let b = 256 - a;
            for (d, &s) in dst.iter_mut().zip(src.iter()) {
                let rb = ((s & 0xff00ff) * a + (*d & 0xff00ff) * b) >> 8;
                let g = ((s & 0xff00) * a + (*d & 0xff00) * b) >> 8;
                *d = 0xff000000 | (rb & 0xff00ff) | (g & 0xff00);
            }
        }
        self.排空累计(n as u32);
    }

    fn 拷贝(&mut self, 目标: 矩形, 源: &[u32], 源跨距: u32) {
        if 目标.空() || 源跨距 == 0 {
            return;
        }
        let mut 行 = 0u32;
        while 行 < 目标.高 {
            let 目y = 目标.y + 行 as i32;
            if 目y < self.裁剪y0 || 目y >= self.裁剪y1 {
                行 += 1;
                continue;
            }
            // 每行先算出屏内 ∩ 裁剪 的列区间，循环里不再逐像素判裁剪。
            let x0 = 目标.x.max(self.裁剪x0) - 目标.x;
            let x1 = (目标.右().min(self.裁剪x1 as i64) - 目标.x as i64).max(0) as i32;
            if x1 <= x0 {
                行 += 1;
                continue;
            }
            self.标待呈(目标.x + x0, 目y, 目标.x + x1, 目y + 1);
            let 列 = x0 as usize;
            let 长 = (x1 - x0) as usize;
            let 源i = (行 as usize) * (源跨距 as usize) + 列;
            let 目i = 目y as usize * self.跨距像素 as usize + (目标.x + 列 as i32) as usize;
            if 长 > 0 && 源i.saturating_add(长) <= 源.len() {
                unsafe {
                    // 整行像素顺序不变，批量拷贝替代逐像素 get/写指针。
                    core::ptr::copy(源.as_ptr().add(源i), self.基址.add(目i), 长);
                }
            }
            self.排空累计(长 as u32);
            行 += 1;
        }
    }

    fn 文本(&mut self, 位置: 点, 内容: &str, 色: 颜色, _字号: u16) {
        let fg = 色.到ARGB();
        let mut x = 位置.x;
        for ch in 内容.chars() {
            let cp = ch as u32;
            // 变体选择符零宽：不推进 x，也不交给字库（否则会画成缺字方框）。
            if 变体选择符(ch) {
                continue;
            }
            let 列 = 字形列宽(cp);
            if 列 <= 0 {
                x += 8;
                continue;
            }
            let 宽 = 列 * 8;
            if 位置.y + 16 <= self.裁剪y0 || 位置.y >= self.裁剪y1
                || x >= self.裁剪x1 || x + 宽 <= self.裁剪x0
            {
                x += 宽;
                continue;
            }
            let bg = self.取像素(x, 位置.y);
            // 全屏与窗口统一走 Rust 栅格化：写 self.基址（LFB 或窗口缓冲），
            // 逐像素裁剪。fbcon 只提供字模数据，不再画任何像素。
            self.盒内字形(cp, x, 位置.y, 宽, fg, bg);
            // 单色/彩色字形逐像素写，每个字格后检查一次 PS/2；阈值内会立即返回。
            self.排空累计((宽 as u32).saturating_mul(16));
            x += 宽;
        }
    }

    /// 彩色字形按 `盒` 等比缩放居中：字库里 32×32 的位图塞进 16px 字格会糊，
    /// 这里跳过字格直接贴原图（同尺寸时逐像素原样，无重采样）。
    fn 彩色字形(&mut self, 盒: 矩形, 码: u32, 底色: 颜色) {
        self.彩色字形绘制(盒, 码, 底色, false);
    }

    /// 同 `彩色字形`，但贴图前左右翻转（绘制层镜像，不改字库）。
    fn 彩色字形镜像(&mut self, 盒: 矩形, 码: u32, 底色: 颜色) {
        self.彩色字形绘制(盒, 码, 底色, true);
    }

    /// 应用自带图标：位图由调用方硬编码（B,G,R,A），内核负责缩放 + alpha 混合。
    /// 内核接口直写帧缓冲、不认裁剪，因此只要求盒子不出屏。
    fn 图标(&mut self, 盒: 矩形, 源: &[u8], 宽: u32, 高: u32) {
        if 盒.空() || 宽 == 0 || 高 == 0 || self.基址.is_null() {
            return;
        }
        if 源.len() < (宽 as usize) * (高 as usize) * 4 {
            return;
        }
        self.盒内位图(源, 宽, 高, 盒.x, 盒.y, 盒.宽, 盒.高);
        self.排空累计(盒.宽 * 盒.高);
    }

    /// 彩色字形圆盘：底色重建为黑、裁内切圆，再按顺时针 `角度`（度）贴放。
    /// 源图与旋转结果各缓存一份，静止角度每帧只做一次贴图。
    fn 彩色字形圆盘(&mut self, 盒: 矩形, 码: u32, 底色: 颜色, 角度: u16, 镜像: bool) {
        if 盒.空() {
            return;
        }
        if !self.容器
            && (盒.x < 0 || 盒.y < 0 || 盒.右() > self.宽 as i64 || 盒.下() > self.高 as i64)
        {
            return;
        }
        if !重建圆盘(码, 镜像) {
            // 位图缺失或超尺寸：退回原图，至少不会画出空白块。
            self.彩色字形绘制(盒, 码, 底色, 镜像);
            return;
        }
        旋转圆盘(角度 % 360);
        let 源宽 = unsafe { 圆盘宽 } as i32;
        let 源高 = unsafe { 圆盘高 } as i32;
        self.填矩形(盒, 底色);
        let 盒宽 = 盒.宽 as i32;
        let 盒高 = 盒.高 as i32;
        let mut 宽 = 盒宽;
        let mut 高 = (源高 as i64 * 盒宽 as i64 / 源宽 as i64) as i32;
        if 高 > 盒高 {
            高 = 盒高;
            宽 = (源宽 as i64 * 盒高 as i64 / 源高 as i64) as i32;
        }
        if 宽 <= 0 || 高 <= 0 {
            return;
        }
        let 位置x = 盒.x + (盒宽 - 宽) / 2;
        let 位置y = 盒.y + (盒高 - 高) / 2;
        let n = (源宽 as usize) * (源高 as usize) * 4;
        let 源 = unsafe {
            core::slice::from_raw_parts(core::ptr::addr_of!(圆盘帧[0]), n)
        };
        self.盒内位图(
            源,
            源宽 as u32,
            源高 as u32,
            位置x,
            位置y,
            宽 as u32,
            高 as u32,
        );
        self.排空累计((宽 * 高) as u32);
    }

    /// 字库真实列宽：ASCII 1 列 8px、CJK 2 列 16px；未知字符退回字号一半。
    fn 字符宽(&self, ch: char, 字号: u16) -> u32 {
        if 变体选择符(ch) {
            return 0;
        }
        let 列 = 字形列宽(ch as u32);
        if 列 > 0 {
            (列 as u32) * 8
        } else {
            字号 as u32 / 2
        }
    }

    fn 文本度量(&self, 内容: &str, 字号: u16) -> u32 {
        let mut 宽 = 0u32;
        for ch in 内容.chars() {
            宽 += self.字符宽(ch, 字号);
        }
        宽
    }

    fn 设裁剪(&mut self, 盒: 矩形) {
        let 交 = 盒
            .相交(&矩形::新(0, 0, self.宽, self.高))
            .unwrap_or(矩形::零());
        self.裁剪x0 = 交.x;
        self.裁剪y0 = 交.y;
        self.裁剪x1 = 交.右() as i32;
        self.裁剪y1 = 交.下() as i32;
    }

    /// 毛玻璃：盒内做 3×3 盒式模糊（按半径 1~3 遍），再以 `色调` 做 source-over 混合。
    /// 直接读写显存，不做额外缓冲；只用于面板这类小面积。
    fn 毛玻璃(&mut self, 盒: 矩形, 圆角: u16, 半径: u8, 色调: 颜色) {
        if 盒.空() || 色调.a == 0 || self.基址.is_null() {
            return;
        }
        let x0 = 盒.x.max(self.裁剪x0).max(0);
        let y0 = 盒.y.max(self.裁剪y0).max(0);
        let x1 = 盒.右()
            .min(self.裁剪x1 as i64)
            .min(self.宽 as i64) as i32;
        let y1 = 盒.下()
            .min(self.裁剪y1 as i64)
            .min(self.高 as i64) as i32;
        if x1 <= x0 || y1 <= y0 {
            return;
        }
        self.标待呈(x0, y0, x1, y1);
        let 跨距 = self.跨距像素 as usize;
        let 屏宽 = self.宽 as i32;
        let 屏高 = self.高 as i32;
        let 基址 = self.基址;
        let 圆 = 圆角 as i32;
        // 3×3 迭代近似高斯：遍数越多越"液态"，面板面积上限约 5 遍。
        let 遍数 = if 半径 >= 16 {
            5
        } else if 半径 >= 12 {
            4
        } else if 半径 >= 8 {
            3
        } else if 半径 >= 4 {
            2
        } else {
            1
        };
        let mut 遍 = 0;
        while 遍 < 遍数 {
            let mut y = y0;
            while y < y1 {
                let 上 = (y - 1).clamp(0, 屏高 - 1) as usize * 跨距;
                let 中 = y as usize * 跨距;
                let 下 = (y + 1).clamp(0, 屏高 - 1) as usize * 跨距;
                let mut x = x0;
                while x < x1 {
                    if 圆 > 0 && !圆角内(x, y, 盒, 圆) {
                        x += 1;
                        continue;
                    }
                    let 左 = (x - 1).clamp(0, 屏宽 - 1) as usize;
                    let 自 = x as usize;
                    let 右 = (x + 1).clamp(0, 屏宽 - 1) as usize;
                    unsafe {
                        let a = *基址.add(上 + 左);
                        let b = *基址.add(上 + 自);
                        let c = *基址.add(上 + 右);
                        let d = *基址.add(中 + 左);
                        let e = *基址.add(中 + 自);
                        let f = *基址.add(中 + 右);
                        let g = *基址.add(下 + 左);
                        let h = *基址.add(下 + 自);
                        let i = *基址.add(下 + 右);
                        let r = (((a >> 16) & 0xFF)
                            + ((b >> 16) & 0xFF)
                            + ((c >> 16) & 0xFF)
                            + ((d >> 16) & 0xFF)
                            + ((e >> 16) & 0xFF)
                            + ((f >> 16) & 0xFF)
                            + ((g >> 16) & 0xFF)
                            + ((h >> 16) & 0xFF)
                            + ((i >> 16) & 0xFF))
                            / 9;
                        let gg = (((a >> 8) & 0xFF)
                            + ((b >> 8) & 0xFF)
                            + ((c >> 8) & 0xFF)
                            + ((d >> 8) & 0xFF)
                            + ((e >> 8) & 0xFF)
                            + ((f >> 8) & 0xFF)
                            + ((g >> 8) & 0xFF)
                            + ((h >> 8) & 0xFF)
                            + ((i >> 8) & 0xFF))
                            / 9;
                        let bb = ((a & 0xFF)
                            + (b & 0xFF)
                            + (c & 0xFF)
                            + (d & 0xFF)
                            + (e & 0xFF)
                            + (f & 0xFF)
                            + (g & 0xFF)
                            + (h & 0xFF)
                            + (i & 0xFF))
                            / 9;
                        let 底 = 颜色::rgb(r as u8, gg as u8, bb as u8);
                        *基址.add(中 + 自) = 色调.混合(底).到ARGB();
                    }
                    x += 1;
                }
                // 毛玻璃是 9 邻域 × 4 遍的像素重活，必须逐行排空输入。
                self.排空累计((x1 - x0) as u32);
                y += 1;
            }
            遍 += 1;
        }
    }

    /// 公共液态玻璃材质：Dock、开始菜单、控制中心、日历与搜索面板共用。
    fn 液态玻璃(&mut self, 盒: 矩形, 圆角: u16, 深色: bool) {
        // 液态玻璃材质由共享图形引擎服务原地绘制，两套桌面不再各自携带实现。
        if self.裁剪x1 <= self.裁剪x0 || self.裁剪y1 <= self.裁剪y0 {
            return;
        }
        /* 共享服务直接写帧缓冲，裁剪矩形必须一起传进去；否则局部重绘会
           越过 clip 把别的玻璃面板整块覆盖（旧底图叠新玻璃 → 嵌套模糊）。 */
        unsafe {
            aura_gfx_liquid_glass(self.基址, self.宽, self.高, self.跨距像素,
                                  盒.x, 盒.y, 盒.宽, 盒.高,
                                  圆角 as u32, 深色 as u32,
                                  self.裁剪x0, self.裁剪y0, self.裁剪x1, self.裁剪y1);
        }
        let x0 = (盒.x - 液态玻璃外扩).max(self.裁剪x0);
        let y0 = (盒.y - 液态玻璃外扩).max(self.裁剪y0);
        let x1 = (盒.右() + 液态玻璃外扩 as i64).min(self.裁剪x1 as i64) as i32;
        let y1 = (盒.下() + 液态玻璃外扩 as i64).min(self.裁剪y1 as i64) as i32;
        if x1 <= x0 || y1 <= y0 {
            return;
        }
        /* 玻璃是绕过画布 API 直接写后备缓冲的（C ABI 裸指针），必须自己登记
           待呈瓦片：其他绘制都在写完后调 `标待呈`，呈现阶段只复制登记过的
           瓦片。不登记的话这块像素永远不提交到屏幕，面板保持上一帧内容
           （表现为"掉玻璃"，且新旧瓦片交错成 32px 宽的横向色带）。 */
        self.标待呈(x0, y0, x1, y1);
        self.排空累计(((x1 - x0).max(0) * (y1 - y0).max(0)) as u32);
    }

    /// 引擎完成一块光栅化时的提交点。屏幕双缓冲不在这里翻页：
    /// `引擎.绘制` 结束时还没画即时层/窗口/光标，提前呈现会重新暴露半成品。
    /// 完全部层后由桌面主循环调用 `屏幕画布::呈现()`；窗口画布仍直接共享像素。
    fn 提交(&mut self) {}
}

// ============================================================================
// 输入
// ============================================================================

/// 一次轮询的结果。
pub struct 输入结果 {
    pub 位置: 点,
    pub 移动: bool,
    /// 本帧新按下的键位（bit0 左 / bit1 右 / bit2 中）。
    pub 按下位: u8,
    /// 本帧松开的键位。
    pub 抬起位: u8,
    /// 本圈取到的一个键盘字符（没有则 `None`）。
    pub 字符: Option<u8>,
    /// 本圈累计的滚轮档数（正=向下；0 = 没滚）。
    pub 滚轮: i16,
}

/// 输入状态机：8042 排空 + 指针位置（内核绝对值）+ 按键去抖 + 键盘。
pub struct 输入 {
    /// 上一圈内核报的绝对坐标，只用来判断这一圈有没有位移。
    上次报x: i16,
    上次报y: i16,
    当前键: u8,
    候选键: u8,
    候选帧: u32,
}

impl 输入 {
    pub const fn 新建() -> Self {
        Self {
            上次报x: 0,
            上次报y: 0,
            当前键: 0,
            候选键: 0,
            候选帧: 0,
        }
    }

    /// 每圈调用：排空 8042、取绝对位置、取一个键盘字符。
    ///
    /// `按键` 参数 = 是否到了帧边界（按键去抖按帧计数）。
    pub fn 每圈(&mut self, 按键: bool) -> 输入结果 {
        // 8042 一次取空（上限 128）：留着 = 丢字节 = 3 字节包错位。
        for _ in 0..128 {
            if unsafe { ps2_input_poll_ex() } == 0 {
                break;
            }
        }
        unsafe { usb_xhci_poll() };

        let mut 报x = 0i16;
        let mut 报y = 0i16;
        unsafe { mouse_get_position(&mut 报x, &mut 报y) };
        // 首圈不特殊处理：内核坐标与初值不同就算位移，光标直接落在真实位置。
        let 移动 = 报x != self.上次报x || 报y != self.上次报y;
        self.上次报x = 报x;
        self.上次报y = 报y;

        let mut 按下位 = 0;
        let mut 抬起位 = 0;
        if 按键 {
            let (下, 起) = self.采样按键();
            按下位 = 下;
            抬起位 = 起;
        }

        // 键盘：每圈最多 8 个字符。
        let mut 字符 = None;
        for _ in 0..8 {
            let c = unsafe { kbd_read_char() };
            if c < 0 {
                break;
            }
            if 字符.is_none() {
                字符 = Some(c as u8);
            }
        }

        // 滚轮累计值取一次清零：桌面的窗口层按命中窗口投递，应用从窗口队列取。
        let 轮 = 取滚轮().clamp(i16::MIN as i32, i16::MAX as i32) as i16;

        输入结果 {
            位置: 点::新(报x as i32, 报y as i32),
            移动,
            按下位,
            抬起位,
            字符,
            滚轮: 轮,
        }
    }

    /// 帧边界采一次按键，返回 (新按下位, 新松开的位)。
    fn 采样按键(&mut self) -> (u8, u8) {
        let 原始 = unsafe { mouse_get_buttons() };
        if 原始 == self.候选键 {
            self.候选帧 += 1;
        } else {
            self.候选键 = 原始;
            self.候选帧 = 1;
        }
        // 真点击持续 ≥100ms(≈6 帧)；错位包解出的假按键只活一个包(≈1 帧)。
        let 键 = if 原始 == self.当前键 {
            self.当前键
        } else if (原始 & !self.当前键) == 0 {
            原始 // 只松开了某键：立即生效
        } else if self.候选帧 >= 3 {
            原始
        } else {
            self.当前键
        };
        let 下 = 键 & !self.当前键;
        let 起 = self.当前键 & !键;
        self.当前键 = 键;
        (下, 起)
    }
}

// ============================================================================
// 帧钟
// ============================================================================

/// 固定帧率节拍器：没到点就自旋等待（不 sleep、不让出）。
///
/// 桌面上让出 CPU 在单核虚拟机里可能再也调度不回来（实测首帧后整体冻结），
/// 故与第 1 代一致：常驻任务用短自旋维持节奏，抢占交给内核时间片。
pub struct 帧钟 {
    上次: u64,
    间隔: u64,
}

impl 帧钟 {
    pub fn 新建(间隔毫秒: u32) -> Self {
        Self {
            上次: unsafe { platform_get_time_us() },
            间隔: 间隔毫秒 as u64 * 1000,
        }
    }

    /// 到点返回 `true`；没到点则自旋 1ms 后返回 `false`。
    pub fn 到点(&mut self) -> bool {
        let 现在 = unsafe { platform_get_time_us() };
        if 现在.wrapping_sub(self.上次) < self.间隔 {
            unsafe { platform_spin_wait(1000) };
            return false;
        }
        self.上次 = 现在;
        true
    }
}

// ============================================================================
// 应用主循环（桌面以外的 Aura 2.0 应用共用）
// ============================================================================

use aura_graphics_engine_2::图形行为::{按键, 事件, 修饰键};

/// 一个 Aura 2.0 应用需要实现的最小接口。
///
/// 桌面不走这条（它有自己的光标增量与诊断），其余应用只要实现这 5 个方法，
/// 由 [`跑应用`] 统一驱动输入、帧节奏与绘制。
pub trait 应用 {
    /// 客户区尺寸变化。
    fn 调整(&mut self, 宽: u32, 高: u32);
    fn 事件(&mut self, 输入: &事件);
    fn 更新(&mut self);
    fn 需要重绘(&self) -> bool;
    fn 绘制(&mut self, 画布: &mut dyn 画布);
    fn 光标增量(&mut self, _画布: &mut dyn 画布) -> bool {
        false
    }
}

/// 运行一个应用，直到退出（正常不返回）。
///
/// 桌面为它建了窗口槽时走**窗口模式**：内容画到共享离屏缓冲，事件从窗口队列取，
/// 8042 输入完全由桌面独占。没有窗口（例如终端里直接跑）时回退到整屏模式。
pub fn 跑应用<A: 应用>(应: &mut A) -> i32 {
    if let Some((号, 画布)) = 打开窗口画布() {
        return 跑应用窗口(应, 号, 画布);
    }
    /* 【盒子约束】绝不回退整屏。整屏画布的基址是 LFB，应用按自己的布局
       画出来的文字/图标会按 (0,0) 直接落到屏幕左上角、污染桌面，还会越界
       触发 #PF（实测：设置界面导航文字全跑到窗口外）。没有窗口就宁可不画。
       先重试认领，处理"应用任务比桌面建槽早被调度"的时序差。 */
    for _ in 0..64 {
        泵调度(1);
        if let Some((号, 画布)) = 打开窗口画布() {
            return 跑应用窗口(应, 号, 画布);
        }
    }
    // 仍无窗口：安静退出，桌面会在窗口里画"应用未启动"提示。
    -3
}

/// 窗口模式主循环：桌面负责合成/输入/几何，应用只负责内容与自己的事件。
fn 跑应用窗口<A: 应用>(应: &mut A, 号: u32, 初画布: 屏幕画布) -> i32 {
    let mut 画布 = 初画布;
    应.调整(画布.宽(), 画布.高());
    let mut 帧钟 = 帧钟::新建(16);
    let mut 上次宽 = 画布.宽();
    let mut 上次高 = 画布.高();

    loop {
        let 状态 = 窗口状态(号);
        if 状态 == 窗口请求关闭 {
            共享窗口::设状态(号, 窗口请求关闭);
            退出(0);
        }

        // 拖动/缩放/最大化：几何变了就换一块新缓冲并通知应用重排。
        let (_, _, w, h) = 窗口几何(号);
        if w != 上次宽 || h != 上次高 {
            if let Some(c) = 窗口画布(号) {
                画布 = c;
                上次宽 = 画布.宽();
                上次高 = 画布.高();
                应.调整(上次宽, 上次高);
            }
        }

        // 事件由桌面投递，坐标已是客户区相对坐标。
        while let Some(e) = 窗口取事件(号) {
            应.事件(&e);
        }

        let 帧 = 帧钟.到点();
        // 窗口模式是多任务：桌面要排空输入/合成，应用必须主动让出 CPU。
        // 帧钟是自旋等待，不 yield 的话单核上桌面任务会饿死。
        unsafe { sched_yield() };
        if !帧 || 状态 == 窗口最小化 {
            continue;
        }

        应.更新();
        let 需要 = 应.需要重绘();
        if 需要 || !应.光标增量(&mut 画布) {
            应.绘制(&mut 画布);
            // 把本画布实际尺寸作为"已完整绘制布局"提交，桌面据此 1:1 合成。
            窗口标脏布局(号, 画布.宽(), 画布.高());
        }
    }
}

/// 按窗口号重建离屏画布（尺寸变化后）。
fn 窗口画布(号: u32) -> Option<屏幕画布> {
    let (_, _, w, h) = 窗口几何(号);
    let p = 共享窗口::像素(号);
    if p.is_null() || w == 0 || h == 0 {
        return None;
    }
    unsafe {
        FB宽 = w;
        FB高 = h;
        FB跨距 = w * 4;
        FB基址 = p;
    }
    Some(屏幕画布 {
        宽: w,
        高: h,
        跨距像素: w,
        基址: p,
        输出基址: p,
        输出跨距像素: w,
        后备缓冲: core::ptr::null_mut(),
        双缓冲: false,
        待呈位图: [0u64; 待呈字数],
        待呈全: false,
        待呈有: false,
        裁剪x0: 0,
        裁剪y0: 0,
        裁剪x1: w as i32,
        裁剪y1: h as i32,
        绘制计数: 0,
        不排空: true,
        容器: true,
    })
}

/// 整屏兼容模式（保留给显式的整屏程序；常规应用不再自动回退到这里）。
#[allow(dead_code)]
fn 跑应用全屏<A: 应用>(应: &mut A) -> i32 {
    let mut 画布 = match 打开屏幕() {
        Some(c) => c,
        None => return 1,
    };
    应.调整(画布.宽(), 画布.高());

    let mut 输入 = 输入::新建();
    let mut 帧钟 = 帧钟::新建(16);

    loop {
        let 帧 = 帧钟.到点();
        let 结果 = 输入.每圈(帧);

        if 结果.移动 {
            应.事件(&事件::移动(结果.位置));
        }
        if let Some(c) = 结果.字符 {
            应.事件(&事件::键盘 {
                码: c as u32,
                按下: true,
                修饰: 修饰键::无,
                重复: false,
            });
        }
        if 结果.滚轮 != 0 {
            应.事件(&事件::滚轮 {
                位置: 结果.位置,
                增量: 结果.滚轮,
                修饰: 修饰键::无,
            });
        }
        if !帧 {
            continue;
        }
        for (位, 语义) in [(1u8, 按键::左), (2, 按键::右), (4, 按键::中)] {
            if 结果.按下位 & 位 != 0 {
                应.事件(&事件::按下 {
                    位置: 结果.位置,
                    键: 语义,
                    双击: false,
                    修饰: 修饰键::无,
                });
            }
            if 结果.抬起位 & 位 != 0 {
                应.事件(&事件::抬起 {
                    位置: 结果.位置,
                    键: 语义,
                    修饰: 修饰键::无,
                });
            }
        }

        应.更新();
        if 应.需要重绘() {
            应.绘制(&mut 画布);
            画布.呈现();
        } else if !应.光标增量(&mut 画布) {
            应.绘制(&mut 画布);
            画布.呈现();
        } else {
            画布.呈现();
        }
    }
}

// ============================================================================
// 内核文件/时钟薄封装
// ============================================================================

pub struct 时钟 {
    pub 年: u16,
    pub 月: u8,
    pub 日: u8,
    pub 时: u8,
    pub 分: u8,
    pub 秒: u8,
}

pub fn 现在时刻() -> 时钟 {
    let mut 时 = 0i32;
    let mut 分 = 0i32;
    let mut 秒 = 0i32;
    let mut 年 = 0i32;
    let mut 月 = 0i32;
    let mut 日 = 0i32;
    unsafe {
        time_get_now(&mut 时, &mut 分, &mut 秒);
        time_get_date(&mut 年, &mut 月, &mut 日);
    }
    时钟 {
        年: 年 as u16,
        月: 月 as u8,
        日: 日 as u8,
        时: 时 as u8,
        分: 分 as u8,
        秒: 秒 as u8,
    }
}

pub fn 家目录() -> *const u8 {
    unsafe { sys_get_home_dir() }
}

pub fn 列目录(路径: &[u8], 回调: &mut dyn FnMut(&str, bool)) {
    struct 上下文<'a> {
        回调: &'a mut dyn FnMut(&str, bool),
    }
    extern "C" fn 桥(name: *const u8, is_dir: bool, arg: *mut c_void) {
        if name.is_null() || arg.is_null() {
            return;
        }
        let 上 = unsafe { &mut *(arg as *mut 上下文) };
        let mut 长 = 0usize;
        unsafe {
            while 长 < 255 && *name.add(长) != 0 {
                长 += 1;
            }
            let 字节 = core::slice::from_raw_parts(name, 长);
            if let Ok(s) = core::str::from_utf8(字节) {
                (上.回调)(s, is_dir);
            }
        }
    }
    let mut 上 = 上下文 { 回调 };
    unsafe {
        sys_listdir(路径.as_ptr(), 桥, &mut 上 as *mut 上下文 as *mut c_void);
    }
}

pub fn 读文件(路径: &[u8], 缓冲: &mut [u8]) -> usize {
    unsafe {
        let fd = sys_open(路径.as_ptr(), 0, 0);
        if fd < 0 {
            return 0;
        }
        let n = sys_read(fd, 缓冲.as_mut_ptr(), 缓冲.len());
        sys_close(fd);
        if n <= 0 {
            0
        } else {
            n as usize
        }
    }
}

/// 文件长度（字节）；打不开/空文件返回 0。
pub fn 文件长度(路径: &[u8]) -> u32 {
    const SEEK_END: i32 = 2;
    unsafe {
        let fd = sys_open(路径.as_ptr(), 0, 0);
        if fd < 0 {
            return 0;
        }
        let n = sys_lseek(fd, 0, SEEK_END);
        sys_close(fd);
        if n <= 0 {
            0
        } else {
            n as u32
        }
    }
}

/// 只读文件的一段，不整包读入（应用图标只取包尾几十 KB）。
/// 返回实际读到的字节数（0 = 打不开/偏移越界）。
pub fn 读文件范围(路径: &[u8], 偏移: u32, 缓冲: &mut [u8]) -> usize {
    const SEEK_SET: i32 = 0;
    unsafe {
        let fd = sys_open(路径.as_ptr(), 0, 0);
        if fd < 0 {
            return 0;
        }
        if sys_lseek(fd, 偏移 as i64, SEEK_SET) < 0 {
            sys_close(fd);
            return 0;
        }
        let n = sys_read(fd, 缓冲.as_mut_ptr(), 缓冲.len());
        sys_close(fd);
        if n <= 0 {
            0
        } else {
            n as usize
        }
    }
}

pub fn 删文件(路径: &[u8]) -> bool {
    unsafe { sys_unlink(路径.as_ptr()) == 0 }
}

// ---------------------------------------------------------------------------
// [用户态直调服务] PNG/BMP 解码由 /run/aura系统服务/媒体解码服务/图像解码服务.aua 提供：
// 内核引导期把该服务作为“共享用户态库”映射进每个应用私有页表，应用加载期把
// 未定义符号 aura_img_decode 直接绑定到服务函数地址 —— 这里就是普通 C 函数调用
// （同一 CPL3、同一 CR3），不经过内核 syscall / 中转拷贝。
// 这里保留 40MB 可复用媒体 arena 作为输入/输出缓冲（每次解码重置），
// 解码结果生命周期不变：仅到下次调用/重置；壁纸/图标复制后保存。
// 40MB 而非 44MB：壁纸包内单张 PNG 最大约 4.3MB，加 3840×2160 解码输出 33MB
// 共约 37.4MB；省出的 4MB 留给 64MB 桌面包的窗口离屏缓冲/逻辑画布。
// ---------------------------------------------------------------------------
const 媒体缓冲上限: usize = 40 * 1024 * 1024;
const 图像输出上限: usize = 3840 * 2160 * 4;
/// 媒体 arena 起步容量与上限：按需扩容，不再固定吃 40MB。
const 媒体最大容量: usize = 96 * 1024 * 1024;
static mut 媒体基址: *mut u8 = core::ptr::null_mut();
static mut 媒体已用: usize = 0;
static mut 媒体容量: usize = 0;

/* 共享服务库导出函数（见 Aura服务.h）；由内核装载器把符号绑到共享窗内的服务代码。 */
extern "C" {
    fn aura_img_decode(
        输入: *const u8,
        输入长度: u32,
        输出: *mut u8,
        输出容量: u32,
        宽: *mut u32,
        高: *mut u32,
        所需: *mut u32,
    ) -> i64;
}

#[no_mangle]
pub unsafe extern "C" fn aura_media_alloc(大小: usize, _标志: u32) -> *mut u8 {
    let 起 = (媒体已用 + 15) & !15usize;
    let Some(尾) = 起.checked_add(大小) else {
        return core::ptr::null_mut();
    };
    if !媒体确保(尾) {
        return core::ptr::null_mut();
    }
    媒体已用 = 尾;
    媒体基址.add(起)
}

/// 按需扩容媒体 arena：起步 8MB，按实际请求涨到够用（4K 壁纸约 40MB）。
/// 不再一次性预留 40MB —— 多个进程各占 40MB 会把内核堆吃光，
/// 之后部分解码随机失败（图标/壁纸“有的能解、有的解不出”）。
unsafe fn 媒体确保(需求: usize) -> bool {
    if 需求 <= 媒体容量 {
        return true;
    }
    if 需求 > 媒体最大容量 {
        return false;
    }
    // 以 1MB 为单位上取整，避免翻倍扩容一次性多占一大截。
    let 新 = (需求 + 0xFFFFF) & !0xFFFFFusize;
    let p = kmalloc(新, 1);
    if p.is_null() {
        return false;
    }
    // 用户态没有 kfree：旧块只会在扩容时被丢弃（整机生命周期最多一两次）。
    媒体基址 = p;
    媒体容量 = 新;
    媒体已用 = 0;
    true
}

#[no_mangle]
pub unsafe extern "C" fn aura_media_free(_指针: *mut u8) {}

/// 重新使用整块媒体 arena（调用方须已把上次解码结果复制到持久缓冲）。
pub fn 媒体内存重置() {
    unsafe {
        媒体已用 = 0;
    }
}

/// 解码 PNG/BMP（直接调用 /run/aura系统服务/媒体解码服务/图像解码服务.aua 的 aura_img_decode 函数）。
/// 返回 ARGB 像素切片的生命周期仅到下次调用/重置；壁纸/图标应复制后保存。
pub fn 解码PNG(路径: &[u8]) -> Option<(&'static [u32], u32, u32)> {
    let 长 = 文件长度(路径) as usize;
    解码PNG范围(路径, 0, 长)
}

/// 从文件头 64 字节直接读 PNG/BMP 宽高（不依赖完整图像，避免先按小容量试解）。
fn 图像头尺寸(头: &[u8]) -> Option<(u32, u32)> {
    if 头.len() >= 24 && 头[0] == 0x89 && 头[1] == b'P' && 头[2] == b'N' && 头[3] == b'G' {
        if &头[12..16] == b"IHDR" {
            let w = u32::from_be_bytes([头[16], 头[17], 头[18], 头[19]]);
            let h = u32::from_be_bytes([头[20], 头[21], 头[22], 头[23]]);
            if w > 0 && h > 0 && w <= 8192 && h <= 8192 {
                return Some((w, h));
            }
        }
        return None;
    }
    if 头.len() >= 26 && 头[0] == b'B' && 头[1] == b'M' {
        let w = i32::from_le_bytes([头[18], 头[19], 头[20], 头[21]]);
        let h = i32::from_le_bytes([头[22], 头[23], 头[24], 头[25]]);
        if w > 0 && h != 0 && h != i32::MIN {
            let hh = if h < 0 { (-(h as i64)) as u32 } else { h as u32 };
            if w <= 8192 && hh > 0 && hh <= 8192 {
                return Some((w as u32, hh));
            }
        }
    }
    None
}

/// 解码 PNG 所在的文件区间（壁纸归档中的原始 PNG 字节直接交给解码服务）。
pub fn 解码PNG范围(路径: &[u8], 偏移: u32, 长: usize) -> Option<(&'static [u32], u32, u32)> {
    if 长 < 33 || 长 > 8 * 1024 * 1024 {
        return None;
    }
    /* 先只读文件头读出宽高，算出精确输出大小再一次性申请 arena。
       原实现先按 8MB 试解、不够再扩到 33MB；ring3 的 kfree 是空实现，
       每次扩容都把旧块永久留在本进程 64MB 堆窗里（9MB + 13MB + 38MB ≈ 60MB），
       再叠上屏幕后备缓冲后 38MB 申请直接失败 —— 壁纸从此永远“解码中…”。 */
    let mut 头 = [0u8; 64];
    let 头长 = 长.min(头.len());
    if 读文件范围(路径, 偏移, &mut 头[..头长]) < 8 {
        return None;
    }
    let 期望输出 = match 图像头尺寸(&头[..头长]) {
        Some((w, h)) => {
            if w > 3840 || h > 2160 {
                return None;
            }
            let 数 = (w as usize).checked_mul(h as usize)?;
            let 字节 = 数.checked_mul(4)?;
            if 字节 == 0 || 字节 > 图像输出上限 {
                return None;
            }
            字节
        }
        None => 0,
    };
    /* 尺寸已知就只解一遍；头部异常时退回两遍试解。 */
    let mut 容量表 = [8usize * 1024 * 1024, 图像输出上限];
    let 尝试数 = if 期望输出 > 0 {
        容量表[0] = 期望输出;
        1
    } else {
        2
    };
    for idx in 0..尝试数 {
        let 容量 = 容量表[idx];
        unsafe {
            媒体内存重置();
            // 一次性预留 源 + 输出，避免分配中途扩容把已写入的源数据冲掉。
            if !媒体确保(长 + 容量 + 64) {
                continue;
            }
            let 源 = aura_media_alloc(长, 1);
            if 源.is_null() {
                continue;
            }
            let 切片 = core::slice::from_raw_parts_mut(源, 长);
            if 读文件范围(路径, 偏移, 切片) != 长 {
                return None;
            }
            let 输出 = aura_media_alloc(容量, 1);
            if 输出.is_null() {
                continue;
            }
            let mut 宽 = 0u32;
            let mut 高 = 0u32;
            let mut 所需 = 0u32;
            let 调用果 = aura_img_decode(
                源,
                长 as u32,
                输出,
                容量 as u32,
                &mut 宽,
                &mut 高,
                &mut 所需,
            );
            if 调用果 != 0 {
                // 输出不够就换更大容量再来；其它错误直接失败。
                if 所需 as usize > 容量 {
                    continue;
                }
                return None;
            }
            /* 资源里有 3840×2160 壁纸；解码结果在输出缓冲，由壁纸池缩到持久缓冲。 */
            if 宽 == 0 || 高 == 0 || 宽 > 3840 || 高 > 2160 {
                return None;
            }
            let 数 = (宽 as usize).checked_mul(高 as usize)?;
            if 所需 as usize != 数.checked_mul(4)? || 所需 as usize > 容量 {
                return None;
            }
            return Some((core::slice::from_raw_parts(输出 as *const u32, 数), 宽, 高));
        }
    }
    None
}

/// 同目录内重命名文件/目录；两条路径都必须是 NUL 结尾。
pub fn 重命名文件(源: &[u8], 目标: &[u8]) -> bool {
    #[cfg(target_arch = "x86_64")]
    unsafe {
        /* AURA_NR_rename=82。该内核函数未在内核导出表暴露，直接 syscall
           分派（aura加载器.c case 82 → sys_rename），避免加载器符号重定位失败。 */
        let 果: isize;
        core::arch::asm!(
            "syscall",
            inlateout("rax") 82usize => 果,
            in("rdi") 源.as_ptr(),
            in("rsi") 目标.as_ptr(),
            lateout("rcx") _,
            lateout("r11") _,
            options(nostack)
        );
        果 == 0
    }
    #[cfg(not(target_arch = "x86_64"))]
    false
}

/// 覆盖写一个小文件（O_WRONLY|O_CREAT|O_TRUNC）。
pub fn 写文件(路径: &[u8], 内容: &[u8]) -> bool {
    const O_WRONLY: i32 = 0o1;
    const O_CREAT: i32 = 0o100;
    const O_TRUNC: i32 = 0o1000;
    unsafe {
        let fd = sys_open(路径.as_ptr(), O_WRONLY | O_CREAT | O_TRUNC, 0o644);
        if fd < 0 {
            return false;
        }
        let n = sys_write(fd, 内容.as_ptr(), 内容.len());
        sys_close(fd);
        n == 内容.len() as isize
    }
}

/// 分块复制普通文件（16KB 缓冲，循环读写；不再受 8KB 整包缓冲限制）。
/// 失败会关闭句柄并删除不完整目标，成功支持 0 字节文件。
pub fn 复制文件(源: &[u8], 目标: &[u8]) -> bool {
    const O_WRONLY: i32 = 0o1;
    const O_CREAT: i32 = 0o100;
    const O_TRUNC: i32 = 0o1000;
    let mut 缓冲 = [0u8; 16384];
    unsafe {
        let 入 = sys_open(源.as_ptr(), 0, 0);
        if 入 < 0 {
            return false;
        }
        let 出 = sys_open(目标.as_ptr(), O_WRONLY | O_CREAT | O_TRUNC, 0o644);
        if 出 < 0 {
            sys_close(入);
            return false;
        }
        let mut 成 = true;
        loop {
            let n = sys_read(入, 缓冲.as_mut_ptr(), 缓冲.len());
            if n < 0 {
                成 = false;
                break;
            }
            if n == 0 {
                break;
            }
            let mut 写 = 0usize;
            while 写 < n as usize {
                let m = sys_write(出, 缓冲.as_ptr().add(写), n as usize - 写);
                if m <= 0 {
                    成 = false;
                    break;
                }
                写 += m as usize;
            }
            if !成 {
                break;
            }
        }
        sys_close(入);
        sys_close(出);
        if !成 {
            sys_unlink(目标.as_ptr());
        }
        成
    }
}

/// 新建目录；已存在按失败处理。
pub fn 建目录(路径: &[u8]) -> bool {
    unsafe { sys_mkdir(路径.as_ptr()) == 0 }
}

/// 启动应用。`路径` / `参数` 都必须以 NUL 结尾（调用方负责）。
/// `参数` 非空时按第 1 代约定：argv[0] 是目标文件路径，argv 只带它。
pub fn 启动程序(路径: &[u8], 参数: Option<&[u8]>) -> i32 {
    match 参数 {
        None => unsafe { run_user_app(路径.as_ptr(), 0, core::ptr::null_mut()) },
        Some(参) => {
            let 表 = [参.as_ptr()];
            unsafe { run_user_app(路径.as_ptr(), 1, 表.as_ptr() as *mut *const u8) }
        }
    }
}

pub fn 关机() {
    unsafe { acpi_poweroff() };
}

/// 启动应用任务后**立即返回**（真窗口模型用，返回 tid）。
///
/// 桌面主循环必须继续跑：它要排空 8042、合成各窗口、处理标题栏/任务栏。
/// 同步 `while app_task_alive { sched_yield }` 会冻住事件循环 —— 内核
/// `run_user_app` 的注释也明确写了「实测双击即卡死」。
pub fn 启动程序任务(路径: &[u8], 参数: Option<&[u8]>) -> u32 {
    let mut 表 = [core::ptr::null(); 2];
    let argc = match 参数 {
        Some(参) => {
            表[0] = 参.as_ptr();
            1
        }
        None => 0,
    };
    unsafe { run_app_as_task(路径.as_ptr(), argc, 表.as_ptr(), 1) }
}

/// 【已弃用】同步等待版，仅给不跑窗口的调用方（终端）保留。
/// 桌面请勿使用：会冻结事件循环。
pub fn 启动程序并等待(路径: &[u8], 参数: Option<&[u8]>) -> i32 {
    let mut 表 = [core::ptr::null(); 2];
    let argc = match 参数 {
        Some(参) => {
            表[0] = 参.as_ptr();
            1
        }
        None => 0,
    };
    // pri=1 是加载器约定的应用档（只落蓝），不是实时优先级。
    let tid = unsafe { run_app_as_task(路径.as_ptr(), argc, 表.as_ptr(), 1) };
    if tid == 0 {
        return -1;
    }
    unsafe {
        while app_task_alive(tid) != 0 {
            sched_yield();
        }
    }
    0
}

/// 结束当前应用任务：加载器长跳回任务体，任务被调度器回收，桌面随即恢复。
pub fn 退出(code: i32) -> ! {
    unsafe { kapi_exit(code) }
}

pub fn 重启() {
    unsafe { acpi_reboot() };
}
