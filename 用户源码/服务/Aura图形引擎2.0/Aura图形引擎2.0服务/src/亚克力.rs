//! 亚克力 / 毛玻璃材质（低分辨率采样 + 三遍盒式模糊 + 双线性上采样）。
//!
//! 流程：
//! 1. 把面板区域按 `缩倍`（默认 4，面板过大时自动升到 8/16/32）降采样进低分辨率
//!    缓冲：每个低像素取格内 2×2 个原始像素求均值，避免直接抽点造成的闪烁；
//! 2. 在低分辨率缓冲上做三遍可分离盒式模糊（滑动窗口 O(1)/像素，乘法倒数代替
//!    除法），等效于全分辨率半径 ×缩倍 的近似高斯模糊，但计算量只有 1/16；
//! 3. 仍在低分辨率上做饱和度/亮度/着色/顶部柔光/底部压暗（逐行系数一次算好，
//!    像素只做乘加），结果作为最终颜色；
//! 4. 输出阶段逐行做垂直插值得到一行低分辨率颜色，再逐像素水平双线性插值 +
//!    单色细颗粒 → 圆角距离场抗锯齿 → 1px 内描边 → 顶部 3 行内高光。
//!
//! 局部重绘（裁剪矩形只覆盖面板一部分）时，采样/模糊只处理裁剪区外扩模糊支撑
//! 半径的范围，开销随脏区面积而不是整块面板面积增长。
//! 毛玻璃 = 噪点 0 / 饱和 100 / 亮 100 的纯磨砂；亚克力 = 带提饱和、提亮和细颗粒。
//! 全部整数运算（用户态禁浮点），零堆分配。

use super::工具::*;
use super::颜色;

/// 低分辨率缓冲单行上限（默认缩倍 4 时可覆盖 2560px 宽）。
const 行上限: usize = 640;
/// 低分辨率缓冲总像素上限（640×270，默认缩倍 4 可覆盖 2560×1080，更大自动升缩倍）。
const 低像素上限: usize = 行上限 * 270;
/// 默认降采样倍数。
const 基础缩倍: i32 = 4;

#[allow(unsafe_code)]
static mut 低图: [u32; 低像素上限] = [0; 低像素上限];
#[allow(unsafe_code)]
static mut 缓行: [u32; 行上限] = [0; 行上限];
#[allow(unsafe_code)]
static mut 缓列: [u32; 行上限] = [0; 行上限];

/// 定点除法倒数：`(和 * 倒数) >> 32` 近似 `和 / 数`（向上取整，结果不会偏大）。
#[inline]
fn 倒数(数: u32) -> u64 {
    ((1u64 << 32) + 数 as u64 - 1) / 数 as u64
}

/// 低分辨率逐行水平滑窗模糊（输入输出同一缓冲；`x0..x1` 为列范围、`y0..y1` 行范围，
/// 范围两端按边缘钳位复制）。
fn 横模糊(低: &mut [u32], 低宽: usize, x0: usize, x1: usize, y0: usize, y1: usize, r: usize, 倒: u64, 缓: &mut [u32]) {
    let 宽 = x1 - x0;
    if 宽 == 0 || y0 >= y1 {
        return;
    }
    let 末 = (宽 - 1) as i32;
    let rr = r as i32;
    let mut y = y0;
    while y < y1 {
        let 起 = y * 低宽 + x0;
        let mut i = 0usize;
        while i < 宽 {
            缓[i] = 低[起 + i];
            i += 1;
        }
        let mut sr = 0u32;
        let mut sg = 0u32;
        let mut sb = 0u32;
        let mut k = -rr;
        while k <= rr {
            let p = 缓[k.clamp(0, 末) as usize];
            sr += (p >> 16) & 0xFF;
            sg += (p >> 8) & 0xFF;
            sb += p & 0xFF;
            k += 1;
        }
        let mut x = 0usize;
        while x < 宽 {
            let r8 = ((sr as u64 * 倒) >> 32) as u32;
            let g8 = ((sg as u64 * 倒) >> 32) as u32;
            let b8 = ((sb as u64 * 倒) >> 32) as u32;
            低[起 + x] = 0xFF00_0000 | (r8 << 16) | (g8 << 8) | b8;
            let 旧 = 缓[(x as i32 - rr).clamp(0, 末) as usize];
            let 新 = 缓[(x as i32 + rr + 1).clamp(0, 末) as usize];
            sr = sr + ((新 >> 16) & 0xFF) - ((旧 >> 16) & 0xFF);
            sg = sg + ((新 >> 8) & 0xFF) - ((旧 >> 8) & 0xFF);
            sb = sb + (新 & 0xFF) - (旧 & 0xFF);
            x += 1;
        }
        y += 1;
    }
}

/// 低分辨率逐列垂直滑窗模糊（输入输出同一缓冲，`x0..x1` 列范围、`y0..y1` 行范围）。
fn 纵模糊(低: &mut [u32], 低宽: usize, x0: usize, x1: usize, y0: usize, y1: usize, r: usize, 倒: u64, 缓: &mut [u32]) {
    let 高 = y1 - y0;
    if 高 == 0 || x0 >= x1 {
        return;
    }
    let 末 = (高 - 1) as i32;
    let rr = r as i32;
    let mut x = x0;
    while x < x1 {
        let mut i = 0usize;
        while i < 高 {
            缓[i] = 低[(y0 + i) * 低宽 + x];
            i += 1;
        }
        let mut sr = 0u32;
        let mut sg = 0u32;
        let mut sb = 0u32;
        let mut k = -rr;
        while k <= rr {
            let p = 缓[k.clamp(0, 末) as usize];
            sr += (p >> 16) & 0xFF;
            sg += (p >> 8) & 0xFF;
            sb += p & 0xFF;
            k += 1;
        }
        let mut y = 0usize;
        while y < 高 {
            let r8 = ((sr as u64 * 倒) >> 32) as u32;
            let g8 = ((sg as u64 * 倒) >> 32) as u32;
            let b8 = ((sb as u64 * 倒) >> 32) as u32;
            低[(y0 + y) * 低宽 + x] = 0xFF00_0000 | (r8 << 16) | (g8 << 8) | b8;
            let 旧 = 缓[(y as i32 - rr).clamp(0, 末) as usize];
            let 新 = 缓[(y as i32 + rr + 1).clamp(0, 末) as usize];
            sr = sr + ((新 >> 16) & 0xFF) - ((旧 >> 16) & 0xFF);
            sg = sg + ((新 >> 8) & 0xFF) - ((旧 >> 8) & 0xFF);
            sb = sb + (新 & 0xFF) - (旧 & 0xFF);
            y += 1;
        }
        x += 1;
    }
}

/// 像素是否落在某个圆角方块内；是则返回 (角序号, 块内 dx, dy)。
#[inline]
fn 角块坐标(x: i32, y: i32, 盒x: i32, 盒y: i32, 盒宽: i32, 盒高: i32, 圆: i32) -> Option<(usize, i32, i32)> {
    if 圆 <= 0 {
        return None;
    }
    let 左 = x < 盒x + 圆;
    let 右 = x >= 盒x + 盒宽 - 圆;
    let 上 = y < 盒y + 圆;
    let 下 = y >= 盒y + 盒高 - 圆;
    if !((左 || 右) && (上 || 下)) {
        return None;
    }
    let (cx, dx) = if 左 { (0usize, x - 盒x) } else { (1usize, x - (盒x + 盒宽 - 圆)) };
    let cy = if 上 { 0usize } else { 1usize };
    let dy = if 上 { y - 盒y } else { y - (盒y + 盒高 - 圆) };
    Some((cy * 2 + cx, dx, dy))
}

/// 亚克力 / 毛玻璃材质。返回 0 成功，-1 参数非法。
pub fn 画亚克力(
    基址: *mut u32, 宽: u32, 高: u32, 跨距: u32,
    盒x: i32, 盒y: i32, 盒宽: u32, 盒高: u32,
    圆角: u32, 半径: u32,
    饱和度: i32, 亮度: i32, 噪点: u32, 种子: u32,
    argb: u32,
    裁剪x0: i32, 裁剪y0: i32, 裁剪x1: i32, 裁剪y1: i32,
) -> i32 {
    let Some(mut 画) = 画面::新建(基址, 宽, 高, 跨距, 裁剪x0, 裁剪y0, 裁剪x1, 裁剪y1) else {
        return -1;
    };
    if 盒宽 == 0 || 盒高 == 0 || 画.空裁剪() {
        return 0;
    }
    let 区 = match 画.区域(盒x, 盒y, 盒宽, 盒高) {
        Some(v) => v,
        None => return 0,
    };
    let 盒宽i = 盒宽.min(i32::MAX as u32) as i32;
    let 盒高i = 盒高.min(i32::MAX as u32) as i32;
    let 圆 = (圆角.min(64) as i32).min(盒宽i.min(盒高i) / 2).max(0);
    let 半径 = 半径.clamp(1, 16) as i32;
    // ---- 选降采样倍数：默认 4；极小面板不缩，过大面板自动加倍到 8/16/32 ----
    let mut 倍 = if 盒宽i.min(盒高i) >= 16 { 基础缩倍 } else { 1 };
    let (低宽, 低高) = loop {
        let lw = (盒宽i + 倍 - 1) / 倍;
        let lh = (盒高i + 倍 - 1) / 倍;
        if lw <= 行上限 as i32 && lh <= 行上限 as i32 && (lw as usize) * (lh as usize) <= 低像素上限 {
            break (lw as usize, lh as usize);
        }
        倍 *= 2;
        if 倍 > 32 {
            return 0;
        }
    };
    let 移 = 倍.trailing_zeros() as i32;
    // 低分辨率模糊半径与三遍模糊的支撑半径（低像素格数）。
    let r低 = (((半径 + 倍 / 2) / 倍).max(1) as usize).min(低宽.max(低高).saturating_sub(1).max(1));
    let 支撑 = 3 * r低 + 2;
    // 裁剪区对应的低分辨率列/行范围，再外扩模糊支撑（+1 留给双线性邻居）。
    let lx0 = ((区.0 - 盒x) / 倍).max(0) as usize;
    let lx1 = (((区.2 - 1 - 盒x) / 倍).max(0) as usize + 1).min(低宽);
    let ly0 = ((区.1 - 盒y) / 倍).max(0) as usize;
    let ly1 = (((区.3 - 1 - 盒y) / 倍).max(0) as usize + 1).min(低高);
    let i0 = lx0.saturating_sub(支撑);
    let i1 = (lx1 + 支撑).min(低宽);
    let j0 = ly0.saturating_sub(支撑);
    let j1 = (ly1 + 支撑).min(低高);
    let 低 = unsafe { &mut *core::ptr::addr_of_mut!(低图) };
    let 缓行p = unsafe { &mut *core::ptr::addr_of_mut!(缓行) };
    let 缓列p = unsafe { &mut *core::ptr::addr_of_mut!(缓列) };
    // ---- 1) 降采样：格内 2×2 取样求均值，越界坐标钳到屏幕内 ----
    if 倍 == 1 {
        let mut y = j0;
        while y < j1 {
            let sy = (盒y + y as i32).clamp(0, 画.高 - 1);
            let mut x = i0;
            while x < i1 {
                let sx = (盒x + x as i32).clamp(0, 画.宽 - 1);
                低[y * 低宽 + x] = 画.取(sx, sy) | 0xFF00_0000;
                x += 1;
            }
            y += 1;
        }
    } else {
        let mut j = j0;
        while j < j1 {
            let sy0 = 盒y + (j as i32) * 倍;
            let sy1 = (sy0 + 倍).min(盒y + 盒高i);
            let 格高 = (sy1 - sy0).max(1);
            let ya = (sy0 + 格高 / 4).clamp(0, 画.高 - 1);
            let yb = (sy0 + (格高 * 3) / 4).clamp(0, 画.高 - 1);
            let mut i = i0;
            while i < i1 {
                let sx0 = 盒x + (i as i32) * 倍;
                let sx1 = (sx0 + 倍).min(盒x + 盒宽i);
                let 格宽 = (sx1 - sx0).max(1);
                let xa = (sx0 + 格宽 / 4).clamp(0, 画.宽 - 1);
                let xb = (sx0 + (格宽 * 3) / 4).clamp(0, 画.宽 - 1);
                let p00 = 画.取(xa, ya);
                let p10 = 画.取(xb, ya);
                let p01 = 画.取(xa, yb);
                let p11 = 画.取(xb, yb);
                let r = (((p00 >> 16) & 0xFF) + ((p10 >> 16) & 0xFF) + ((p01 >> 16) & 0xFF) + ((p11 >> 16) & 0xFF)) >> 2;
                let g = (((p00 >> 8) & 0xFF) + ((p10 >> 8) & 0xFF) + ((p01 >> 8) & 0xFF) + ((p11 >> 8) & 0xFF)) >> 2;
                let b = ((p00 & 0xFF) + (p10 & 0xFF) + (p01 & 0xFF) + (p11 & 0xFF)) >> 2;
                低[j * 低宽 + i] = 0xFF00_0000 | (r << 16) | (g << 8) | b;
                i += 1;
            }
            j += 1;
        }
    }
    // ---- 2) 三遍盒式模糊（低分辨率，半径按倍数换算） ----
    let 倒值 = 倒数((2 * r低 + 1) as u32);
    let mut 遍 = 0;
    while 遍 < 3 {
        横模糊(低, 低宽, i0, i1, j0, j1, r低, 倒值, 缓行p);
        纵模糊(低, 低宽, i0, i1, j0, j1, r低, 倒值, 缓列p);
        遍 += 1;
    }
    // ---- 3) 低分辨率调色：饱和度 + 亮度 + 着色 + 顶部柔光 + 底部压暗 ----
    let 色调 = 颜色::从ARGB(argb);
    let 饱 = 饱和度.clamp(0, 400);
    let 亮 = 亮度.clamp(0, 400);
    let 噪 = 噪点.min(255) as i32;
    let 饱f = 饱 as i64; // 百分比
    let 亮f = 亮 as i64;
    // 合并 饱和度→亮度 为「通道 + 亮度」两个 Q16 系数：
    // base = ch*(饱/100)*(亮/100) + lum*(1-饱/100)*(亮/100)，lum 为 Q8（>>8 得 0..255）。
    let 饱光 = (饱f * 亮f * 65536) / 10000; // 通道系数 Q16（可大于 65536）
    let 明度系 = ((100 - 饱f) * 亮f * 65536) / 10000; // lum(Q8) 系数 Q16（过饱和时为负）
    let a_t = ((argb >> 24) & 0xFF) as i64;
    let 反a = 255 - a_t;
    let ka = (反a * 65536) / 255; // tint：base 的权重 Q16
    let kta_r = ((色调.r as i64) * a_t * 65536) / 255; // tint 常数项 Q16
    let kta_g = ((色调.g as i64) * a_t * 65536) / 255;
    let kta_b = ((色调.b as i64) * a_t * 65536) / 255;
    let 高f = 低高 as i64;
    let mut j = j0;
    while j < j1 {
        let 顶光 = (26 * (低高 as i64 - 1 - j as i64)) / 高f; // 0..26
        let 底暗 = (18 * j as i64) / 高f; // 0..18
        let ks = ((255 - 顶光) * 65536) / 255;
        let kd = ((255 - 底暗) * 65536) / 255;
        // 行内合并系数：out = base*K + B（Q16），三通道共用 K。
        let k_内 = (ka * ks) >> 16;
        let kq = ((k_内 * kd) >> 16) as i32;
        let b_r = (((((kta_r * ks) >> 16) + 顶光 * 65536) * kd) >> 16) as i32;
        let b_g = (((((kta_g * ks) >> 16) + 顶光 * 65536) * kd) >> 16) as i32;
        let b_b = (((((kta_b * ks) >> 16) + 顶光 * 65536) * kd) >> 16) as i32;
        let 起 = j * 低宽;
        let mut i = i0;
        while i < i1 {
            let p = 低[起 + i];
            let mut r = ((p >> 16) & 0xFF) as i32;
            let mut g = ((p >> 8) & 0xFF) as i32;
            let mut b = (p & 0xFF) as i32;
            if 饱 != 100 || 亮 != 100 {
                let lum = r * 77 + g * 150 + b * 29; // Q8
                r = (((r as i64 * 饱光) + ((lum as i64 * 明度系) >> 8)) >> 16).clamp(0, 255) as i32;
                g = (((g as i64 * 饱光) + ((lum as i64 * 明度系) >> 8)) >> 16).clamp(0, 255) as i32;
                b = (((b as i64 * 饱光) + ((lum as i64 * 明度系) >> 8)) >> 16).clamp(0, 255) as i32;
            }
            let or = ((r * kq + b_r) >> 16).clamp(0, 255) as u32;
            let og = ((g * kq + b_g) >> 16).clamp(0, 255) as u32;
            let ob = ((b * kq + b_b) >> 16).clamp(0, 255) as u32;
            低[起 + i] = 0xFF00_0000 | (or << 16) | (og << 8) | ob;
            i += 1;
        }
        j += 1;
    }
    // ---- 4) 上采样合成：逐行垂直插值 → 逐像素水平插值 + 颗粒 + 抗锯齿 + 描边 ----
    let 插行 = 缓行p;
    let 描r = 236i32;
    let 描g = 244i32;
    let 描b = 255i32;
    let mut y = 区.1;
    while y < 区.3 {
        // 垂直插值：uy Q8，钳在已计算的低分辨率行范围内。
        let uy8 = ((((y - 盒y) * 2 + 1) << 7) >> 移) - 128;
        let iy0 = (uy8 >> 8).clamp(j0 as i32, j1 as i32 - 1) as usize;
        let iy1 = ((uy8 >> 8) + 1).clamp(j0 as i32, j1 as i32 - 1) as usize;
        let fy = (uy8 & 255) as i32;
        let fyc = 256 - fy;
        let 行0 = iy0 * 低宽;
        let 行1 = iy1 * 低宽;
        let mut k = i0;
        if fy == 0 {
            while k < i1 {
                插行[k] = 低[行0 + k];
                k += 1;
            }
        } else {
            while k < i1 {
                let a = 低[行0 + k];
                let b = 低[行1 + k];
                let r = ((((a >> 16) & 0xFF) as i32 * fyc + ((b >> 16) & 0xFF) as i32 * fy) >> 8) as u32;
                let g = ((((a >> 8) & 0xFF) as i32 * fyc + ((b >> 8) & 0xFF) as i32 * fy) >> 8) as u32;
                let bl = (((a & 0xFF) as i32 * fyc + (b & 0xFF) as i32 * fy) >> 8) as u32;
                插行[k] = 0xFF00_0000 | (r << 16) | (g << 8) | bl;
                k += 1;
            }
        }
        let 行内 = (y - 盒y).clamp(0, 盒高i - 1);
        let 边强 = (46 * (盒高i - 1 - 行内)) / 盒高i + 34; // 34..80
        // 顶部 3 行内高光（贴边反光，让上缘更"亮"）。
        let 顶晕 = match 行内 {
            1 => 22,
            2 => 12,
            3 => 5,
            _ => 0,
        };
        let mut x = 区.0;
        while x < 区.2 {
            // 水平插值：ux Q8，钳在已计算的低分辨率列范围内。
            let ux8 = ((((x - 盒x) * 2 + 1) << 7) >> 移) - 128;
            let ix0 = (ux8 >> 8).clamp(i0 as i32, i1 as i32 - 1) as usize;
            let ix1 = ((ux8 >> 8) + 1).clamp(i0 as i32, i1 as i32 - 1) as usize;
            let fx = (ux8 & 255) as i32;
            let fxc = 256 - fx;
            let a = 插行[ix0];
            let b = 插行[ix1];
            let mut or = ((((a >> 16) & 0xFF) as i32 * fxc + ((b >> 16) & 0xFF) as i32 * fx) >> 8) as i32;
            let mut og = ((((a >> 8) & 0xFF) as i32 * fxc + ((b >> 8) & 0xFF) as i32 * fx) >> 8) as i32;
            let mut ob = (((a & 0xFF) as i32 * fxc + (b & 0xFF) as i32 * fx) >> 8) as i32;
            // 单色细颗粒（同一亮度扰动加到三通道）。
            if 噪 > 0 {
                let n = (((哈希(x, y, 种子) & 0xFF) as i32 - 128) * 噪) >> 8;
                or += n;
                og += n;
                ob += n;
            }
            let 角 = 角块坐标(x, y, 盒x, 盒y, 盒宽i, 盒高i, 圆);
            if let Some((_, _, _)) = 角 {
                let dist16 = 圆角盒距离16(x, y, 盒x, 盒y, 盒宽i as u32, 盒高i as u32, 圆);
                let cov = 边覆盖(dist16);
                if cov <= 0 {
                    // 圆角外：不写，保留原像素。
                    x += 1;
                    continue;
                }
                if cov < 256 {
                    let 旧 = 画.取(x, y);
                    let c0 = cov as i32;
                    let ic = 256 - c0;
                    or = (or * c0 + ((旧 >> 16) & 0xFF) as i32 * ic) >> 8;
                    og = (og * c0 + ((旧 >> 8) & 0xFF) as i32 * ic) >> 8;
                    ob = (ob * c0 + (旧 & 0xFF) as i32 * ic) >> 8;
                }
                let 环 = 环覆盖(dist16 + 8, 16) * cov >> 8;
                if 环 > 0 {
                    let f = (边强 * 环) >> 8;
                    or += (描r - or) * f / 255;
                    og += (描g - og) * f / 255;
                    ob += (描b - ob) * f / 255;
                }
            } else if x == 盒x || x == 盒x + 盒宽i - 1 || y == 盒y || y == 盒y + 盒高i - 1 {
                let f = 边强;
                or += (描r - or) * f / 255;
                og += (描g - og) * f / 255;
                ob += (描b - ob) * f / 255;
            }
            if 顶晕 > 0 {
                or += (255 - or) * 顶晕 / 255;
                og += (255 - og) * 顶晕 / 255;
                ob += (255 - ob) * 顶晕 / 255;
            }
            画.设(
                x, y,
                0xFF00_0000
                    | ((or.clamp(0, 255) as u32) << 16)
                    | ((og.clamp(0, 255) as u32) << 8)
                    | ob.clamp(0, 255) as u32,
            );
            x += 1;
        }
        y += 1;
    }
    0
}
