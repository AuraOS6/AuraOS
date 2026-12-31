//! # Aura 桌面 2.0 —— 可执行入口
//!
//! 本 crate **只负责桌面**：把 [`aura_desktop_2::桌面`] 接到内核。
//! 平台层（帧缓冲画布 / 输入 / 帧钟 / 内核 FFI）在 `Aura运行时2.0`，
//! 渲染逻辑在 `Aura图形引擎2.0`，三者是分开的 crate，产物也是分开的 `.aua`。
//!
//! ```text
//!   crt0 (_start) → main() → 主循环
//!                              ├─ 输入.每圈()     见 Aura运行时2.0
//!                              ├─ 桌面.事件/更新/绘制见 Aura桌面主程序2.0
//!                              └─ 画布直写 LFB    见 Aura运行时2.0
//! ```

#![no_std]
#![allow(non_snake_case)]

use core::panic::PanicInfo;

use aura_desktop_2::宿主::{宿主 as 宿主接口, 时刻};
use aura_desktop_2::桌面::桌面;
use aura_desktop_2::状态::{运行窗口项, 运行窗口最多};
use aura_desktop_2::动作;
use aura_graphics_engine_2::图形行为::{按键, 事件, 修饰键};
use aura_graphics_engine_2::图形结构::{点, 尺寸};
use aura_graphics_engine_2::图形渲染::画布 as _;

use aura_runtime_2 as 运行时;
use aura_runtime_2::输入;
use aura_runtime_2::屏幕画布;

#[path = "窗口层.rs"]
mod 窗口层;
use 窗口层::窗口层 as 窗口层类型;

#[panic_handler]
fn 恐慌(_: &PanicInfo) -> ! {
    // 桌面崩溃不应该拖垮内核：把控制权交回调度器后停住。
    运行时::让出();
    loop {
        core::hint::spin_loop();
    }
}

/// crt0 在 `main` 返回后调用；桌面主循环不返回，真返回了就停机。
#[no_mangle]
pub extern "C" fn exit_app(_code: i32) {
    loop {
        core::hint::spin_loop();
    }
}

// ============================================================================
// 宿主：内核 VFS / 时钟 / 启动
// ============================================================================

const 路径容量: usize = 256;
const 文件缓冲: usize = 8192;

static mut 路径缓冲: [u8; 路径容量] = [0; 路径容量];
static mut 参数缓冲: [u8; 路径容量] = [0; 路径容量];
static mut 日志缓冲: [u8; 192] = [0; 192];
static mut 文件缓冲区: [u8; 文件缓冲] = [0; 文件缓冲];
static mut 快捷方式缓冲: [u8; 路径容量] = [0; 路径容量];
static mut 壁纸配置缓冲: [u8; 路径容量] = [0; 路径容量];
static mut 设置路径缓冲: [u8; 路径容量] = [0; 路径容量];
/// 安装包整包暂存（BSS 静态区，必定可写；不再依赖大块 kmalloc）。
static mut 安装缓冲: [u8; 8 * 1024 * 1024] = [0; 8 * 1024 * 1024];

/// 与内核 SchedTaskInfo ABI 对齐，仅用于内置任务管理器采样只读快照。
#[repr(C)]
#[derive(Clone, Copy)]
struct 采样任务 {
    tid: u32,
    state: i32,
    pri: i32,
    dyn_pri: i32,
    running_on: u32,
    home_cpu: u32,
    policy: u8,
    cpu_time: u64,
    cpu_affinity: u32,
    name: [u8; 24],
    kind: i32,
    run_delay_us: u64,
    preempt_cnt: u32,
    wait_us: u64,
}
const fn 空采样任务() -> 采样任务 {
    采样任务 {
        tid: 0, state: 0, pri: 0, dyn_pri: 0, running_on: 0, home_cpu: 0,
        policy: 0, cpu_time: 0, cpu_affinity: 0, name: [0; 24], kind: 0,
        run_delay_us: 0, preempt_cnt: 0, wait_us: 0,
    }
}
static mut 采样任务表: [采样任务; 48] = [空采样任务(); 48];
extern "C" {
    fn sched_enum_tasks(出: *mut 采样任务, 上限: i32) -> i32;
    fn sched_del_task(tid: u32) -> i32;
}

/// 把 `文本` 写进缓冲并以 NUL 结尾，返回不含 NUL 的长度。
fn 写Nul(缓冲: &mut [u8], 文本: &str) -> usize {
    let 字节 = 文本.as_bytes();
    let 长 = 字节.len().min(缓冲.len() - 1);
    缓冲[..长].copy_from_slice(&字节[..长]);
    缓冲[长] = 0;
    长
}

/// 追加一段文本到 NUL 结尾字节缓冲，返回是否成功（溢出返回 false）。
fn 追加段(出: &mut [u8], n: &mut usize, 段: &str) -> bool {
    for &b in 段.as_bytes() {
        if *n + 1 >= 出.len() {
            return false;
        }
        出[*n] = b;
        *n += 1;
    }
    出[*n] = 0;
    true
}

/// 从 .aua 头部元数据取一个键的值（写进 out，返回字节数；0 = 无此键）。
fn 元字段(buf: &[u8], key: &str, out: &mut [u8]) -> usize {
    if buf.len() < 12 {
        return 0;
    }
    let mlen = (buf[5] as usize)
        | ((buf[6] as usize) << 8)
        | ((buf[7] as usize) << 16)
        | ((buf[8] as usize) << 24);
    let end = (12 + mlen).min(buf.len());
    let meta = &buf[12..end];
    let klen = key.len();
    let mut i = 0usize;
    while i < meta.len() {
        let mut j = i;
        while j < meta.len() && meta[j] != b';' && meta[j] != b'\n' {
            j += 1;
        }
        let line = &meta[i..j];
        if line.len() > klen && &line[..klen] == key.as_bytes() && line[klen] == b'=' {
            let mut v = &line[klen + 1..];
            while let Some(&c) = v.first() {
                if c == b' ' || c == b'\t' {
                    v = &v[1..];
                } else {
                    break;
                }
            }
            let nn = v.len().min(out.len());
            out[..nn].copy_from_slice(&v[..nn]);
            return nn;
        }
        i = j + 1;
    }
    0
}

fn 读小端16(b: &[u8], i: usize) -> usize {
    (b[i] as usize) | ((b[i + 1] as usize) << 8)
}

fn 读小端32(b: &[u8], i: usize) -> usize {
    (b[i] as usize)
        | ((b[i + 1] as usize) << 8)
        | ((b[i + 2] as usize) << 16)
        | ((b[i + 3] as usize) << 24)
}

/// 归档内相对路径安全校验：非空、非绝对、无 '\\'、无 '.'/'..' 段。
fn 归档路径安全(p: &[u8]) -> bool {
    if p.is_empty() || p[0] == b'/' || p.contains(&b'\\') || p[p.len() - 1] == b'/' {
        return false;
    }
    for 段 in p.split(|&b| b == b'/') {
        if 段.is_empty() || 段 == b"." || 段 == b".." {
            return false;
        }
    }
    true
}

/// 按路径里的 '/' 逐级建父目录（路径须 NUL 结尾）。
fn 建父目录链(路径: &[u8]) {
    let mut i = 0usize;
    while i < 路径.len() && 路径[i] != 0 {
        if 路径[i] == b'/' && i > 0 {
            let mut 段 = [0u8; 256];
            let n = i.min(段.len() - 1);
            段[..n].copy_from_slice(&路径[..n]);
            段[n] = 0;
            let _ = 运行时::建目录(&段[..=n]);
        }
        i += 1;
    }
}

/// 安装一个 .aua：
///   AURP 归档安装包 → 逐文件解压到 <目录>/<包名>/（可含任意多文件/子目录）
///   AURA 执行包      → 直接放到 <目录>/<包名>/<包名>.aua（兼容旧式单文件包）
/// 非 hidden=1 且含入口包时写 usr/root/zm 桌面快捷方式。
/// `目录` 为向导里填写的安装位置（空 = /run）；GUI 向导与终端各自触发。
fn 安装应用包(路径: &str, 目录: &str) -> bool {
    let 串 = unsafe { &mut *core::ptr::addr_of_mut!(路径缓冲) };
    let 长 = 写Nul(串, 路径);
    let 总 = 运行时::文件长度(&串[..=长]) as usize;
    let 上限 = 8 * 1024 * 1024usize;
    if 总 < 12 || 总 > 上限 {
        return false;
    }
    let buf = unsafe { &mut *core::ptr::addr_of_mut!(安装缓冲) };
    let mut 读 = 0usize;
    while 读 < 总 {
        let 块 = (总 - 读).min(64 * 1024);
        let n = 运行时::读文件范围(&串[..=长], 读 as u32, &mut buf[读..读 + 块]);
        if n == 0 {
            break;
        }
        读 += n;
    }
    if 读 != 总 {
        return false;
    }
    let 魔 = &buf[..4];
    let 是归档 = 魔 == &b"AURP"[..];
    let 是应用 = 魔 == &b"AURA"[..];
    if !是归档 && !是应用 {
        return false;
    }
    let 名 = match 路径.rfind('/') {
        Some(i) => &路径[i + 1..],
        None => 路径,
    };
    let 基 = 名.strip_suffix(".aua").unwrap_or(名);
    if 基.is_empty() {
        return false;
    }
    let mut 显buf = [0u8; 96];
    let 显n = 元字段(&buf[..读], "display", &mut 显buf);
    let 显: &str = if 显n > 0 {
        core::str::from_utf8(&显buf[..显n]).unwrap_or(基)
    } else {
        基
    };
    let mut vbuf = [0u8; 8];
    let vn = 元字段(&buf[..读], "hidden", &mut vbuf);
    let 隐藏 = (vn == 1 && vbuf[0] == b'1') || (vn == 4 && &vbuf[..4] == &b"true"[..]);
    // 安装位置：向导里可自定义（默认 /run）。去掉首尾空白与多余的 '/'。
    let 输入 = 目录.trim().trim_matches('/');
    let 根 = if 输入.is_empty() { "run" } else { 输入 };
    let mut 目 = [0u8; 192];
    let mut 目长 = 0usize;
    for 段 in 根.split('/').filter(|段| !段.is_empty()) {
        if !追加段(&mut 目, &mut 目长, 段) {
            return false;
        }
        let _ = 运行时::建目录(&目[..=目长]);
        if !追加段(&mut 目, &mut 目长, "/") {
            return false;
        }
    }
    let 目串 = match core::str::from_utf8(&目[..目长]) {
        Ok(s) => s,
        Err(_) => "run/",
    };
    // <目录>/<包名> 目录
    let mut p = [0u8; 192];
    let mut pl = 0usize;
    if !追加段(&mut p, &mut pl, 目串) || !追加段(&mut p, &mut pl, 基) {
        return false;
    }
    let _ = 运行时::建目录(&p[..=pl]);

    let mut 有入口 = false;
    if 是归档 {
        // AURP: [12B 头 + meta][u32 文件数][u16 路径长 + 路径 + u32 数据长 + 数据]*
        let 元长 = 读小端32(&buf[..读], 5);
        let mut pos = match 12usize.checked_add(元长) {
            Some(v) if v + 4 <= 读 => v,
            _ => return false,
        };
        let 文件数 = 读小端32(&buf[..读], pos);
        pos += 4;
        if 文件数 == 0 || 文件数 > 4096 {
            return false;
        }
        let mut 写数 = 0usize;
        for _ in 0..文件数 {
            if pos + 2 > 读 {
                return false;
            }
            let plen = 读小端16(&buf[..读], pos);
            pos += 2;
            if plen == 0 || plen > 512 || pos + plen + 4 > 读 {
                return false;
            }
            let 原路 = &buf[pos..pos + plen];
            pos += plen;
            let dlen = 读小端32(&buf[..读], pos);
            pos += 4;
            if pos + dlen > 读 {
                return false;
            }
            let 数据 = &buf[pos..pos + dlen];
            pos += dlen;
            if !归档路径安全(原路) {
                continue;
            }
            let 相对 = match core::str::from_utf8(原路) {
                Ok(s) => s,
                Err(_) => continue,
            };
            let mut fp = [0u8; 384];
            let mut fl = 0usize;
            if !追加段(&mut fp, &mut fl, 目串)
                || !追加段(&mut fp, &mut fl, 基)
                || !追加段(&mut fp, &mut fl, "/")
                || !追加段(&mut fp, &mut fl, 相对)
            {
                return false;
            }
            建父目录链(&fp[..=fl]);
            let _ = 运行时::删文件(&fp[..=fl]);
            if !运行时::写文件(&fp[..=fl], 数据) {
                return false;
            }
            写数 += 1;
            if 相对.len() == 基.len() + 4
                && &相对.as_bytes()[..基.len()] == 基.as_bytes()
                && &相对.as_bytes()[基.len()..] == &b".aua"[..]
            {
                有入口 = true;
            }
        }
        if 写数 == 0 {
            return false;
        }
    } else {
        // AURA 执行包：整包含包尾图标一起落位到 <目录>/<包名>/<包名>.aua
        let mut fp = [0u8; 256];
        let mut fl = 0usize;
        if !追加段(&mut fp, &mut fl, 目串)
            || !追加段(&mut fp, &mut fl, 基)
            || !追加段(&mut fp, &mut fl, "/")
            || !追加段(&mut fp, &mut fl, 基)
            || !追加段(&mut fp, &mut fl, ".aua")
        {
            return false;
        }
        let _ = 运行时::删文件(&fp[..=fl]);
        if !运行时::写文件(&fp[..=fl], &buf[..读]) {
            return false;
        }
        有入口 = true;
    }
    // 桌面快捷方式（hidden=1 的内部组件/系统软件不写）
    if !隐藏 && 有入口 {
        let _ = 运行时::建目录(b"usr/root\0");
        let _ = 运行时::建目录(b"usr/root/zm\0");
        let mut sc = [0u8; 192];
        let mut sl = 0usize;
        if 追加段(&mut sc, &mut sl, "usr/root/zm/")
            && 追加段(&mut sc, &mut sl, 显)
            && 追加段(&mut sc, &mut sl, ".desktop")
        {
            let mut body = [0u8; 320];
            let mut bl = 0usize;
            let _ = 追加段(&mut body, &mut bl, "name=");
            let _ = 追加段(&mut body, &mut bl, 显);
            /* target 用绝对写法，桌面按 target 反查已装包（含自定义目录）。 */
            let _ = 追加段(&mut body, &mut bl, "\ntarget=/");
            let _ = 追加段(&mut body, &mut bl, 目串);
            let _ = 追加段(&mut body, &mut bl, 基);
            let _ = 追加段(&mut body, &mut bl, "/");
            let _ = 追加段(&mut body, &mut bl, 基);
            let _ = 追加段(&mut body, &mut bl, ".aua\n");
            let _ = 运行时::删文件(&sc[..=sl]);
            let _ = 运行时::写文件(&sc[..=sl], &body[..bl]);
        }
    }
    true
}

fn 追加数值<const N: usize>(出: &mut aura_graphics_engine_2::文本<N>, mut n: u32) {
    let mut 数 = [0u8; 10];
    let mut i = 0usize;
    if n == 0 {
        数[0] = b'0';
        i = 1;
    } else {
        let mut 倒 = [0u8; 10];
        let mut k = 0usize;
        while n > 0 {
            倒[k] = b'0' + (n % 10) as u8;
            n /= 10;
            k += 1;
        }
        while k > 0 {
            k -= 1;
            数[i] = 倒[k];
            i += 1;
        }
    }
    if let Ok(s) = core::str::from_utf8(&数[..i]) {
        出.追加_str(s);
    }
}

// ============================================================================
// 回收站（特殊目录 /usr/root/.trash）
// ============================================================================

const 回收目录: &str = "/usr/root/.trash";

/// 路径是否位于回收站内（含回收站本身）。
fn 在回收站内(路径: &str) -> bool {
    路径 == 回收目录
        || 路径
            .strip_prefix(回收目录)
            .map(|尾| 尾.starts_with('/'))
            .unwrap_or(false)
}

/// 回收站内目标全路径：重名时在扩展名前追加 `_1`、`_2`…，最多尝试 64 次。
fn 回收目标(原路径: &str) -> Option<aura_graphics_engine_2::文本<512>> {
    let 名 = match 原路径.rfind('/') {
        Some(i) => &原路径[i + 1..],
        None => 原路径,
    };
    if 名.is_empty() || 名 == "." || 名 == ".." {
        return None;
    }
    let mut 已有: [[u8; 64]; 64] = [[0; 64]; 64];
    let mut 已长 = [0usize; 64];
    let mut 已有数 = 0usize;
    运行时::列目录(b"/usr/root/.trash\0", &mut |目录名: &str, _是目录: bool| {
        if 已有数 < 64 {
            let b = 目录名.as_bytes();
            let n = b.len().min(64);
            已有[已有数][..n].copy_from_slice(&b[..n]);
            已长[已有数] = n;
            已有数 += 1;
        }
    });
    let 字节 = 名.as_bytes();
    let 点 = 字节.iter().rposition(|&b| b == b'.').filter(|&i| i > 0);
    for 序 in 0..64u32 {
        let mut 候名 = aura_graphics_engine_2::文本::<512>::空();
        if let Some(p) = 点 {
            if let Ok(干) = core::str::from_utf8(&字节[..p]) {
                let _ = 候名.追加_str(干);
            }
            if 序 > 0 {
                let _ = 候名.追加_str("_");
                追加数值(&mut 候名, 序);
            }
            if let Ok(尾) = core::str::from_utf8(&字节[p..]) {
                let _ = 候名.追加_str(尾);
            }
        } else {
            let _ = 候名.追加_str(名);
            if 序 > 0 {
                let _ = 候名.追加_str("_");
                追加数值(&mut 候名, 序);
            }
        }
        let mut 冲突 = false;
        let 候字节 = 候名.取().as_bytes();
        for k in 0..已有数 {
            if &已有[k][..已长[k]] == 候字节 {
                冲突 = true;
                break;
            }
        }
        if !冲突 {
            let mut 全 = aura_graphics_engine_2::文本::<512>::空();
            let _ = 全.追加_str(回收目录);
            let _ = 全.追加_str("/");
            let _ = 全.追加_str(候名.取());
            return Some(全);
        }
    }
    None
}

fn 移动路径(源: &str, 目标: &str) -> bool {
    let mut 源b = [0u8; 路径容量];
    let 源长 = 写Nul(&mut 源b, 源);
    let mut 目b = [0u8; 路径容量];
    let 目长 = 写Nul(&mut 目b, 目标);
    运行时::重命名文件(&源b[..=源长], &目b[..=目长])
}

/// rmdir：内核 AURA_NR_rmdir=84 未进导出表，直接走 syscall 分派。
fn 删目录路径(路径: &str) -> bool {
    let mut b = [0u8; 路径容量];
    let _ = 写Nul(&mut b, 路径);
    #[cfg(target_arch = "x86_64")]
    unsafe {
        let 果: isize;
        core::arch::asm!(
            "syscall",
            inlateout("rax") 84usize => 果,
            in("rdi") b.as_ptr(),
            lateout("rcx") _,
            lateout("r11") _,
            options(nostack)
        );
        果 == 0
    }
    #[cfg(not(target_arch = "x86_64"))]
    false
}

/// 永久删除：文件 unlink；目录先递归清空子项再 rmdir。
fn 永久删除深(路径: &str, 深: usize) -> bool {
    if 深 > 8 {
        return false;
    }
    let mut b = [0u8; 路径容量];
    let 长 = 写Nul(&mut b, 路径);
    if 运行时::删文件(&b[..=长]) {
        return true;
    }
    let mut 子名: [[u8; 64]; 64] = [[0; 64]; 64];
    let mut 子长 = [0usize; 64];
    let mut 子数 = 0usize;
    运行时::列目录(&b[..=长], &mut |目录名: &str, _是目录: bool| {
        if 子数 < 64 {
            let s = 目录名.as_bytes();
            let n = s.len().min(64);
            子名[子数][..n].copy_from_slice(&s[..n]);
            子长[子数] = n;
            子数 += 1;
        }
    });
    if 子数 > 0 {
        for i in 0..子数 {
            if let Ok(子) = core::str::from_utf8(&子名[i][..子长[i]]) {
                let mut 路 = aura_graphics_engine_2::文本::<512>::空();
                let _ = 路.追加_str(路径);
                if !路径.ends_with('/') {
                    let _ = 路.追加_str("/");
                }
                let _ = 路.追加_str(子);
                if !永久删除深(路.取(), 深 + 1) {
                    return false;
                }
            }
        }
    }
    删目录路径(路径)
}

fn 永久删除(路径: &str) -> bool {
    永久删除深(路径, 0)
}

// ============================================================================
// 显示配置持久化（<家目录>/display.cfg：`宽 高 缩放`）
// ============================================================================

fn 配置路径(名: &[u8], 出: &mut [u8]) -> usize {
    let 家 = 运行时::家目录();
    let mut 长 = 0usize;
    unsafe {
        if !家.is_null() {
            while 长 + 1 < 出.len() && *家.add(长) != 0 {
                出[长] = *家.add(长);
                长 += 1;
            }
        }
    }
    for &b in 名 {
        if 长 < 出.len() {
            出[长] = b;
            长 += 1;
        }
    }
    长
}

fn 解析显示配置(文: &[u8]) -> (Option<(u32, u32)>, u32) {
    let mut 数 = [0u32; 3];
    let mut 数数 = 0usize;
    let mut 当前 = 0u32;
    let mut 有 = false;
    for &c in 文 {
        if c.is_ascii_digit() {
            当前 = 当前.saturating_mul(10).saturating_add((c - b'0') as u32);
            有 = true;
        } else if 有 {
            if 数数 < 3 {
                数[数数] = 当前;
                数数 += 1;
            }
            当前 = 0;
            有 = false;
        }
    }
    if 有 && 数数 < 3 {
        数[数数] = 当前;
        数数 += 1;
    }
    let 分辨率 = if 数数 >= 2
        && (640..=3840).contains(&数[0])
        && (480..=2160).contains(&数[1])
    {
        Some((数[0], 数[1]))
    } else {
        None
    };
    let 缩放 = if 数数 >= 3 && (50..=400).contains(&数[2]) {
        数[2]
    } else {
        100
    };
    (分辨率, 缩放)
}

fn 读显示配置() -> (Option<(u32, u32)>, u32) {
    let mut 路 = [0u8; 128];
    let 长 = 配置路径(b"/display.cfg\0", &mut 路);
    let mut 文 = [0u8; 64];
    let n = 运行时::读文件(&路[..长], &mut 文);
    if n == 0 {
        return (None, 100);
    }
    解析显示配置(&文[..n])
}

fn 保存显示配置() -> bool {
    let mut 路 = [0u8; 128];
    let 长 = 配置路径(b"/display.cfg\0", &mut 路);
    let mut 出: aura_graphics_engine_2::文本<64> = aura_graphics_engine_2::文本::空();
    追加数值(&mut 出, 运行时::物理屏宽());
    出.追加_str(" ");
    追加数值(&mut 出, 运行时::物理屏高());
    出.追加_str(" ");
    追加数值(&mut 出, 运行时::界面缩放());
    出.追加_str("\n");
    运行时::写文件(&路[..长], 出.取().as_bytes())
}

/// 逻辑画布（界面缩放 != 100%）或物理画布（缩放 100%）。
fn 取画布<'a>(
    逻辑: &'a mut Option<屏幕画布>,
    物理: &'a mut 屏幕画布,
) -> &'a mut 屏幕画布 {
    match 逻辑 {
        Some(c) => c,
        None => 物理,
    }
}

/// 跟随分辨率/缩放变化刷新画布：物理画布按新几何重建，逻辑画布按需创建。
fn 同步显示(
    逻辑: &mut Option<屏幕画布>,
    物理: &mut 屏幕画布,
    已同步代数: &mut u32,
) {
    let 代 = 运行时::屏幕代数();
    if 代 != *已同步代数 {
        *已同步代数 = 代;
        运行时::刷新物理画布(物理);
    }
    let 缩放 = 运行时::界面缩放().max(1);
    if 缩放 != 100 {
        let lw = (运行时::物理屏宽() * 100 / 缩放).max(1);
        let lh = (运行时::物理屏高() * 100 / 缩放).max(1);
        let 需建 = match 逻辑 {
            Some(c) => c.宽() != lw || c.高() != lh,
            None => true,
        };
        if 需建 {
            *逻辑 = 运行时::准备逻辑画布(lw, lh);
        }
    } else {
        *逻辑 = None;
    }
}

/// 一次呈现：缩放 != 100 时先把逻辑画布放大到物理画布再提交，否则直接提交。
fn 呈现画面(逻辑: &mut Option<屏幕画布>, 物理: &mut 屏幕画布) {
    if let Some(ref mut 源) = *逻辑 {
        运行时::缩放呈现(源, 物理);
        物理.呈现();
    } else {
        物理.呈现();
    }
}

struct 内核宿主;

impl 宿主接口 for 内核宿主 {
    fn 屏幕尺寸(&self) -> 尺寸 {
        尺寸::新(运行时::屏宽(), 运行时::屏高())
    }

    fn 毫秒(&self) -> u32 {
        (运行时::微秒() / 1000) as u32
    }

    fn 时刻(&self) -> 时刻 {
        let 钟 = 运行时::现在时刻();
        时刻 {
            年: 钟.年,
            月: 钟.月,
            日: 钟.日,
            时: 钟.时,
            分: 钟.分,
            秒: 钟.秒,
        }
    }

    fn 枚举桌面项(&mut self, 回调: &mut dyn FnMut(&str, bool)) {
        // 桌面目录与快捷方式目录是同一个：/usr/root/zm。
        self.枚举目录("/usr/root/zm", 回调);
    }

    fn 枚举目录(&mut self, 路径: &str, 回调: &mut dyn FnMut(&str, bool)) {
        let 串 = unsafe { &mut *core::ptr::addr_of_mut!(快捷方式缓冲) };
        let 长 = 写Nul(串, 路径);
        运行时::列目录(&串[..=长], 回调);
    }

    fn 启动(&mut self, 路径: &str, 参数: &[&str]) -> i32 {
        let 串 = unsafe { &mut *core::ptr::addr_of_mut!(路径缓冲) };
        let 长 = 写Nul(串, 路径);
        let 参 = unsafe { &mut *core::ptr::addr_of_mut!(参数缓冲) };
        let 带参 = if 参数.is_empty() {
            None
        } else {
            let 参长 = 写Nul(参, 参数[0]);
            Some(&参[..=参长])
        };
        // 真窗口模型：启动即返回，桌面主循环继续排空输入/合成窗口。
        // 同步等待会冻住事件循环（内核 run_user_app 注释：实测双击即卡死）。
        运行时::启动程序(&串[..=长], 带参)
    }

    fn 重命名(&mut self, 原路径: &str, 新名: &str) -> bool {
        let 源串 = unsafe { &mut *core::ptr::addr_of_mut!(路径缓冲) };
        let 源长 = 写Nul(源串, 原路径);
        let 目串 = unsafe { &mut *core::ptr::addr_of_mut!(参数缓冲) };
        let 字节 = 原路径.as_bytes();
        let 前缀长 = match 字节.iter().rposition(|&b| b == b'/') {
            Some(i) => i + 1,
            None => 0,
        };
        let mut 长 = 前缀长.min(目串.len() - 1);
        目串[..长].copy_from_slice(&字节[..长]);
        for &b in 新名.as_bytes() {
            if 长 + 1 >= 目串.len() {
                break;
            }
            目串[长] = b;
            长 += 1;
        }
        目串[长] = 0;
        运行时::重命名文件(&源串[..=源长], &目串[..=长])
    }

    fn 删除(&mut self, 路径: &str) -> bool {
        /* 回收站是特殊目录：回收站内再删除 = 永久移除（文件 unlink / 目录递归 rmdir）。 */
        if 在回收站内(路径) {
            return 永久删除(路径);
        }
        /* 普通删除 = 移入回收站 /usr/root/.trash（重名自动追加序号，不覆盖旧文件）。 */
        let mut 目录 = [0u8; 路径容量];
        let 目录长 = 写Nul(&mut 目录, 回收目录);
        let _ = 运行时::建目录(&目录[..=目录长]);
        match 回收目标(路径) {
            Some(目标) => 移动路径(路径, 目标.取()),
            None => false,
        }
    }

    fn 复制文件(&mut self, 源: &str, 目标: &str) -> bool {
        let 源串 = unsafe { &mut *core::ptr::addr_of_mut!(路径缓冲) };
        let 源长 = 写Nul(源串, 源);
        let 目串 = unsafe { &mut *core::ptr::addr_of_mut!(参数缓冲) };
        let 目长 = 写Nul(目串, 目标);
        运行时::复制文件(&源串[..=源长], &目串[..=目长])
    }

    fn 文件长度(&mut self, 路径: &str) -> u32 {
        let 串 = unsafe { &mut *core::ptr::addr_of_mut!(路径缓冲) };
        let 长 = 写Nul(串, 路径);
        运行时::文件长度(&串[..=长])
    }

    fn 读文件范围(&mut self, 路径: &str, 偏移: u32, 缓冲: &mut [u8]) -> usize {
        let 串 = unsafe { &mut *core::ptr::addr_of_mut!(路径缓冲) };
        let 长 = 写Nul(串, 路径);
        运行时::读文件范围(&串[..=长], 偏移, 缓冲)
    }

    fn 建目录(&mut self, 路径: &str) -> bool {
        let 串 = unsafe { &mut *core::ptr::addr_of_mut!(路径缓冲) };
        let 长 = 写Nul(串, 路径);
        运行时::建目录(&串[..=长])
    }

    fn 新建文件(&mut self, 路径: &str) -> bool {
        let 串 = unsafe { &mut *core::ptr::addr_of_mut!(路径缓冲) };
        let 长 = 写Nul(串, 路径);
        运行时::写文件(&串[..=长], &[])
    }

    fn 设置音量(&mut self, 音量: u8, 静音: bool) {
        运行时::设键(运行时::键音量, 音量 as u32);
        运行时::设键(运行时::键静音, 静音 as u32);
    }

    fn 设置主题(&mut self, 主题号: u32) {
        运行时::设键(运行时::键主题, 主题号);
    }

    fn 设置亮度(&mut self, 亮度: u8) {
        运行时::设键(运行时::键亮度, 亮度 as u32);
    }

    fn 设置底栏模式(&mut self, 模式: u32) {
        运行时::设键(运行时::键底栏模式, 模式);
    }

    fn 设置自动隐藏底栏(&mut self, 开: u32) {
        运行时::设键(运行时::键自动隐藏底栏, 开);
    }

    fn 设置鼠标指针皮肤(&mut self, 值: u32) {
        运行时::设键(运行时::键鼠标指针皮肤, 值);
    }

    fn 显示模式(&self) -> (u32, u32, u32) {
        (运行时::物理屏宽(), 运行时::物理屏高(), 运行时::界面缩放())
    }

    fn 分辨率档数(&self) -> u32 {
        运行时::分辨率档数()
    }

    fn 分辨率档(&self, i: u32) -> Option<(u32, u32)> {
        运行时::分辨率档(i)
    }

    fn 缩放档数(&self) -> u32 {
        运行时::缩放档数()
    }

    fn 缩放档(&self, i: u32) -> Option<u32> {
        运行时::缩放档(i)
    }

    fn 设置分辨率(&mut self, 宽: u32, 高: u32) -> i32 {
        let rc = 运行时::设分辨率(宽, 高);
        if rc == 0 {
            let _ = 保存显示配置();
        }
        rc
    }

    fn 设置缩放(&mut self, 百分比: u32) -> i32 {
        let rc = 运行时::设界面缩放(百分比);
        if rc == 0 {
            let _ = 保存显示配置();
        }
        rc
    }

    /// 桌面强调色独立存 `<家目录>/aura_color.cfg`（十进制 ARGB），
    /// 与设置 2.0 外观页的 accent 键互不干扰。
    fn 读强调色(&mut self) -> u32 {
        let 路径 = unsafe { &mut *core::ptr::addr_of_mut!(壁纸配置缓冲) };
        let mut 长 = 0usize;
        let 家 = 运行时::家目录();
        unsafe {
            if !家.is_null() {
                while 长 + 1 < 路径.len() && *家.add(长) != 0 {
                    路径[长] = *家.add(长);
                    长 += 1;
                }
            }
            for b in b"/aura_color.cfg\0" {
                if 长 < 路径.len() {
                    路径[长] = *b;
                    长 += 1;
                }
            }
        }
        let mut 缓冲 = [0u8; 24];
        let 读 = 运行时::读文件(&路径[..长], &mut 缓冲);
        if 读 == 0 {
            return 0;
        }
        let mut 值: u32 = 0;
        let mut 有 = false;
        let 长读 = 读.min(缓冲.len());
        let mut i = 0usize;
        while i < 长读 {
            let c = 缓冲[i];
            if c.is_ascii_digit() {
                值 = 值.wrapping_mul(10).wrapping_add((c - b'0') as u32);
                有 = true;
            } else if 有 {
                break;
            }
            i += 1;
        }
        if 有 && 值 != 0 { 值 } else { 0 }
    }

    fn 保存强调色(&mut self, 值: u32) -> bool {
        let 路径 = unsafe { &mut *core::ptr::addr_of_mut!(壁纸配置缓冲) };
        let mut 长 = 0usize;
        let 家 = 运行时::家目录();
        unsafe {
            if !家.is_null() {
                while 长 + 1 < 路径.len() && *家.add(长) != 0 {
                    路径[长] = *家.add(长);
                    长 += 1;
                }
            }
            for b in b"/aura_color.cfg\0" {
                if 长 < 路径.len() {
                    路径[长] = *b;
                    长 += 1;
                }
            }
        }
        let mut 出: aura_graphics_engine_2::文本<24> = aura_graphics_engine_2::文本::空();
        追加数值(&mut 出, 值);
        出.追加_str("\n");
        运行时::写文件(&路径[..长], 出.取().as_bytes())
    }

    fn 设置壁纸(&mut self, 路径文本: &str) -> bool {
        let 路径 = unsafe { &mut *core::ptr::addr_of_mut!(壁纸配置缓冲) };
        let mut 长 = 0usize;
        let 家 = 运行时::家目录();
        unsafe {
            if !家.is_null() {
                while 长 + 1 < 路径.len() && *家.add(长) != 0 {
                    路径[长] = *家.add(长);
                    长 += 1;
                }
            }
            for b in b"/wallpaper.cfg\0" {
                if 长 < 路径.len() {
                    路径[长] = *b;
                    长 += 1;
                }
            }
        }
        运行时::写文件(&路径[..长], 路径文本.as_bytes())
    }

    fn 保存设置(&mut self, 主题号: u32, 音量: u8, 静音: bool, 亮度: u8) -> bool {
        use aura_graphics_engine_2::文本;
        let mut 出: 文本<512> = 文本::空();
        出.追加_str("{\n  \"theme\": ");
        追加数值(&mut 出, 主题号);
        出.追加_str(",\n  \"volume\": ");
        追加数值(&mut 出, 音量 as u32);
        出.追加_str(",\n  \"brightness\": ");
        追加数值(&mut 出, 亮度 as u32);
        出.追加_str(",\n  \"mute\": ");
        追加数值(&mut 出, if 静音 { 1 } else { 0 });
        出.追加_str(",\n  \"dock_mode\": ");
        追加数值(&mut 出, 运行时::取键(运行时::键底栏模式));
        出.追加_str(",\n  \"dock_autohide\": ");
        追加数值(&mut 出, 运行时::取键(运行时::键自动隐藏底栏));
        出.追加_str(",\n  \"cursor_skin\": ");
        追加数值(&mut 出, 运行时::取键(运行时::键鼠标指针皮肤));
        出.追加_str("\n}\n");
        let 路径 = unsafe { &mut *core::ptr::addr_of_mut!(设置路径缓冲) };
        let mut 长 = 0usize;
        let 家 = 运行时::家目录();
        unsafe {
            if !家.is_null() {
                while 长 + 1 < 路径.len() && *家.add(长) != 0 {
                    路径[长] = *家.add(长);
                    长 += 1;
                }
            }
            for b in b"/settings.json\0" {
                if 长 < 路径.len() {
                    路径[长] = *b;
                    长 += 1;
                }
            }
        }
        运行时::写文件(&路径[..长], 出.取().as_bytes())
    }

    fn 设置(&self, 键: u32) -> u32 {
        运行时::取键(键)
    }

    fn 壁纸版本(&self) -> u32 {
        运行时::壁纸版本()
    }

    /// 设置应用把选中的壁纸写进 `<家目录>/wallpaper.cfg`；桌面读这个文件。
    fn 读壁纸配置(&mut self, 出: &mut [u8]) -> usize {
        let 路径 = unsafe { &mut *core::ptr::addr_of_mut!(壁纸配置缓冲) };
        let 家 = 运行时::家目录();
        let mut 长 = 0usize;
        unsafe {
            if !家.is_null() {
                while 长 + 1 < 路径.len() && *家.add(长) != 0 {
                    路径[长] = *家.add(长);
                    长 += 1;
                }
            }
            for b in b"/wallpaper.cfg\0" {
                if 长 < 路径.len() {
                    路径[长] = *b;
                    长 += 1;
                }
            }
        }
        let 数据 = unsafe { &mut *core::ptr::addr_of_mut!(文件缓冲区) };
        let 读 = 运行时::读文件(&路径[..长], 数据);
        if 读 == 0 {
            return 0;
        }
        let n = 读.min(出.len()).min(数据.len());
        出[..n].copy_from_slice(&数据[..n]);
        n
    }

    fn 关机(&mut self) {
        运行时::关机();
    }

    fn 重启(&mut self) {
        运行时::重启();
    }

    fn 记录(&mut self, 文本: &str) {
        let 串 = unsafe { &mut *core::ptr::addr_of_mut!(日志缓冲) };
        写Nul(串, 文本);
        运行时::日志(b"[aura2] %s\n\0".as_ptr(), &[串.as_ptr() as u64]);
    }

    fn 内存统计(&self) -> (u64, u64) {
        extern "C" {
            fn mem_get_total_bytes() -> u64;
            fn mem_get_free_bytes() -> u64;
        }
        unsafe { (mem_get_total_bytes(), mem_get_free_bytes()) }
    }

    fn 枚举任务(&mut self, 回调: &mut dyn FnMut(u32, &str, u64, u8)) {
        unsafe {
            let 量 = sched_enum_tasks(
                core::ptr::addr_of_mut!(采样任务表) as *mut 采样任务,
                48,
            );
            let 量 = 量.clamp(0, 48) as usize;
            for i in 0..量 {
                let 项 = &采样任务表[i];
                let mut 长 = 0usize;
                while 长 < 项.name.len() && 项.name[长] != 0 {
                    长 += 1;
                }
                let 名 = core::str::from_utf8(&项.name[..长]).unwrap_or("?");
                回调(项.tid, 名, 项.cpu_time, 项.state.clamp(0, 4) as u8);
            }
        }
    }

    fn 结束任务(&mut self, tid: u32) -> bool {
        unsafe { sched_del_task(tid) == 0 }
    }
}

// ============================================================================
// 入口
// ============================================================================

/// 把桌面事件处理完返回的动作落到宿主上。
///
/// 每一步都有失败分支并写日志 —— 动作绝不再被丢弃。
fn 派发动作(
    桌面: &mut 桌面,
    宿主: &mut dyn 宿主接口,
    窗口: &mut 窗口层类型,
    屏: 尺寸,
    输入: &事件,
) {
    match 桌面.事件(宿主, 输入) {
        动作::无 => {}
        动作::启动 { 路径, 参数 } => {
            let 路径串 = 路径.取();
            // 同一个应用已在运行：还原/置顶，不重复起第二个任务。
            if 窗口.按路径还原(路径串) {
                桌面.标外窗置前(true);
                return;
            }
            let 名 = match 路径串.rfind('/') {
                Some(i) => &路径串[i + 1..],
                None => 路径串,
            };
            let 名 = 名.strip_suffix(".aua").unwrap_or(名);
            let 号 = match 窗口.创建(路径串, 名, 屏) {
                Some(n) => n,
                None => {
                    宿主.记录("桌面：窗口创建失败(表满或内存不足)");
                    return;
                }
            };
            let 一个 = [参数.取()];
            let 参: &[&str] = if 参数.为空() { &[] as &[&str] } else { &一个 };
            if 宿主.启动(路径串, 参) != 0 {
                宿主.记录("桌面：应用启动失败");
                桌面.推通知("应用启动失败");
                窗口.移除末(号);
            } else {
                桌面.推通知(名);
                桌面.标忙碌(宿主.毫秒().wrapping_add(1500));
                桌面.标外窗置前(true);
            }
        }
        动作::重命名 { 路径, 新名 } => {
            if 宿主.重命名(路径.取(), 新名.取()) {
                桌面.刷新(宿主);
            } else {
                宿主.记录("桌面：重命名失败");
            }
        }
        动作::删除 { 路径 } => {
            if 宿主.删除(路径.取()) {
                桌面.刷新(宿主);
            } else {
                宿主.记录("桌面：删除失败");
            }
        }
        动作::复制文件 { 源, 目标 } => {
            if 宿主.复制文件(源.取(), 目标.取()) {
                桌面.刷新(宿主);
            } else {
                宿主.记录("桌面：粘贴失败");
            }
        }
        动作::新建文件夹 { 路径 } => {
            if 宿主.建目录(路径.取()) {
                桌面.刷新(宿主);
            } else {
                宿主.记录("桌面：新建文件夹失败");
            }
        }
        动作::新建文件 { 路径 } => {
            if 宿主.新建文件(路径.取()) {
                桌面.刷新(宿主);
            } else {
                宿主.记录("桌面：新建文本失败");
            }
        }
        动作::刷新 => 桌面.刷新(宿主),
        // 无会话模型：注销 = 退出桌面进程，由内核回收任务。
        动作::注销 => {
            宿主.记录("桌面：注销，退出桌面进程");
            运行时::退出(0);
        }
        动作::关机 => 宿主.关机(),
        动作::重启 => 宿主.重启(),
        动作::切换窗口 { 号 } => {
            窗口.切换(号);
            if 窗口.焦点() == 号 {
                桌面.标外窗置前(true);
            }
        }
        动作::关闭窗口 { 号 } => {
            窗口.请求关闭(号);
            桌面.推通知("已请求关闭窗口");
        }
        动作::内置应用 { 码 } => 桌面.打开内置(宿主, 码),
        动作::安装包 { 路径, 目录 } => {
            let 路 = 路径.取();
            let 成 = 安装应用包(路, 目录.取());
            if 成 {
                桌面.推通知("安装完成");
            } else {
                桌面.推通知("安装失败");
            }
            /* 向导切到结果页：显示“安装完成”，只留“完成”按钮关窗。 */
            桌面.安装结束(成);
            桌面.刷新(宿主);
        }
        动作::打开文件目录 { 路径 } => {
            桌面.打开文件管理器目录(宿主, 路径.取());
        }
    }
}

/// 输入唯一入口：窗口优先（标题栏/拖动/焦点窗口内容），否则交给桌面。
fn 送事件(
    桌面: &mut 桌面,
    宿主: &mut dyn 宿主接口,
    窗口: &mut 窗口层类型,
    屏: 尺寸,
    e: &事件,
) {
    // 锁屏/登录画面期间所有输入只给桌面（登录按钮/Enter），不落到应用窗口与标题栏。
    if 桌面.已锁屏() {
        派发动作(桌面, 宿主, 窗口, 屏, e);
        return;
    }
    // 桌面内输入框（搜索面板/搜索框/重命名/改名弹框等）打字时键盘必须先给桌面：否则焦点窗口会把它吞掉。
    if matches!(*e, 事件::键盘 { .. }) && 桌面.捕获键盘() {
        派发动作(桌面, 宿主, 窗口, 屏, e);
        return;
    }
/// 鼠标移动必须始终交给桌面更新光标。窗口层"命中窗口"时返回 false
    // （事件已被窗口消费），若因此不给桌面，指针就会卡在窗口边缘进不去。
    let 移动 = matches!(*e, 事件::移动(_));
    let 位置 = match *e {
        事件::移动(p)
        | 事件::按下 { 位置: p, .. }
        | 事件::抬起 { 位置: p, .. }
        | 事件::滚轮 { 位置: p, .. } => Some(p),
        _ => None,
    };
    // 桌面内置窗口/系统弹层位于外部窗口之上时，该点输入只给桌面，外部窗口不得穿透。
    let 覆 = !窗口.交互中() && 位置.is_some_and(|p| 桌面.拦截外部输入(p));
    if 覆 && matches!(*e, 事件::按下 { .. }) {
        窗口.失焦();
    }
    let 处理 = if 覆 { true } else { 窗口.处理输入(e, 屏) };
    if !覆 && !处理 && matches!(*e, 事件::按下 { .. }) {
        // 外部窗口被点中并置顶：提到内置窗口层之上。
        桌面.标外窗置前(true);
    }
    if let Some(p) = 位置 {
        // 桌面层覆盖处不采用窗口层光标；其余由窗口层决定标题栏/边缘/标题键形状。
        桌面.标窗口光标(if 覆 { None } else { 窗口.光标形状(p) });
    }
    if 处理 || 移动 {
        派发动作(桌面, 宿主, 窗口, 屏, e);
    }
}

#[no_mangle]
pub extern "C" fn main(_argc: i32, _argv: *const *const u8) -> i32 {
    // 启动时应用上次保存的显示配置（分辨率 + 界面缩放）。
    let (存分辨率, 存缩放) = 读显示配置();
    let _ = 运行时::设界面缩放(存缩放);
    if let Some((w, h)) = 存分辨率 {
        let (cw, ch) = 运行时::当前物理尺寸();
        if (w, h) != (cw, ch) {
            let _ = 运行时::设分辨率(w, h);
        }
    }
    let mut 物理画布 = match 运行时::打开屏幕() {
        Some(c) => c,
        None => return 1,
    };
    let mut 逻辑画布: Option<屏幕画布> = None;
    let mut 已同步代数 = 运行时::屏幕代数();
    同步显示(&mut 逻辑画布, &mut 物理画布, &mut 已同步代数);
    let mut 宿主 = 内核宿主;
    let mut 桌面 = 桌面::新建(&mut 宿主);
    let mut 窗口 = 窗口层类型::新建();
    let mut 输入 = 输入::新建();
    let mut 帧钟 = 运行时::帧钟::新建(16);
    // 最后一次有效位移的时刻（μs）：用于 100ms 软脏推迟窗口。
    let mut 最近移动 = 0u64;
    // 首帧桌面画出来之前不碰光标：那时帧缓冲还是内核控制台的内容。
    let mut 已首绘 = false;
    // 左键双击配对（位置 + 毫秒），桌面图标与窗口客户区共用同一份判定。
    let mut 上次按下: Option<(点, u32)> = None;
    let mut 已通知 = false;
    let mut 上次屏 = 尺寸::新(运行时::屏宽(), 运行时::屏高());

    loop {
        同步显示(&mut 逻辑画布, &mut 物理画布, &mut 已同步代数);
        let 屏 = 尺寸::新(运行时::屏宽(), 运行时::屏高());
        if 屏 != 上次屏 {
            上次屏 = 屏;
            窗口.适配屏幕(屏);
        }
        let 帧 = 帧钟.到点();
        // 有窗口时把应用任务泵起来。两种宿主模式都要照顾：
        //   · 桌面是调度任务 → sched_yield 有效；
        //   · 终端 gui 单核进桌面 → 桌面在 BSP 主线(cpu->current==NULL)，
        //     sched_task_yield 直接 return、时钟中断也不派发任务，只有
        //     kapi_msleep 里的 sched_run() 能让窗口应用真正跑起来。
        // 少了后者，应用任务永不 claim 窗口槽，客户区就是一片黑。
        if 窗口.用量() > 0 {
            运行时::让出();
            运行时::泵调度(2);
        }
        let 结果 = 输入.每圈(帧);
        // 界面缩放后鼠标物理坐标映射到逻辑画布坐标；100% 时比例恒为 1。
        let 物理宽 = 运行时::物理屏宽().max(1);
        let 物理高 = 运行时::物理屏高().max(1);
        let 逻辑宽 = 运行时::屏宽().max(1);
        let 逻辑高 = 运行时::屏高().max(1);
        let 位置逻辑 = 点::新(
            (((结果.位置.x as i64) * (逻辑宽 as i64)) / (物理宽 as i64))
                .clamp(0, 逻辑宽 as i64 - 1) as i32,
            (((结果.位置.y as i64) * (逻辑高 as i64)) / (物理高 as i64))
                .clamp(0, 逻辑高 as i64 - 1) as i32,
        );

        if 结果.移动 {
            送事件(&mut 桌面, &mut 宿主, &mut 窗口, 屏, &事件::移动(位置逻辑));
            最近移动 = 运行时::微秒();
        }
        if let Some(c) = 结果.字符 {
            送事件(
                &mut 桌面,
                &mut 宿主,
                &mut 窗口,
                屏,
                &事件::键盘 {
                    码: c as u32,
                    按下: true,
                    修饰: 修饰键::无,
                    重复: false,
                },
            );
        }

        if 结果.滚轮 != 0 {
            送事件(
                &mut 桌面,
                &mut 宿主,
                &mut 窗口,
                屏,
                &事件::滚轮 {
                    位置: 位置逻辑,
                    增量: 结果.滚轮,
                    修饰: 修饰键::无,
                },
            );
        }

        if !帧 {
            // 非帧轮次只落光标（内部已就位直接返回）；内容仍按原帧钟画。
            if 已首绘 {
                let _ = 桌面.光标增量(取画布(&mut 逻辑画布, &mut 物理画布));
                // 光标也是后备缓冲的一层；移动后同样要等整帧完成再提交到 LFB。
                呈现画面(&mut 逻辑画布, &mut 物理画布);
            }
            continue;
        }

        // ---- 鼠标按键（帧边界 + 去抖，判定在 运行时::输入 内）----
        for (位, 语义) in [(1u8, 按键::左), (2, 按键::右), (4, 按键::中)] {
            if 结果.按下位 & 位 != 0 {
                let 现在 = (运行时::微秒() / 1000) as u32;
                let 双击 = matches!(
                    上次按下,
                    Some((q, t)) if 现在.wrapping_sub(t) < 400
                        && (q.x - 位置逻辑.x).abs() < 8
                        && (q.y - 位置逻辑.y).abs() < 8
                );
                if 位 == 1 {
                    上次按下 = if 双击 {
                        None
                    } else {
                        Some((位置逻辑, 现在))
                    };
                }
                送事件(
                    &mut 桌面,
                    &mut 宿主,
                    &mut 窗口,
                    屏,
                    &事件::按下 {
                        位置: 位置逻辑,
                        键: 语义,
                        双击,
                        修饰: 修饰键::无,
                    },
                );
            }
            if 结果.抬起位 & 位 != 0 {
                送事件(
                    &mut 桌面,
                    &mut 宿主,
                    &mut 窗口,
                    屏,
                    &事件::抬起 {
                        位置: 位置逻辑,
                        键: 语义,
                        修饰: 修饰键::无,
                    },
                );
            }
        }

        // ---- 一帧 ----
        // 内置层已激活：清掉外部窗口焦点，避免键盘仍落到被压在下面的应用。
        if 桌面.取待清外部焦点() {
            窗口.失焦();
        }
        桌面.更新(&mut 宿主);
        // 本次事件里可能刚改过分辨率/缩放：绘制前先把画布与窗口几何跟上。
        同步显示(&mut 逻辑画布, &mut 物理画布, &mut 已同步代数);
        let 新屏 = 尺寸::新(运行时::屏宽(), 运行时::屏高());
        if 新屏 != 上次屏 {
            上次屏 = 新屏;
            窗口.适配屏幕(新屏);
        }
        窗口.清理已退出();
        // 把窗口层的运行中窗口同步给桌面任务栏（内容没变时桌面自己不标脏）。
        let mut 表 = [运行窗口项::空(); 运行窗口最多];
        let 数 = 窗口.用量().min(运行窗口最多);
        for i in 0..数 {
            if let Some((号, 标题, 最小, 聚焦)) = 窗口.摘要(i) {
                表[i].号 = 号;
                表[i].标题.设(标题);
                表[i].最小化 = 最小;
                表[i].聚焦 = 聚焦;
            }
        }
        桌面.设运行窗口(&表, 数);
        // X11 damage → compositor 的入口：客户端只标自己的离屏缓冲，窗口层
        // 在这里把“内容变化”翻译成内容盒脏区，把几何/焦点/Z 序变化翻译成
        // 整屏合成请求。没有新 damage 时，有窗口的静止帧也不再整屏重绘。
        if !桌面.已锁屏() && 窗口.收集脏区(&mut 桌面.引擎) {
            桌面.状态.标立即区域脏();
        }
        if !已通知 {
            已通知 = true;
            桌面.推通知("AuraOS 2.0 桌面已就绪");
        }
        // 鼠标仍在动、或刚停不足 100ms：悬停/时钟这类软脏推迟，只走光标，
        // 停稳后的下一帧再补一次整帧。
        let 可延后 = 桌面.仅软脏() && 运行时::微秒().wrapping_sub(最近移动) < 100_000;
        if 桌面.需要重绘() && !可延后 {
            if 窗口.用量() > 0 {
                // 顺序必须是「桌面层 → 图标 → 窗口合成 → 光标盖章」。
                // 桌面.绘制含 会把引擎脏区的包围盒设为即时层的 clip，
                // 只有真正损伤的区域会被窗口层重放。
                桌面.绘制含(取画布(&mut 逻辑画布, &mut 物理画布), &mut |c| 窗口.合成(c));
            } else {
                桌面.绘制(取画布(&mut 逻辑画布, &mut 物理画布));
            }
            呈现画面(&mut 逻辑画布, &mut 物理画布);
        } else if !桌面.光标增量(取画布(&mut 逻辑画布, &mut 物理画布)) {
            // 后端不支持备份光标时整帧重画一次，保证指针跟手。
            if 窗口.用量() > 0 {
                桌面.绘制含(取画布(&mut 逻辑画布, &mut 物理画布), &mut |c| 窗口.合成(c));
            } else {
                桌面.绘制(取画布(&mut 逻辑画布, &mut 物理画布));
            }
            呈现画面(&mut 逻辑画布, &mut 物理画布);
        } else {
            呈现画面(&mut 逻辑画布, &mut 物理画布);
        }
        已首绘 = true;
    }
}
