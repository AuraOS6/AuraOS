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
use aura_graphics_engine_2::图形渲染::光栅::光栅器;
use aura_graphics_engine_2::图形渲染::缩放::轴抽头;
use aura_graphics_engine_2::图形样式::颜色;

#[path = "液态玻璃.rs"]
mod 液态玻璃;
// 其他材质与效果：各自独立成 .rs，与液态玻璃平级放在本目录。
#[path = "工具.rs"]
mod 工具;
#[path = "阴影.rs"]
mod 阴影;
#[path = "亚克力.rs"]
mod 亚克力;
#[path = "渐变.rs"]
mod 渐变;
#[path = "滤镜.rs"]
mod 滤镜;
#[path = "混合.rs"]
mod 混合;
#[path = "形状.rs"]
mod 形状;
#[path = "变换.rs"]
mod 变换;

#[panic_handler]
fn 恐慌(_: &core::panic::PanicInfo) -> ! {
    loop {}
}

// 全应用共享窗口区（5156 字节 = 魔数 u32 + 8 个 644 字节窗口槽）。
// 放在共享服务库的 .bss：内核装载本服务后，把这个服务窗以 PT_KEEP_SHARED 映射进
// 每个应用（含 C 应用）的私有页表，全部指向同一物理页；符号名以 aura_ 开头，
// 由 服务共享.c 收集，加载器对未定义引用按名直接绑定到该地址。
// 这样窗口槽表不再依赖 kmalloc 低区地址（那些页可能落在别的应用私有页表被
// 窄化摘除的动态区区间里，导致访问即 #PF）。
#[no_mangle]
pub static mut aura_win_share_region: [u32; 1289] = [0; 1289];

// 全应用共享窗口像素池（8MB）：窗口像素缓冲从这里分配（共享窗口.rs 的池分配器），
// 槽里的 像素 存池内地址。与槽表同在一个共享服务库里，所以应用写像素、桌面合成器
// 读像素看到的是同一块物理内存；不能再用 kmalloc 低区地址 —— 那些地址可能落在
// 某个应用私有页表被窄化摘除的动态区区间里，别的进程一访问就 #PF。
// 池内布局：[0..16) 池控制头（魔数 + 空闲链头），其后为 16 字节块头的分配块。
#[no_mangle]
pub static mut aura_win_pixel_pool: [u32; 2 * 1024 * 1024] = [0; 2 * 1024 * 1024];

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

    fn 填矩形(&mut self, 盒: 矩形, 色: 颜色) {
        let argb = 色.到ARGB();
        if 盒.空() || (argb >> 24) == 0 {
            return;
        }
        let x0 = 盒.x.max(self.裁剪x0).max(0);
        let y0 = 盒.y.max(self.裁剪y0).max(0);
        let x1 = ((盒.x as i64 + 盒.宽 as i64).min(self.裁剪x1 as i64)).min(self.宽 as i64) as i32;
        let y1 = ((盒.y as i64 + 盒.高 as i64).min(self.裁剪y1 as i64)).min(self.高 as i64) as i32;
        if x1 <= x0 || y1 <= y0 {
            return;
        }
        // 与运行时真实画布一致：实色矩形是 source-over 混合，不是原样覆盖。
        unsafe {
            实色矩形(self.像素.as_mut_ptr(), self.跨距 as usize, x0, y0, x1, y1, argb);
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

// ============================================================================
// 共享绘制原语（抗锯齿圆角 / 文本 / 位图 / 毛玻璃）
// ----------------------------------------------------------------------------
// 应用与两套桌面不再各自静态链接光栅器与字形栅格化实现：运行时屏幕画布的
// 绘制方法全部转到这里，同一份代码在共享服务窗里被所有进程按绝对地址调用。
//
// 约束延续上面的服务约定：
//   · 零堆分配、零系统调用；目标帧缓冲与所有输入数据由调用方传入；
//   · 服务自身不持任何跨调用可变状态：光栅器的覆盖率/交点缓冲放在调用方
//     提供的草稿区（`aura_gfx_raster_scratch_bytes()` 字节，按 16 字节对齐），
//     字模数据通过调用方传入的回调函数指针向内核只读字库查询。
// ============================================================================

/// 帧缓冲描述 + 本次调用允许写入的裁剪矩形（已夹到屏幕范围内）。
struct 帧参数 {
    基址: *mut u32,
    宽: u32,
    高: u32,
    跨距: u32,
    裁剪x0: i32,
    裁剪y0: i32,
    裁剪x1: i32,
    裁剪y1: i32,
}

impl 帧参数 {
    fn 新建(
        基址: *mut u32,
        宽: u32,
        高: u32,
        跨距: u32,
        裁剪x0: i32,
        裁剪y0: i32,
        裁剪x1: i32,
        裁剪y1: i32,
    ) -> Option<Self> {
        校验缓冲(基址, 宽, 高, 跨距)?;
        let x0 = 裁剪x0.max(0).min(宽 as i32);
        let y0 = 裁剪y0.max(0).min(高 as i32);
        let x1 = 裁剪x1.max(0).min(宽 as i32);
        let y1 = 裁剪y1.max(0).min(高 as i32);
        Some(Self {
            基址, 宽, 高, 跨距,
            裁剪x0: x0, 裁剪y0: y0, 裁剪x1: x1, 裁剪y1: y1,
        })
    }

    #[inline]
    fn 空裁剪(&self) -> bool {
        self.裁剪x1 <= self.裁剪x0 || self.裁剪y1 <= self.裁剪y0
    }

    #[inline]
    fn 取像素(&self, x: i32, y: i32) -> u32 {
        if x < 0 || y < 0 || x >= self.宽 as i32 || y >= self.高 as i32 {
            return 0;
        }
        unsafe { *self.基址.add(y as usize * self.跨距 as usize + x as usize) }
    }

    /// 按裁剪 + 屏幕范围裁好的矩形内做 source-over 实色填充。
    fn 填纯色(&self, x: i32, y: i32, w: u32, h: u32, argb: u32) {
        let Some((x0, y0, x1, y1)) = 裁剪矩形(
            x, y, w, h,
            self.裁剪x0, self.裁剪y0, self.裁剪x1, self.裁剪y1,
            self.宽, self.高,
        ) else {
            return;
        };
        unsafe { 实色矩形(self.基址, self.跨距 as usize, x0, y0, x1, y1, argb); }
    }
}

/// 把 (x,y,w,h) 与 裁剪矩形+屏幕 求交；空则返回 None。
#[inline]
fn 裁剪矩形(
    x: i32, y: i32, w: u32, h: u32,
    裁剪x0: i32, 裁剪y0: i32, 裁剪x1: i32, 裁剪y1: i32,
    屏宽: u32, 屏高: u32,
) -> Option<(i32, i32, i32, i32)> {
    if w == 0 || h == 0 {
        return None;
    }
    let x0 = x.max(裁剪x0).max(0);
    let y0 = y.max(裁剪y0).max(0);
    let x1 = (x as i64 + w as i64).min(裁剪x1 as i64).min(屏宽 as i64) as i32;
    let y1 = (y as i64 + h as i64).min(裁剪y1 as i64).min(屏高 as i64) as i32;
    if x1 <= x0 || y1 <= y0 {
        None
    } else {
        Some((x0, y0, x1, y1))
    }
}

/// 帧缓冲上的 source-over 实色矩形（目标帧缓冲 alpha 视为不透明）。
/// 调用方负责先把 [x0,x1)×[y0,y1) 夹到屏幕与裁剪范围内。
#[inline]
unsafe fn 实色矩形(
    基址: *mut u32, 跨距: usize,
    x0: i32, y0: i32, x1: i32, y1: i32, argb: u32,
) {
    let a = (argb >> 24) & 0xFF;
    if a == 0 || x1 <= x0 || y1 <= y0 {
        return;
    }
    let 行宽 = (x1 - x0) as usize;
    let mut 行 = y0;
    while 行 < y1 {
        let 起 = 行 as usize * 跨距 + x0 as usize;
        let p = unsafe { 基址.add(起) };
        if a == 0xFF {
            let 值 = 0xFF00_0000 | (argb & 0x00FF_FFFF);
            let 双 = 值 as u64 | ((值 as u64) << 32);
            let mut i = 0usize;
            while i + 2 <= 行宽 {
                unsafe { core::ptr::write_unaligned(p.add(i) as *mut u64, 双); }
                i += 2;
            }
            if i < 行宽 {
                unsafe { *p.add(i) = 值; }
            }
        } else {
            let 反 = 255 - a;
            let r = (argb >> 16) & 0xFF;
            let g = (argb >> 8) & 0xFF;
            let b = argb & 0xFF;
            let mut i = 0usize;
            while i < 行宽 {
                let 旧 = unsafe { *p.add(i) };
                let nr = (r * a + ((旧 >> 16) & 0xFF) * 反) / 255;
                let ng = (g * a + ((旧 >> 8) & 0xFF) * 反) / 255;
                let nb = (b * a + (旧 & 0xFF) * 反) / 255;
                unsafe { *p.add(i) = 0xFF00_0000 | (nr << 16) | (ng << 8) | nb; }
                i += 1;
            }
        }
        行 += 1;
    }
}

/// 把已解预乘的 BGRA 目标像素以 source-over 写回帧缓冲。
#[inline]
unsafe fn 混合写入(基址: *mut u32, 偏移: usize, r: u32, g: u32, b: u32, a: u32) {
    let 目 = 基址.add(偏移);
    if a >= 255 {
        *目 = 0xFF00_0000 | (r << 16) | (g << 8) | b;
    } else if a != 0 {
        let 旧 = *目;
        let 反 = 255 - a;
        let nr = (r * a + ((旧 >> 16) & 0xFF) * 反) / 255;
        let ng = (g * a + ((旧 >> 8) & 0xFF) * 反) / 255;
        let nb = (b * a + (旧 & 0xFF) * 反) / 255;
        *目 = 0xFF00_0000 | (nr << 16) | (ng << 8) | nb;
    }
}

/// 圆角矩形逐行裁剪判据（与运行时旧实现一致，供毛玻璃圆角遮罩复用）。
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

/// 光栅器草稿区所需字节数。调用方须提供至少这么多字节、按 16 字节对齐的
/// 可写缓冲；每次调用服务都会重新初始化草稿区，不在服务内保留任何状态。
#[no_mangle]
pub extern "C" fn aura_gfx_raster_scratch_bytes() -> u32 {
    core::mem::size_of::<光栅器>() as u32
}

/// 在调用方草稿区上就地初始化一个光栅器并返回可变引用。
unsafe fn 取草稿<'a>(草稿: *mut u8, 草稿长: u32) -> Option<&'a mut 光栅器> {
    if 草稿.is_null()
        || (草稿 as usize) % core::mem::align_of::<光栅器>() != 0
        || (草稿长 as usize) < core::mem::size_of::<光栅器>()
    {
        return None;
    }
    let p = 草稿 as *mut 光栅器;
    unsafe { core::ptr::write(p, 光栅器::新建()); }
    Some(unsafe { &mut *p })
}

fn 建原始画布<'a>(
    基址: *mut u32, 宽: u32, 高: u32, 跨距: u32,
    裁剪x0: i32, 裁剪y0: i32, 裁剪x1: i32, 裁剪y1: i32,
) -> Option<原始画布<'a>> {
    let 总 = 校验缓冲(基址, 宽, 高, 跨距)?;
    let 像素 = unsafe { core::slice::from_raw_parts_mut(基址, 总) };
    let x0 = 裁剪x0.max(0).min(宽 as i32);
    let y0 = 裁剪y0.max(0).min(高 as i32);
    let x1 = 裁剪x1.max(0).min(宽 as i32);
    let y1 = 裁剪y1.max(0).min(高 as i32);
    Some(原始画布 {
        像素, 宽, 高, 跨距,
        裁剪x0: x0, 裁剪y0: y0, 裁剪x1: x1, 裁剪y1: y1,
    })
}

/// 抗锯齿填充圆角矩形（圆角 0 时退化为普通实色矩形）。
/// 圆角半径按 16 位截断，与绘制命令里的 `圆角: u16` 一致。
#[no_mangle]
pub extern "C" fn aura_gfx_fill_round_rect(
    基址: *mut u32, 宽: u32, 高: u32, 跨距: u32,
    盒x: i32, 盒y: i32, 盒宽: u32, 盒高: u32,
    圆角: u32, argb: u32,
    裁剪x0: i32, 裁剪y0: i32, 裁剪x1: i32, 裁剪y1: i32,
    草稿: *mut u8, 草稿长: u32,
) -> i32 {
    let Some(mut 画布) = 建原始画布(基址, 宽, 高, 跨距, 裁剪x0, 裁剪y0, 裁剪x1, 裁剪y1) else {
        return -1;
    };
    if 盒宽 == 0 || 盒高 == 0 || ((argb >> 24) & 0xFF) == 0 || 画布.裁剪x1 <= 画布.裁剪x0 || 画布.裁剪y1 <= 画布.裁剪y0 {
        return 0;
    }
    let Some(光栅) = (unsafe { 取草稿(草稿, 草稿长) }) else {
        return -1;
    };
    let 裁剪 = 矩形::新(
        画布.裁剪x0, 画布.裁剪y0,
        (画布.裁剪x1 - 画布.裁剪x0) as u32,
        (画布.裁剪y1 - 画布.裁剪y0) as u32,
    );
    光栅器::填圆角矩形(
        光栅, &mut 画布,
        矩形::新(盒x, 盒y, 盒宽, 盒高),
        圆角.min(u16::MAX as u32) as u16,
        颜色::从ARGB(argb),
        裁剪,
    );
    0
}

/// 抗锯齿描边圆角矩形（闭合路径，线宽居中于盒边）。
#[no_mangle]
pub extern "C" fn aura_gfx_stroke_round_rect(
    基址: *mut u32, 宽: u32, 高: u32, 跨距: u32,
    盒x: i32, 盒y: i32, 盒宽: u32, 盒高: u32,
    圆角: u32, 线宽: u32, argb: u32,
    裁剪x0: i32, 裁剪y0: i32, 裁剪x1: i32, 裁剪y1: i32,
    草稿: *mut u8, 草稿长: u32,
) -> i32 {
    let Some(mut 画布) = 建原始画布(基址, 宽, 高, 跨距, 裁剪x0, 裁剪y0, 裁剪x1, 裁剪y1) else {
        return -1;
    };
    if 盒宽 == 0 || 盒高 == 0 || 线宽 == 0 || ((argb >> 24) & 0xFF) == 0
        || 画布.裁剪x1 <= 画布.裁剪x0 || 画布.裁剪y1 <= 画布.裁剪y0
    {
        return 0;
    }
    let Some(光栅) = (unsafe { 取草稿(草稿, 草稿长) }) else {
        return -1;
    };
    let 裁剪 = 矩形::新(
        画布.裁剪x0, 画布.裁剪y0,
        (画布.裁剪x1 - 画布.裁剪x0) as u32,
        (画布.裁剪y1 - 画布.裁剪y0) as u32,
    );
    光栅器::描边圆角矩形(
        光栅, &mut 画布,
        矩形::新(盒x, 盒y, 盒宽, 盒高),
        圆角.min(u16::MAX as u32) as u16,
        线宽,
        颜色::从ARGB(argb),
        裁剪,
    );
    0
}

/// 毛玻璃：盒内 3×3 盒式模糊（按半径 1~5 遍）+ 色调 source-over。
#[no_mangle]
pub extern "C" fn aura_gfx_frosted_glass(
    基址: *mut u32, 宽: u32, 高: u32, 跨距: u32,
    盒x: i32, 盒y: i32, 盒宽: u32, 盒高: u32,
    圆角: u32, 半径: u32, argb: u32,
    裁剪x0: i32, 裁剪y0: i32, 裁剪x1: i32, 裁剪y1: i32,
) -> i32 {
    let Some(帧) = 帧参数::新建(基址, 宽, 高, 跨距, 裁剪x0, 裁剪y0, 裁剪x1, 裁剪y1) else {
        return -1;
    };
    let 色调 = 颜色::从ARGB(argb);
    if 盒宽 == 0 || 盒高 == 0 || 色调.a == 0 || 帧.空裁剪() {
        return 0;
    }
    let x0 = 盒x.max(帧.裁剪x0);
    let y0 = 盒y.max(帧.裁剪y0);
    let x1 = (盒x as i64 + 盒宽 as i64).min(帧.裁剪x1 as i64) as i32;
    let y1 = (盒y as i64 + 盒高 as i64).min(帧.裁剪y1 as i64) as i32;
    if x1 <= x0 || y1 <= y0 {
        return 0;
    }
    let 跨 = 帧.跨距 as usize;
    let 屏宽 = 帧.宽 as i32;
    let 屏高 = 帧.高 as i32;
    let 基 = 帧.基址;
    let 盒 = 矩形::新(盒x, 盒y, 盒宽, 盒高);
    let 圆 = 圆角 as i32;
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
            let 上 = (y - 1).clamp(0, 屏高 - 1) as usize * 跨;
            let 中 = y as usize * 跨;
            let 下 = (y + 1).clamp(0, 屏高 - 1) as usize * 跨;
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
                    let a = *基.add(上 + 左);
                    let b = *基.add(上 + 自);
                    let c = *基.add(上 + 右);
                    let d = *基.add(中 + 左);
                    let e = *基.add(中 + 自);
                    let f = *基.add(中 + 右);
                    let g = *基.add(下 + 左);
                    let h = *基.add(下 + 自);
                    let i = *基.add(下 + 右);
                    let r = (((a >> 16) & 0xFF) + ((b >> 16) & 0xFF) + ((c >> 16) & 0xFF)
                        + ((d >> 16) & 0xFF) + ((e >> 16) & 0xFF) + ((f >> 16) & 0xFF)
                        + ((g >> 16) & 0xFF) + ((h >> 16) & 0xFF) + ((i >> 16) & 0xFF)) / 9;
                    let gg = (((a >> 8) & 0xFF) + ((b >> 8) & 0xFF) + ((c >> 8) & 0xFF)
                        + ((d >> 8) & 0xFF) + ((e >> 8) & 0xFF) + ((f >> 8) & 0xFF)
                        + ((g >> 8) & 0xFF) + ((h >> 8) & 0xFF) + ((i >> 8) & 0xFF)) / 9;
                    let bb = ((a & 0xFF) + (b & 0xFF) + (c & 0xFF)
                        + (d & 0xFF) + (e & 0xFF) + (f & 0xFF)
                        + (g & 0xFF) + (h & 0xFF) + (i & 0xFF)) / 9;
                    let 底 = 颜色::rgb(r as u8, gg as u8, bb as u8);
                    *基.add(中 + 自) = 色调.混合(底).到ARGB();
                }
                x += 1;
            }
            y += 1;
        }
        遍 += 1;
    }
    0
}

/// 字体数据回调：运行时把内核只读字库接口的地址传进来。
/// 共享服务不直接引用内核导出符号（elf_relocate_shared 不绑内核符号），
/// 因此字模查询统一经这三个函数指针完成。
#[repr(C)]
#[derive(Clone, Copy)]
pub struct AuraGfxFont {
    /// 字符列宽（半角 1 / 全角 2，未知返回 <=0）：对应内核 `fbcon_char_width`。
    pub 列宽: unsafe extern "C" fn(u32) -> i32,
    /// 16x16 单色字模（返回 32 字节只读点阵，出参写回列宽）：对应 `fbcon_lookup_glyph`。
    pub 字形: unsafe extern "C" fn(u32, *mut i32) -> *const u8,
    /// 彩色字库位图（B,G,R,A；出参写回宽高）：对应 `fbcon_color_lookup`。
    pub 彩色: unsafe extern "C" fn(u32, *mut i32, *mut i32) -> *const u8,
}

/// 把 BGRA 位图缩放到 (dx,dy,dw,dh) 并 alpha 混合（同尺寸逐像素快速路径，
/// 缩放用面积覆盖 + 双线性，预乘 alpha 加权）。`翻转` 为真时左右镜像采样。
unsafe fn 位图绘制(
    帧: &帧参数, 源: *const u8, sw: u32, sh: u32,
    dx: i32, dy: i32, dw: u32, dh: u32, 翻转: bool,
) {
    if 源.is_null() || sw == 0 || sh == 0 || dw == 0 || dh == 0 {
        return;
    }
    let Some((x0, y0, x1, y1)) = 裁剪矩形(
        dx, dy, dw, dh,
        帧.裁剪x0, 帧.裁剪y0, 帧.裁剪x1, 帧.裁剪y1,
        帧.宽, 帧.高,
    ) else {
        return;
    };
    let 跨距 = 帧.跨距 as usize;
    let 基 = 帧.基址;

    if sw == dw && sh == dh {
        let mut py = y0;
        while py < y1 {
            let sy = (py - dy) as usize;
            let 源行 = sy * sw as usize * 4;
            let 目行 = py as usize * 跨距;
            let mut px = x0;
            while px < x1 {
                let sx = (px - dx) as usize;
                let 列 = if 翻转 { sw as usize - 1 - sx } else { sx };
                let si = 源行 + 列 * 4;
                let a = unsafe { *源.add(si + 3) } as u32;
                if a != 0 {
                    let b = unsafe { *源.add(si) } as u32;
                    let g = unsafe { *源.add(si + 1) } as u32;
                    let r = unsafe { *源.add(si + 2) } as u32;
                    unsafe { 混合写入(基, 目行 + px as usize, r, g, b, a); }
                }
                px += 1;
            }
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
                    let 列 = if 翻转 { sw - 1 - sx } else { sx };
                    let si = 源行 + 列 as usize * 4;
                    let a = unsafe { *源.add(si + 3) } as u64;
                    if a != 0 {
                        let aw = a * w;
                        和a += aw;
                        和b += unsafe { *源.add(si) } as u64 * aw;
                        和g += unsafe { *源.add(si + 1) } as u64 * aw;
                        和r += unsafe { *源.add(si + 2) } as u64 * aw;
                    }
                }
            }
            if 权重和 != 0 && 和a != 0 {
                let a = ((和a + (权重和 >> 1)) / 权重和).min(255) as u32;
                if a != 0 {
                    let r = ((和r + (和a >> 1)) / 和a).min(255) as u32;
                    let g = ((和g + (和a >> 1)) / 和a).min(255) as u32;
                    let b = ((和b + (和a >> 1)) / 和a).min(255) as u32;
                    unsafe { 混合写入(基, 目行 + px as usize, r, g, b, a); }
                }
            }
            px += 1;
        }
        py += 1;
    }
}

/// 画一个字格：铺格底（读当前帧缓冲像素作底色）→ 彩色字库优先 → 单色点阵。
fn 画字形(帧: &帧参数, 字: &AuraGfxFont, cp: u32, x: i32, y: i32, 宽: i32, fg: u32, bg: u32) {
    帧.填纯色(x, y, 宽.max(0) as u32, 16, bg);
    let mut 彩宽 = 0i32;
    let mut 彩高 = 0i32;
    let 彩源 = unsafe { (字.彩色)(cp, &mut 彩宽, &mut 彩高) };
    if !彩源.is_null() && 彩宽 > 0 && 彩高 > 0 && (彩宽 as usize) * (彩高 as usize) * 4 <= 32 * 32 * 4 {
        unsafe { 位图绘制(帧, 彩源, 彩宽 as u32, 彩高 as u32, x, y, 宽.max(0) as u32, 16, false); }
        return;
    }
    let mut 列 = 1i32;
    let 模 = unsafe { (字.字形)(cp, &mut 列) };
    if 模.is_null() {
        return;
    }
    let 点宽 = if 列 == 2 { 16 } else { 8 };
    let px0 = x.max(帧.裁剪x0).max(0);
    let px1 = (x + 点宽).min(帧.裁剪x1).min(帧.宽 as i32);
    if px1 <= px0 {
        return;
    }
    let 跨距 = 帧.跨距 as usize;
    let mut row = 0i32;
    while row < 16 {
        let py = y + row;
        if py >= 帧.裁剪y0 && py < 帧.裁剪y1 && py >= 0 && py < 帧.高 as i32 {
            let 行 = unsafe {
                ((*模.add(row as usize * 2) as u16) << 8) | *模.add(row as usize * 2 + 1) as u16
            };
            let 目行 = unsafe { 帧.基址.add(py as usize * 跨距) };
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
                        unsafe { *目行.add(px as usize) = fg; }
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

/// 在帧缓冲上绘制一段 UTF-8 文本（位置 = 首字左上角，每字 16 高）。
/// 返回文本结束后的光标 x（与旧实现逐字前进量一致）；缓冲区非法时原样返回 x。
#[no_mangle]
pub extern "C" fn aura_gfx_text(
    基址: *mut u32, 宽: u32, 高: u32, 跨距: u32,
    裁剪x0: i32, 裁剪y0: i32, 裁剪x1: i32, 裁剪y1: i32,
    x: i32, y: i32,
    文本: *const u8, 文本长: u32, argb: u32,
    字体: *const AuraGfxFont,
) -> i32 {
    let Some(帧) = 帧参数::新建(基址, 宽, 高, 跨距, 裁剪x0, 裁剪y0, 裁剪x1, 裁剪y1) else {
        return x;
    };
    if 文本.is_null() || 字体.is_null() || 文本长 == 0 || 帧.空裁剪() {
        return x;
    }
    let 字 = unsafe { &*字体 };
    let 字节 = unsafe { core::slice::from_raw_parts(文本, 文本长 as usize) };
    // 调用方传入的是 &str（合法 UTF-8），这里省掉重复校验代码。
    let 串 = unsafe { core::str::from_utf8_unchecked(字节) };
    let mut 游 = x;
    for ch in 串.chars() {
        let cp = ch as u32;
        if cp == 0xFE0E || cp == 0xFE0F {
            continue; // 变体选择符零宽：不推进也不查询字库
        }
        let 列 = if cp < 0x80 { 1 } else { unsafe { (字.列宽)(cp) } };
        if 列 <= 0 {
            游 += 8;
            continue;
        }
        let 宽字 = 列 * 8;
        if y + 16 <= 帧.裁剪y0 || y >= 帧.裁剪y1 || 游 >= 帧.裁剪x1 || 游 + 宽字 <= 帧.裁剪x0 {
            游 += 宽字;
            continue;
        }
        let bg = 帧.取像素(游, y);
        画字形(&帧, 字, cp, 游, y, 宽字, argb, bg);
        游 += 宽字;
    }
    游
}

/// 把调用方提供的 BGRA 位图（`sw × sh`，4 字节/像素）缩放到 (dx,dy,dw,dh)
/// 并 alpha 混合到帧缓冲上。返回 0 成功，-1 参数非法。
#[no_mangle]
pub extern "C" fn aura_gfx_bitmap(
    基址: *mut u32, 宽: u32, 高: u32, 跨距: u32,
    裁剪x0: i32, 裁剪y0: i32, 裁剪x1: i32, 裁剪y1: i32,
    dx: i32, dy: i32, dw: u32, dh: u32,
    源: *const u8, sw: u32, sh: u32,
) -> i32 {
    let Some(帧) = 帧参数::新建(基址, 宽, 高, 跨距, 裁剪x0, 裁剪y0, 裁剪x1, 裁剪y1) else {
        return -1;
    };
    unsafe { 位图绘制(&帧, 源, sw, sh, dx, dy, dw, dh, false); }
    0
}

/// 彩色字形：按 `盒` 等比缩放居中贴图，先把盒铺成 `底色`。
/// `镜像` 非 0 时左右翻转采样（字库文件不动）。返回 0 成功，-1 参数非法。
#[no_mangle]
pub extern "C" fn aura_gfx_color_glyph(
    基址: *mut u32, 宽: u32, 高: u32, 跨距: u32,
    裁剪x0: i32, 裁剪y0: i32, 裁剪x1: i32, 裁剪y1: i32,
    盒x: i32, 盒y: i32, 盒宽: u32, 盒高: u32,
    码: u32, argb: u32, 镜像: u32,
    字体: *const AuraGfxFont,
) -> i32 {
    let Some(帧) = 帧参数::新建(基址, 宽, 高, 跨距, 裁剪x0, 裁剪y0, 裁剪x1, 裁剪y1) else {
        return -1;
    };
    if 字体.is_null() || 盒宽 == 0 || 盒高 == 0 {
        return 0;
    }
    let 字 = unsafe { &*字体 };
    let mut 源宽 = 0i32;
    let mut 源高 = 0i32;
    let 源 = unsafe { (字.彩色)(码, &mut 源宽, &mut 源高) };
    if 源.is_null() || 源宽 <= 0 || 源高 <= 0 || 源宽 > 32 || 源高 > 32 {
        return 0;
    }
    帧.填纯色(盒x, 盒y, 盒宽, 盒高, argb);
    let 盒宽i = 盒宽 as i32;
    let 盒高i = 盒高 as i32;
    let mut 宽 = 盒宽i;
    let mut 高 = (源高 as i64 * 盒宽i as i64 / 源宽 as i64) as i32;
    if 高 > 盒高i {
        高 = 盒高i;
        宽 = (源宽 as i64 * 盒高i as i64 / 源高 as i64) as i32;
    }
    if 宽 <= 0 || 高 <= 0 {
        return 0;
    }
    let px = 盒x + (盒宽i - 宽) / 2;
    let py = 盒y + (盒高i - 高) / 2;
    unsafe {
        位图绘制(
            &帧, 源, 源宽 as u32, 源高 as u32,
            px, py, 宽 as u32, 高 as u32, 镜像 != 0,
        );
    }
    0
}

// ============================================================================
// 阴影 / 亚克力 / 渐变 / 滤镜 / 混合噪声 / 形状图案 / 变换图层
// ----------------------------------------------------------------------------
// 与液态玻璃平级的独立材质/效果模块，统一以 aura_gfx_* 导出供运行时与
// 桌面/应用按需绑定。全部零堆分配、零系统调用，目标缓冲由调用方传入。
// ============================================================================

/// 外/内阴影（`内` 非 0 为内阴影）。返回 0 成功，-1 参数非法。
#[no_mangle]
pub extern "C" fn aura_gfx_shadow(
    基址: *mut u32, 宽: u32, 高: u32, 跨距: u32,
    盒x: i32, 盒y: i32, 盒宽: u32, 盒高: u32,
    圆角: u32, 偏移x: i32, 偏移y: i32, 扩散: i32, 模糊: u32, argb: u32, 内: u32,
    裁剪x0: i32, 裁剪y0: i32, 裁剪x1: i32, 裁剪y1: i32,
) -> i32 {
    阴影::画阴影(
        基址, 宽, 高, 跨距, 盒x, 盒y, 盒宽, 盒高,
        圆角, 偏移x, 偏移y, 扩散, 模糊, argb, 内,
        裁剪x0, 裁剪y0, 裁剪x1, 裁剪y1,
    )
}

/// 亚克力材质（近似高斯模糊 + 饱和度/亮度 + 颗粒噪声 + 着色）。
#[no_mangle]
pub extern "C" fn aura_gfx_acrylic(
    基址: *mut u32, 宽: u32, 高: u32, 跨距: u32,
    盒x: i32, 盒y: i32, 盒宽: u32, 盒高: u32,
    圆角: u32, 半径: u32,
    饱和度: i32, 亮度: i32, 噪点: u32, 种子: u32, argb: u32,
    裁剪x0: i32, 裁剪y0: i32, 裁剪x1: i32, 裁剪y1: i32,
) -> i32 {
    亚克力::画亚克力(
        基址, 宽, 高, 跨距, 盒x, 盒y, 盒宽, 盒高,
        圆角, 半径, 饱和度, 亮度, 噪点, 种子, argb,
        裁剪x0, 裁剪y0, 裁剪x1, 裁剪y1,
    )
}

/// 多色标渐变圆角矩形填充。`模式`：0 线性 / 1 径向 / 2 角度；`偏移` 为 0..=4096。
#[no_mangle]
pub extern "C" fn aura_gfx_gradient_round_rect(
    基址: *mut u32, 宽: u32, 高: u32, 跨距: u32,
    盒x: i32, 盒y: i32, 盒宽: u32, 盒高: u32,
    圆角: u32, 模式: u32, 角度: u16,
    色标: *const u32, 偏移: *const u16, 色标数: u32,
    裁剪x0: i32, 裁剪y0: i32, 裁剪x1: i32, 裁剪y1: i32,
) -> i32 {
    渐变::画渐变(
        基址, 宽, 高, 跨距, 盒x, 盒y, 盒宽, 盒高,
        圆角, 模式, 角度, 色标, 偏移, 色标数, 0, 0,
        裁剪x0, 裁剪y0, 裁剪x1, 裁剪y1,
    )
}

/// 多色标渐变圆角描边（线宽居中于盒边）。
#[no_mangle]
pub extern "C" fn aura_gfx_gradient_stroke_round_rect(
    基址: *mut u32, 宽: u32, 高: u32, 跨距: u32,
    盒x: i32, 盒y: i32, 盒宽: u32, 盒高: u32,
    圆角: u32, 线宽: u32, 模式: u32, 角度: u16,
    色标: *const u32, 偏移: *const u16, 色标数: u32,
    裁剪x0: i32, 裁剪y0: i32, 裁剪x1: i32, 裁剪y1: i32,
) -> i32 {
    渐变::画渐变(
        基址, 宽, 高, 跨距, 盒x, 盒y, 盒宽, 盒高,
        圆角, 模式, 角度, 色标, 偏移, 色标数, 1, 线宽,
        裁剪x0, 裁剪y0, 裁剪x1, 裁剪y1,
    )
}

/// 区域图像滤镜。`类型`：0 灰度 / 1 反相 / 2 饱和度 / 3 亮度 / 4 对比度 /
/// 5 色相旋转（度）/ 6 棕褐 / 7 着色。
#[no_mangle]
pub extern "C" fn aura_gfx_filter(
    基址: *mut u32, 宽: u32, 高: u32, 跨距: u32,
    x: i32, y: i32, w: u32, h: u32,
    类型: u32, 参数: i32, argb: u32,
    裁剪x0: i32, 裁剪y0: i32, 裁剪x1: i32, 裁剪y1: i32,
) -> i32 {
    滤镜::画滤镜(
        基址, 宽, 高, 跨距, x, y, w, h,
        类型, 参数, argb, 裁剪x0, 裁剪y0, 裁剪x1, 裁剪y1,
    )
}

/// 混合模式矩形叠加（0 常规 / 1 正片叠底 / 2 滤色 / 3 叠加 / 4 柔光 / 5 相加 / 6 差值）。
#[no_mangle]
pub extern "C" fn aura_gfx_blend_rect(
    基址: *mut u32, 宽: u32, 高: u32, 跨距: u32,
    盒x: i32, 盒y: i32, 盒宽: u32, 盒高: u32,
    argb: u32, 模式: u32,
    裁剪x0: i32, 裁剪y0: i32, 裁剪x1: i32, 裁剪y1: i32,
) -> i32 {
    混合::画混合矩形(
        基址, 宽, 高, 跨距, 盒x, 盒y, 盒宽, 盒高,
        argb, 模式, 裁剪x0, 裁剪y0, 裁剪x1, 裁剪y1,
    )
}

/// 颗粒噪声 / 抖动（`模式`：0 颗粒 / 1 抖动 LSB）。
#[no_mangle]
pub extern "C" fn aura_gfx_noise(
    基址: *mut u32, 宽: u32, 高: u32, 跨距: u32,
    盒x: i32, 盒y: i32, 盒宽: u32, 盒高: u32,
    强度: u32, 种子: u32, 模式: u32,
    裁剪x0: i32, 裁剪y0: i32, 裁剪x1: i32, 裁剪y1: i32,
) -> i32 {
    混合::画噪点(
        基址, 宽, 高, 跨距, 盒x, 盒y, 盒宽, 盒高,
        强度, 种子, 模式, 裁剪x0, 裁剪y0, 裁剪x1, 裁剪y1,
    )
}

/// 通用形状填充（`类型`：0 矩形 / 1 圆角矩形 / 2 圆 / 3 椭圆 / 4 胶囊）。
#[no_mangle]
pub extern "C" fn aura_gfx_fill_shape(
    基址: *mut u32, 宽: u32, 高: u32, 跨距: u32,
    类型: u32, 盒x: i32, 盒y: i32, 盒宽: u32, 盒高: u32,
    参数: u32, argb: u32,
    裁剪x0: i32, 裁剪y0: i32, 裁剪x1: i32, 裁剪y1: i32,
) -> i32 {
    形状::画形状(
        基址, 宽, 高, 跨距, 类型, 盒x, 盒y, 盒宽, 盒高,
        参数, 0, argb, 裁剪x0, 裁剪y0, 裁剪x1, 裁剪y1,
    )
}

/// 通用形状描边（线宽居中于轮廓）。
#[no_mangle]
pub extern "C" fn aura_gfx_stroke_shape(
    基址: *mut u32, 宽: u32, 高: u32, 跨距: u32,
    类型: u32, 盒x: i32, 盒y: i32, 盒宽: u32, 盒高: u32,
    参数: u32, 线宽: u32, argb: u32,
    裁剪x0: i32, 裁剪y0: i32, 裁剪x1: i32, 裁剪y1: i32,
) -> i32 {
    形状::画形状(
        基址, 宽, 高, 跨距, 类型, 盒x, 盒y, 盒宽, 盒高,
        参数, 线宽, argb, 裁剪x0, 裁剪y0, 裁剪x1, 裁剪y1,
    )
}

/// 图案平铺（BGRA 小图按偏移铺满盒）。
#[no_mangle]
pub extern "C" fn aura_gfx_pattern(
    基址: *mut u32, 宽: u32, 高: u32, 跨距: u32,
    盒x: i32, 盒y: i32, 盒宽: u32, 盒高: u32,
    源: *const u8, 源宽: u32, 源高: u32,
    偏移x: i32, 偏移y: i32, 不透明度: u32,
    裁剪x0: i32, 裁剪y0: i32, 裁剪x1: i32, 裁剪y1: i32,
) -> i32 {
    形状::画图案(
        基址, 宽, 高, 跨距, 盒x, 盒y, 盒宽, 盒高,
        源, 源宽, 源高, 偏移x, 偏移y, 不透明度,
        裁剪x0, 裁剪y0, 裁剪x1, 裁剪y1,
    )
}

/// 任意仿射变换贴图（缩放/旋转/镜像 + 双线性采样）。
#[no_mangle]
pub extern "C" fn aura_gfx_bitmap_transform(
    基址: *mut u32, 宽: u32, 高: u32, 跨距: u32,
    裁剪x0: i32, 裁剪y0: i32, 裁剪x1: i32, 裁剪y1: i32,
    源: *const u8, 源宽: u32, 源高: u32,
    中心x: i32, 中心y: i32,
    缩放百分: i32, 旋转十分度: i32, 翻横: u32, 翻纵: u32,
) -> i32 {
    变换::画变换位图(
        基址, 宽, 高, 跨距, 裁剪x0, 裁剪y0, 裁剪x1, 裁剪y1,
        源, 源宽, 源高, 中心x, 中心y, 缩放百分, 旋转十分度, 翻横, 翻纵,
    )
}

/// 离屏图层贴图（缩放 + 组不透明度 + 混合模式）。
#[no_mangle]
pub extern "C" fn aura_gfx_layer_blit(
    基址: *mut u32, 宽: u32, 高: u32, 跨距: u32,
    目标x: i32, 目标y: i32, 目标宽: u32, 目标高: u32,
    源: *const u32, 源宽: u32, 源高: u32, 源跨距: u32,
    不透明度: u32, 模式: u32,
    裁剪x0: i32, 裁剪y0: i32, 裁剪x1: i32, 裁剪y1: i32,
) -> i32 {
    变换::画图层(
        基址, 宽, 高, 跨距, 目标x, 目标y, 目标宽, 目标高,
        源, 源宽, 源高, 源跨距, 不透明度, 模式,
        裁剪x0, 裁剪y0, 裁剪x1, 裁剪y1,
    )
}
