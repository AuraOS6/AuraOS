//! 纯 Rust 窗口共享区
//! ---------------------------------------------------------------------------
//! 桌面与各个应用是独立任务、各有私有页表（加载器 `mov cr3`），所以 Rust 的
//! 静态 `.bss` 无法跨任务共享。这里用内核【已有的通用原语】解决，不再需要
//! 任何内核窗口代码：
//!   · `kmalloc` 分配一块所有私有页表都可见的低区内存，窗口槽表放进去；
//!   · 地址通过**用户态文件** `<家目录>/.窗口共享区`（十进制文本）发布，
//!     应用启动时读回同一地址。
//! 数据结构、槽管理、事件队列、像素缓冲分配全部由 Rust 定义与实现。
//!
//! 原实现借 `aura_set_setting(15, ...)` 发布地址，而内核设置区
//! 键上限被收到 9，键 15 的写入永远失败 → 每个进程各自分配，窗口根本不共享。
//! 现改为文件会合点：内核不再参与，且用一个魔数校验陈旧地址（重启后残留的
//! 旧地址会被识别为无效并重新分配）。

#![allow(unsafe_code)]

use core::ptr;

const 窗口上限: usize = 8;
const 事件上限: usize = 32;
const 标题上限: usize = 64;
const 像素上限: u32 = 8 * 1024 * 1024;
const 无窗口号: u32 = u32::MAX;

/// 会合文件（相对家目录）与共享区头魔数。文件名必须 ASCII（Rust 字节串限制）。
const 共享文件名: &[u8] = b"/.win_share";
const 共享魔数: u32 = 0x4155_5257; /* "AURW" */

/* 状态常量与 Rust 运行时保持一致 */
const 状态普通: u32 = 0;
const 状态最小化: u32 = 1;
const 状态请求关闭: u32 = 2;

#[repr(C)]
struct 窗口槽 {
    号: u32,
    已用: u32,
    已认领: u32,
    tid: u32,
    x: i32,
    y: i32,
    宽: u32,
    高: u32,
    状态: u32,
    焦点: u32,
    脏: u32,
    像素: u32,      /* kmalloc 低区地址 */
    像素容量: u32,
    /* 内容缓冲实际布局尺寸：应用上一次完整绘制时的宽/高。
       与窗口几何（宽/高）分开，设几何只改几何不改它 —— 合成器必须按
       布局尺寸读缓冲（布局≠几何时缩放预览），否则旧布局像素会被按新
       宽高逐行解释，画面扭曲变形。 */
    布局宽: u32,
    布局高: u32,
    事件类型: [u32; 事件上限],
    事件x: [i32; 事件上限],
    事件y: [i32; 事件上限],
    事件数据: [u32; 事件上限],
    头: u32,
    尾: u32,
    标题: [u8; 标题上限],
}

#[repr(C)]
pub struct 共享区 {
    魔数: u32,
    槽: [窗口槽; 窗口上限],
}

extern "C" {
    fn kmalloc(size: usize, flags: u32) -> *mut u8;
    fn kfree(p: *mut u8);
    /// 全应用共享区：共享服务库 Aura图形引擎2.0 导出的静态数据段，内核把该服务窗
    /// 以 PT_KEEP_SHARED 映射进每个应用的私有页表（同一物理页、同一虚拟地址）。
    /// 加载器对未定义引用按名绑定到该地址，不需要任何内核新接口。
    static mut aura_win_share_region: u8;
    /// 全应用共享像素池（8MB，同一共享服务库内）：窗口像素缓冲从这里分配。
    static mut aura_win_pixel_pool: u8;
}

/* kmalloc 极端失败时的本任务内兜底（不共享，但绝不返回空引用）。 */
static mut 应急: core::mem::MaybeUninit<共享区> = core::mem::MaybeUninit::uninit();

/* 本进程已解析出的共享区地址（每次调用都读文件太慢，解析一次缓存）。 */
static mut 已解析地址: usize = 0;

/// 拼 `<家目录>/<名>`（含结尾 0），返回字节长度。
fn 家路径(缓冲: &mut [u8], 名: &[u8]) -> usize {
    let mut n = 0usize;
    unsafe {
        let 家 = crate::家目录();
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

/// 十进制 → ASCII，返回长度。
fn 十进制(值: usize, 出: &mut [u8]) -> usize {
    if 值 == 0 {
        if !出.is_empty() {
            出[0] = b'0';
        }
        return 1;
    }
    let mut 临 = [0u8; 24];
    let mut k = 0usize;
    let mut v = 值;
    while v > 0 && k < 临.len() {
        临[k] = b'0' + (v % 10) as u8;
        v /= 10;
        k += 1;
    }
    let mut n = 0usize;
    while k > 0 && n < 出.len() {
        k -= 1;
        出[n] = 临[k];
        n += 1;
    }
    n
}

/// 读会合文件里的地址（十进制文本）；无文件/非法内容返回 0。
fn 读发布地址() -> usize {
    let mut 路径 = [0u8; 256];
    let n = 家路径(&mut 路径, 共享文件名);
    let mut 缓冲 = [0u8; 32];
    let 读 = crate::读文件(&路径[..n], &mut 缓冲);
    if 读 == 0 {
        return 0;
    }
    let mut v: usize = 0;
    let mut 有 = false;
    for &c in &缓冲[..读.min(缓冲.len())] {
        if c.is_ascii_digit() {
            v = v.saturating_mul(10).saturating_add((c - b'0') as usize);
            有 = true;
        } else if 有 {
            break;
        }
    }
    if 有 {
        v
    } else {
        0
    }
}

fn 写发布地址(地址: usize) -> bool {
    let mut 路径 = [0u8; 256];
    let n = 家路径(&mut 路径, 共享文件名);
    let mut 文 = [0u8; 24];
    let 长 = 十进制(地址, &mut 文);
    crate::写文件(&路径[..n], &文[..长])
}

/// 取得共享区。第一个调用者（桌面）分配并清零、写魔数、发布地址；
/// 后续调用者读回同一地址。魔数不符（例如重启后残留的旧地址）则重新分配。
fn 区() -> &'static mut 共享区 {
    unsafe {
        if 已解析地址 != 0 {
            return &mut *(已解析地址 as *mut 共享区);
        }
        /* 首选：共享服务库导出的全应用共享区（同一物理页、同一虚拟地址）。
           所有应用（含 C 应用）在加载期按名绑定此符号，不再依赖 kmalloc 低区地址 ——
           那些地址可能落在别的应用私有页表被窄化摘除的动态区区间里，访问即 #PF。 */
        let 共享址 = core::ptr::addr_of_mut!(aura_win_share_region) as usize;
        if 共享址 != 0 {
            let 区 = 共享址 as *mut 共享区;
            if (*区).魔数 != 共享魔数 {
                ptr::write_bytes(共享址 as *mut u8, 0, core::mem::size_of::<共享区>());
                (*区).魔数 = 共享魔数;
            }
            已解析地址 = 共享址;
            return &mut *区;
        }
        let 发布 = 读发布地址();
        if 发布 != 0 && *(发布 as *const u32) == 共享魔数 {
            已解析地址 = 发布;
            return &mut *(发布 as *mut 共享区);
        }
        let n = core::mem::size_of::<共享区>();
        let q = kmalloc(n, 1); /* GFP_KERNEL = 1 */
        if q.is_null() {
            /* 私有兜底：不写会合文件，避免把不可共享的地址发布出去 */
            let e = 应急.as_mut_ptr();
            ptr::write_bytes(e as *mut u8, 0, n);
            (*e).魔数 = 共享魔数;
            return &mut *e;
        }
        ptr::write_bytes(q, 0, n);
        let 区 = q as *mut 共享区;
        (*区).魔数 = 共享魔数;
        写发布地址(q as usize);
        /* 并发兜底：若别的进程先发布了，采用它的地址（本次分配的内存弃用） */
        let 定 = 读发布地址();
        let 用 = if 定 != 0 && 定 != q as usize && *(定 as *const u32) == 共享魔数 {
            定
        } else {
            q as usize
        };
        已解析地址 = 用;
        &mut *(用 as *mut 共享区)
    }
}

fn 按号(z: &mut 共享区, 号: u32) -> Option<&mut 窗口槽> {
    if 号 == 无窗口号 {
        return None;
    }
    z.槽.iter_mut().find(|s| s.已用 != 0 && s.号 == 号)
}

/* ==================== 共享像素池分配器 ====================
   池位于共享服务库 .bss（aura_win_pixel_pool，8MB），所有应用私有页表都把它映射到
   同一物理页：桌面合成器读到的像素与应用写入的像素是同一份内存。
   池内布局：[0..16) 控制头 {魔数, 空闲链头(偏移+1)}，其后为 16 字节块头的分配块。
   只有桌面进程（创建/设几何/销毁窗口的那一方）会调用这里的分配与释放。 */
const 池魔数: u32 = 0x5049_5831; /* "PIX1" */
const 池控制字节: usize = 16;
const 池块头长: usize = 16;
const 池总字节: usize = 8 * 1024 * 1024;
const 池对齐: usize = 16;

#[repr(C)]
struct 池块头 {
    大小: u32,   /* 负载字节数（16 对齐） */
    已用: u32,
    下一个: u32, /* 空闲链下一块偏移 + 1；0 = 结束 */
    魔数: u32,
}

unsafe fn 像素池基() -> *mut u8 {
    let a = core::ptr::addr_of_mut!(aura_win_pixel_pool) as usize;
    if a == 0 {
        return ptr::null_mut();
    }
    a as *mut u8
}

unsafe fn 像素池初始化(基: *mut u8) {
    let 控 = 基 as *mut u32;
    if *控 == 池魔数 {
        return;
    }
    ptr::write_bytes(基, 0, 池总字节);
    let 块 = 基.add(池控制字节) as *mut 池块头;
    (*块).大小 = (池总字节 - 池控制字节 - 池块头长) as u32;
    (*块).已用 = 0;
    (*块).下一个 = 0;
    (*块).魔数 = 池魔数;
    *控 = 池魔数;
    *控.add(1) = (池控制字节 + 1) as u32;
}

unsafe fn 像素池分配(字节: usize) -> *mut u8 {
    let 基 = 像素池基();
    if 基.is_null() || 字节 == 0 || 字节 > 池总字节 - 池控制字节 - 池块头长 {
        return ptr::null_mut();
    }
    像素池初始化(基);
    let 需 = (字节 + 池对齐 - 1) & !(池对齐 - 1);
    let 控 = 基 as *mut u32;
    let mut 前: *mut u32 = 控.add(1);
    loop {
        let 链 = *前 as usize;
        if 链 == 0 {
            return ptr::null_mut();
        }
        let 偏 = 链 - 1;
        let 块 = 基.add(偏) as *mut 池块头;
        if (*块).已用 == 0 && (*块).大小 as usize >= 需 {
            let 余 = (*块).大小 as usize - 需;
            if 余 >= 池块头长 + 池对齐 {
                let 新偏 = 偏 + 池块头长 + 需;
                let 新块 = 基.add(新偏) as *mut 池块头;
                (*新块).大小 = (余 - 池块头长) as u32;
                (*新块).已用 = 0;
                (*新块).魔数 = 池魔数;
                (*新块).下一个 = (*块).下一个;
                (*块).大小 = 需 as u32;
                (*块).已用 = 1;
                (*块).下一个 = 0;
                *前 = (新偏 + 1) as u32;
            } else {
                (*块).已用 = 1;
                *前 = (*块).下一个;
                (*块).下一个 = 0;
            }
            return (块 as *mut u8).add(池块头长);
        }
        前 = &mut (*块).下一个;
    }
}

unsafe fn 像素池释放(p: *mut u8) {
    let 基 = 像素池基();
    if 基.is_null() || p.is_null() {
        return;
    }
    let 基址 = 基 as usize;
    let 地 = p as usize;
    if 地 < 基址 + 池控制字节 + 池块头长 || 地 >= 基址 + 池总字节 {
        return;
    }
    let 块 = p.sub(池块头长) as *mut 池块头;
    if (*块).魔数 != 池魔数 || (*块).已用 == 0 {
        return;
    }
    (*块).已用 = 0;
    let 块偏 = (地 - 基址 - 池块头长) as u32;
    let 控 = 基 as *mut u32;
    let mut 前: *mut u32 = 控.add(1);
    loop {
        let 链 = *前 as usize;
        if 链 == 0 || (链 - 1) > 块偏 as usize {
            break;
        }
        前 = &mut (*(基.add(链 - 1) as *mut 池块头)).下一个;
    }
    (*块).下一个 = *前;
    *前 = 块偏 + 1;
    /* 与后继合并（空闲链按偏移升序，后继就是 (*块).下一个） */
    let 后链 = (*块).下一个 as usize;
    if 后链 != 0 {
        let 后偏 = 后链 - 1;
        if 块偏 as usize + 池块头长 + (*块).大小 as usize == 后偏 {
            let 后块 = 基.add(后偏) as *mut 池块头;
            (*块).大小 = (*块).大小 + 池块头长 as u32 + (*后块).大小;
            (*块).下一个 = (*后块).下一个;
            (*后块).魔数 = 0;
        }
    }
}

unsafe fn 释放像素(址: u32) {
    if 址 == 0 {
        return;
    }
    let 基 = 像素池基() as usize;
    let a = 址 as usize;
    if 基 != 0 && a >= 基 && a < 基 + 池总字节 {
        像素池释放(a as *mut u8);
    } else {
        kfree(a as *mut u8);
    }
}

/// 尺寸变化优先复用已分配缓冲：拖动每帧调一次，不能每次都重新分配 8MB。
fn 分配像素(s: &mut 窗口槽, 宽: u32, 高: u32) -> bool {
    let 字节 = 宽 as u64 * 高 as u64 * 4;
    if 宽 == 0 || 高 == 0 || 字节 > 像素上限 as u64 {
        return false;
    }
    if 字节 as u32 > s.像素容量 {
        let mut 新 = 字节 as u32;
        let 翻倍 = s.像素容量.saturating_mul(2);
        if 翻倍 > 新 && 翻倍 <= 像素上限 {
            新 = 翻倍;
        }
        /* 优先从共享像素池分配（所有应用同一物理页）；池不可用才退回 kmalloc。 */
        let mut p = unsafe { 像素池分配(新 as usize) };
        if p.is_null() {
            p = unsafe { kmalloc(新 as usize, 1) };
        }
        if p.is_null() {
            return false;
        }
        if s.像素 != 0 {
            unsafe { 释放像素(s.像素) };
        }
        unsafe { ptr::write_bytes(p, 0, 新 as usize) };
        s.像素 = p as u32;
        s.像素容量 = 新;
        /* 新缓冲全零：内容同样是按新尺寸的空白帧，布局直接跟上。 */
        s.布局宽 = 宽;
        s.布局高 = 高;
    }
    s.宽 = 宽;
    s.高 = 高;
    s.脏 = 1;
    true
}

pub fn 创建(号: u32, x: i32, y: i32, 宽: u32, 高: u32, 标题: &[u8]) -> u32 {
    let z = 区();
    if 按号(z, 号).is_some() {
        return 0;
    }
    let 空 = match z.槽.iter_mut().find(|s| s.已用 == 0) {
        Some(s) => s,
        None => return 0,
    };
    unsafe { ptr::write_bytes(空 as *mut 窗口槽 as *mut u8, 0, core::mem::size_of::<窗口槽>()) };
    if !分配像素(空, 宽, 高) {
        return 0;
    }
    空.号 = 号;
    空.已用 = 1;
    空.x = x;
    空.y = y;
    空.状态 = 状态普通;
    let mut n = 0usize;
    while n + 1 < 标题上限 && n < 标题.len() && 标题[n] != 0 {
        空.标题[n] = 标题[n];
        n += 1;
    }
    1
}

pub fn 销毁(号: u32) -> u32 {
    let z = 区();
    if let Some(s) = 按号(z, 号) {
        if s.像素 != 0 {
            unsafe { 释放像素(s.像素) };
        }
        unsafe { ptr::write_bytes(s as *mut 窗口槽 as *mut u8, 0, core::mem::size_of::<窗口槽>()) };
        return 1;
    }
    0
}

pub fn 枚举(序: u32) -> u32 {
    let z = 区();
    let mut n = 0u32;
    for s in z.槽.iter() {
        if s.已用 == 0 {
            continue;
        }
        if n == 序 {
            return s.号;
        }
        n += 1;
    }
    无窗口号
}

pub fn 设几何(号: u32, x: i32, y: i32, 宽: u32, 高: u32) -> u32 {
    let z = 区();
    if let Some(s) = 按号(z, 号) {
        if (宽 != s.宽 || 高 != s.高) && !分配像素(s, 宽, 高) {
            return 0;
        }
        s.x = x;
        s.y = y;
        s.脏 = 1;
        return 1;
    }
    0
}

pub fn 几何(号: u32, x: &mut i32, y: &mut i32, 宽: &mut u32, 高: &mut u32) -> u32 {
    let z = 区();
    if let Some(s) = 按号(z, 号) {
        *x = s.x;
        *y = s.y;
        *宽 = s.宽;
        *高 = s.高;
        return 1;
    }
    0
}

pub fn 状态(号: u32) -> u32 {
    let z = 区();
    match 按号(z, 号) {
        Some(s) => s.状态,
        None => 状态请求关闭,
    }
}

pub fn 设状态(号: u32, v: u32) {
    let z = 区();
    if let Some(s) = 按号(z, 号) {
        s.状态 = v;
        s.脏 = 1;
    }
}

pub fn 请求关闭(号: u32) -> u32 {
    let z = 区();
    if let Some(s) = 按号(z, 号) {
        s.状态 = 状态请求关闭;
        s.脏 = 1;
        return 1;
    }
    0
}

pub fn 聚焦(号: u32) -> u32 {
    let z = 区();
    match 按号(z, 号) {
        Some(s) => s.焦点,
        None => 0,
    }
}

pub fn 设焦点(号: u32) -> u32 {
    let z = 区();
    if 按号(z, 号).is_none() {
        return 0;
    }
    for s in z.槽.iter_mut() {
        s.焦点 = if s.已用 != 0 && s.号 == 号 { 1 } else { 0 };
    }
    1
}

pub fn 像素(号: u32) -> *mut u32 {
    let z = 区();
    match 按号(z, 号) {
        Some(s) => s.像素 as *mut u32,
        None => ptr::null_mut(),
    }
}

pub fn 脏(号: u32) -> u32 {
    let z = 区();
    按号(z, 号).map(|s| s.脏).unwrap_or(0)
}

pub fn 清脏(号: u32) {
    let z = 区();
    if let Some(s) = 按号(z, 号) {
        s.脏 = 0;
    }
}

pub fn 标脏(号: u32) {
    let z = 区();
    if let Some(s) = 按号(z, 号) {
        s.脏 = 1;
    }
}

/// 读内容缓冲实际布局尺寸；无有效布局（未绘制/超容量）返回 0。
pub fn 布局尺寸(号: u32, 宽: &mut u32, 高: &mut u32) -> u32 {
    let z = 区();
    if let Some(s) = 按号(z, 号) {
        let 字节 = s.布局宽 as u64 * s.布局高 as u64 * 4;
        if s.布局宽 == 0 || s.布局高 == 0 || s.像素 == 0 || 字节 > s.像素容量 as u64 {
            return 0;
        }
        *宽 = s.布局宽;
        *高 = s.布局高;
        return 1;
    }
    0
}

/// 应用按 (宽, 高) 完整绘制完一帧后提交：同时更新布局尺寸与脏位。
pub fn 标脏布局(号: u32, 宽: u32, 高: u32) {
    let z = 区();
    if let Some(s) = 按号(z, 号) {
        if 宽 != 0 && 高 != 0 && 宽 as u64 * 高 as u64 * 4 <= s.像素容量 as u64 {
            s.布局宽 = 宽;
            s.布局高 = 高;
        }
        s.脏 = 1;
    }
}

pub fn 标题(号: u32, 出: &mut [u8]) -> u32 {
    let z = 区();
    if let Some(s) = 按号(z, 号) {
        let mut n = 0usize;
        while n < 出.len() && n < 标题上限 && s.标题[n] != 0 {
            出[n] = s.标题[n];
            n += 1;
        }
        return n as u32;
    }
    0
}

pub fn tid(号: u32) -> u32 {
    let z = 区();
    按号(z, 号).map(|s| s.tid).unwrap_or(0)
}

pub fn 已认领(号: u32) -> u32 {
    let z = 区();
    按号(z, 号).map(|s| s.已认领).unwrap_or(0)
}

/// 应用认领一个尚未绑定的窗口槽，返回窗口号。
/// `已认领` 是独立标志，不依赖 tid（应用任务里 sched_current_tid 可能为 0）。
pub fn 认领() -> u32 {
    let z = 区();
    for s in z.槽.iter_mut() {
        if s.已用 == 0 || s.已认领 != 0 {
            continue;
        }
        s.已认领 = 1;
        s.tid = 0;
        return s.号;
    }
    无窗口号
}

/// 桌面投递一条事件；环满时丢最旧一条。
pub fn 投递(号: u32, 类型: u32, x: i32, y: i32, 数据: u32) -> u32 {
    let z = 区();
    if let Some(s) = 按号(z, 号) {
        let 下一 = (s.尾 + 1) % 事件上限 as u32;
        if 下一 == s.头 {
            s.头 = (s.头 + 1) % 事件上限 as u32;
        }
        let i = s.尾 as usize;
        s.事件类型[i] = 类型;
        s.事件x[i] = x;
        s.事件y[i] = y;
        s.事件数据[i] = 数据;
        s.尾 = 下一;
        return 1;
    }
    0
}

pub fn 取事件(号: u32, 类型: &mut u32, x: &mut i32, y: &mut i32, 数据: &mut u32) -> u32 {
    let z = 区();
    if let Some(s) = 按号(z, 号) {
        if s.头 == s.尾 {
            return 0;
        }
        let i = s.头 as usize;
        *类型 = s.事件类型[i];
        *x = s.事件x[i];
        *y = s.事件y[i];
        *数据 = s.事件数据[i];
        s.头 = (s.头 + 1) % 事件上限 as u32;
        return 1;
    }
    0
}

#[allow(dead_code)]
const _状态最小化: u32 = 状态最小化;
