//! Aura 图形引擎 2.0 共享服务库 —— 独立打包为
//! `run/aura系统服务/Aura图形引擎2.0/Aura图形引擎2.0.aua`，内核引导期装载为共享服务窗，
//! 默认桌面与 Material 桌面加载期直接绑定 `aura_gfx_*` 符号。
//!
//! 这里承载两套桌面共用的像素光栅实现（液态玻璃材质、实色/半透明矩形填充），
//! 桌面 .aua 不再各自包含这些实现与约 560KB 的模糊静态缓冲。
//!
//! 约束：零系统调用、零堆分配；所有目标帧缓冲由调用方传入，直接在调用方
//! 线性 ARGB 缓冲上原地绘制。

#![no_std]
#![allow(non_snake_case)]

use aura_graphics_engine_2::图形结构::矩形;
use aura_graphics_engine_2::图形渲染::画布;
use aura_graphics_engine_2::图形样式::颜色;

#[path = "液态玻璃.rs"]
mod 液态玻璃;

#[panic_handler]
fn 恐慌(_: &core::panic::PanicInfo) -> ! {
    loop {}
}

// 共享服务必须自包含（elf_relocate_shared 不绑内核符号）：core 生成的
// memcpy/memcmp/memset/bcmp 由这里就地提供，不依赖外部 libc。
//
// 这里必须用 volatile 逐字节实现：若用 core::ptr::copy_nonoverlapping /
// copy / write_bytes，LLVM 会把它们重新识别并降级成对 memcpy / memmove /
// memset 的调用；由于本函数自身就叫这个名字，尾调用优化后会变成
// `movabs $self,%rax; jmp *%rax` 的无限自跳（原生桌面首帧清 48KB 列和时
// 正是卡死在 memset 自跳上，CPU 100% 且无异常）。volatile 访问不会被
// 合并成库调用，保证函数体是真实实现。
#[no_mangle]
pub unsafe extern "C" fn memcpy(目: *mut core::ffi::c_void, 源: *const core::ffi::c_void, 长: usize) -> *mut core::ffi::c_void {
    let d = 目 as *mut u8;
    let s = 源 as *const u8;
    let mut i = 0;
    while i < 长 {
        core::ptr::write_volatile(d.add(i), core::ptr::read_volatile(s.add(i)));
        i += 1;
    }
    目
}
#[no_mangle]
pub unsafe extern "C" fn memmove(目: *mut core::ffi::c_void, 源: *const core::ffi::c_void, 长: usize) -> *mut core::ffi::c_void {
    let d = 目 as *mut u8;
    let s = 源 as *const u8;
    if (d as usize) <= (s as usize) {
        let mut i = 0;
        while i < 长 {
            core::ptr::write_volatile(d.add(i), core::ptr::read_volatile(s.add(i)));
            i += 1;
        }
    } else {
        let mut i = 长;
        while i > 0 {
            i -= 1;
            core::ptr::write_volatile(d.add(i), core::ptr::read_volatile(s.add(i)));
        }
    }
    目
}
#[no_mangle]
pub unsafe extern "C" fn memset(目: *mut core::ffi::c_void, 值: i32, 长: usize) -> *mut core::ffi::c_void {
    let d = 目 as *mut u8;
    let v = 值 as u8;
    let mut i = 0;
    while i < 长 {
        core::ptr::write_volatile(d.add(i), v);
        i += 1;
    }
    目
}
#[no_mangle]
pub unsafe extern "C" fn memcmp(甲: *const core::ffi::c_void, 乙: *const core::ffi::c_void, 长: usize) -> i32 {
    let a = 甲 as *const u8;
    let b = 乙 as *const u8;
    let mut i = 0;
    while i < 长 {
        let x = core::ptr::read_volatile(a.add(i));
        let y = core::ptr::read_volatile(b.add(i));
        if x != y {
            return x as i32 - y as i32;
        }
        i += 1;
    }
    0
}
#[no_mangle]
pub unsafe extern "C" fn bcmp(甲: *const core::ffi::c_void, 乙: *const core::ffi::c_void, 长: usize) -> i32 {
    memcmp(甲, 乙, 长)
}

/// 版本字符串：仅用于诊断与加载确认。
#[no_mangle]
pub extern "C" fn aura_gfx_version() -> *const u8 {
    "Aura 图形引擎 2.0 共享服务\0".as_ptr()
}

/// 线性 ARGB 帧缓冲上的最小画布（支持跨距），只实现液态玻璃所需能力。
struct 原始画布<'a> {
    像素: &'a mut [u32],
    宽: u32,
    高: u32,
    跨距: u32,
    裁剪x0: i32,
    裁剪y0: i32,
    裁剪x1: i32,
    裁剪y1: i32,
}

impl 原始画布<'_> {
    #[inline]
    fn 下标(&self, x: i32, y: i32) -> Option<usize> {
        if x < 0 || y < 0 || x >= self.宽 as i32 || y >= self.高 as i32 {
            return None;
        }
        Some(y as usize * self.跨距 as usize + x as usize)
    }
}

impl 画布 for 原始画布<'_> {
    fn 宽(&self) -> u32 {
        self.宽
    }
    fn 高(&self) -> u32 {
        self.高
    }

    fn 填像素(&mut self, x: i32, y: i32, 色: 颜色) {
        self.填像素原样(x, y, 色);
    }

    fn 填像素原样(&mut self, x: i32, y: i32, 色: 颜色) {
        /* 共享玻璃服务绕过上层画布直接写帧缓冲，必须自己遵守调用方的
           单矩形裁剪。否则局部重绘时会把整块玻璃写到裁剪区外，覆盖掉
           相邻面板（例如搜索悬停时把整条 Dock 重画成旧像素上的叠层）。 */
        if x < self.裁剪x0 || y < self.裁剪y0 || x >= self.裁剪x1 || y >= self.裁剪y1 {
            return;
        }
        if let Some(i) = self.下标(x, y) {
            self.像素[i] = 色.到ARGB();
        }
    }

    fn 读像素(&self, x: i32, y: i32) -> Option<颜色> {
        self.下标(x, y).map(|i| 颜色::从ARGB(self.像素[i]))
    }

    /// 整行直读：帧缓冲连续且带跨距，一次边界检查加一条拷贝即可。
    /// 液态玻璃的横糊每行要读 w 个像素，走这里省掉 w 次下标检查。
    fn 读行(&self, x: i32, y: i32, 出: &mut [u32]) -> bool {
        let n = 出.len();
        if n == 0 {
            return true;
        }
        if y < 0 || y >= self.高 as i32 {
            return false;
        }
        let 尾 = x as i64 + n as i64;
        if x < 0 || 尾 > self.宽 as i64 {
            return false;
        }
        let 起 = y as usize * self.跨距 as usize + x as usize;
        let Some(源) = self.像素.get(起..起 + n) else {
            return false;
        };
        出.copy_from_slice(源);
        true
    }

    fn 拷贝(&mut self, 目标: 矩形, 源: &[u32], 源跨距: u32) {
        let 宽 = 目标.宽 as usize;
        let 高 = 目标.高 as usize;
        let 跨 = 源跨距 as usize;
        if 跨 < 宽 || 源.len() < 跨 * 高 {
            return;
        }
        for y in 0..高 {
            let 行y = 目标.y + y as i32;
            if 行y < 0 || 行y >= self.高 as i32 {
                continue;
            }
            for x in 0..宽 {
                let 列x = 目标.x + x as i32;
                if 列x < 0 || 列x >= self.宽 as i32 {
                    continue;
                }
                self.像素[行y as usize * self.跨距 as usize + 列x as usize] = 源[y * 跨 + x];
            }
        }
    }
}

/// 参数合法性检查：返回帧缓冲线性像素容量（跨距 × 高）。
fn 校验缓冲(基址: *mut u32, 宽: u32, 高: u32, 跨距: u32) -> Option<usize> {
    if 基址.is_null() || 宽 == 0 || 高 == 0 || 跨距 < 宽 {
        return None;
    }
    let 总 = (跨距 as usize).checked_mul(高 as usize)?;
    if 总 > 16 * 1024 * 1024 {
        return None;
    }
    Some(总)
}

/// 在调用方帧缓冲上原地画实色/半透明矩形（source-over，帧缓冲 A 恒为 0xFF）。
/// 返回 0 成功，-1 参数非法。
#[no_mangle]
pub extern "C" fn aura_gfx_fill_rect(
    基址: *mut u32,
    宽: u32,
    高: u32,
    跨距: u32,
    x: i32,
    y: i32,
    w: u32,
    h: u32,
    argb: u32,
) -> i32 {
    let 总 = match 校验缓冲(基址, 宽, 高, 跨距) {
        Some(n) => n,
        None => return -1,
    };
    let a = (argb >> 24) & 0xFF;
    if a == 0 || w == 0 || h == 0 {
        return 0;
    }
    let x0 = x.max(0);
    let y0 = y.max(0);
    let x1 = ((x as i64) + (w as i64)).min(宽 as i64) as i32;
    let y1 = ((y as i64) + (h as i64)).min(高 as i64) as i32;
    if x1 <= x0 || y1 <= y0 {
        return 0;
    }
    let 像 = unsafe { core::slice::from_raw_parts_mut(基址, 总) };
    let 行宽 = (x1 - x0) as usize;
    let mut 行 = y0;
    while 行 < y1 {
        let 起 = 行 as usize * 跨距 as usize + x0 as usize;
        if a == 0xFF {
            let 值 = 0xFF00_0000 | (argb & 0x00FF_FFFF);
            let 双 = 值 as u64 | ((值 as u64) << 32);
            let mut i = 0;
            while i + 2 <= 行宽 {
                unsafe { core::ptr::write_unaligned(像.as_mut_ptr().add(起 + i) as *mut u64, 双) };
                i += 2;
            }
            if i < 行宽 {
                像[起 + i] = 值;
            }
        } else {
            let 反 = 255 - a;
            let r = (argb >> 16) & 0xFF;
            let g = (argb >> 8) & 0xFF;
            let b = argb & 0xFF;
            let mut i = 0;
            while i < 行宽 {
                let 旧 = 像[起 + i];
                let nr = (r * a + ((旧 >> 16) & 0xFF) * 反) / 255;
                let ng = (g * a + ((旧 >> 8) & 0xFF) * 反) / 255;
                let nb = (b * a + (旧 & 0xFF) * 反) / 255;
                像[起 + i] = 0xFF00_0000 | (nr << 16) | (ng << 8) | nb;
                i += 1;
            }
        }
        行 += 1;
    }
    0
}

/// 在调用方帧缓冲上原地画液态玻璃面板（含柔焦透射、折射、圆角抗锯齿与投影）。
/// 返回 0 成功，-1 参数非法。
#[no_mangle]
pub extern "C" fn aura_gfx_liquid_glass(
    基址: *mut u32,
    宽: u32,
    高: u32,
    跨距: u32,
    盒x: i32,
    盒y: i32,
    盒宽: u32,
    盒高: u32,
    圆角: u32,
    深色: u32,
    裁剪x0: i32,
    裁剪y0: i32,
    裁剪x1: i32,
    裁剪y1: i32,
) -> i32 {
    let 总 = match 校验缓冲(基址, 宽, 高, 跨距) {
        Some(n) => n,
        None => return -1,
    };
    if 盒宽 == 0 || 盒高 == 0 {
        return 0;
    }
    let 裁剪x0 = 裁剪x0.max(0);
    let 裁剪y0 = 裁剪y0.max(0);
    let 裁剪x1 = 裁剪x1.min(宽 as i32);
    let 裁剪y1 = 裁剪y1.min(高 as i32);
    if 裁剪x1 <= 裁剪x0 || 裁剪y1 <= 裁剪y0 {
        return 0;
    }
    let 像 = unsafe { core::slice::from_raw_parts_mut(基址, 总) };
    let mut 画布 = 原始画布 {
        像素: 像, 宽, 高, 跨距,
        裁剪x0, 裁剪y0, 裁剪x1, 裁剪y1,
    };
    液态玻璃::画液态玻璃(&mut 画布, 矩形::新(盒x, 盒y, 盒宽, 盒高), 圆角, 深色 != 0);
    0
}
