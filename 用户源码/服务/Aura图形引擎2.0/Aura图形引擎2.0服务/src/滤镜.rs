//! 图像滤镜 —— 对矩形区域做原地逐像素处理。
//!
//! 支持：灰度、反相、饱和度、亮度、对比度、色相旋转、棕褐（sepia）、着色混合。
//! 用于图标/缩略图着色、禁用态去色、区域调色等场景。纯整数运算。

use super::工具::*;

fn 转色相(r: i32, g: i32, b: i32) -> (i32, i32, i32) {
    let mx = r.max(g).max(b);
    let mn = r.min(g).min(b);
    let d = mx - mn;
    if d == 0 {
        return (0, 0, mx);
    }
    let s = if mx == 0 { 0 } else { (d * 255) / mx };
    let mut h = if mx == r {
        ((g - b) * 256) / d
    } else if mx == g {
        512 + ((b - r) * 256) / d
    } else {
        1024 + ((r - g) * 256) / d
    };
    h = h.rem_euclid(1536);
    (h, s, mx)
}

fn 由色相(h: i32, s: i32, v: i32) -> (i32, i32, i32) {
    if s <= 0 {
        return (v, v, v);
    }
    let 区 = (h.rem_euclid(1536) / 256).clamp(0, 5);
    let f = h.rem_euclid(1536) % 256;
    let p = (v * (255 - s)) / 255;
    let q = (v * (255 - (s * f) / 256)) / 255;
    let t = (v * (255 - (s * (256 - f)) / 256)) / 255;
    match 区 {
        0 => (v, t, p),
        1 => (q, v, p),
        2 => (p, v, t),
        3 => (p, q, v),
        4 => (t, p, v),
        _ => (v, p, q),
    }
}

/// 区域滤镜。`类型`：0 灰度 / 1 反相 / 2 饱和度 / 3 亮度 / 4 对比度 /
/// 5 色相旋转（度）/ 6 棕褐 / 7 着色（`argb` 为目标色，`参数` 为强度 0..255）。
/// 返回 0 成功，-1 参数非法。
pub fn 画滤镜(
    基址: *mut u32, 宽: u32, 高: u32, 跨距: u32,
    x: i32, y: i32, w: u32, h: u32,
    类型: u32, 参数: i32, argb: u32,
    裁剪x0: i32, 裁剪y0: i32, 裁剪x1: i32, 裁剪y1: i32,
) -> i32 {
    let Some(mut 画) = 画面::新建(基址, 宽, 高, 跨距, 裁剪x0, 裁剪y0, 裁剪x1, 裁剪y1) else {
        return -1;
    };
    if w == 0 || h == 0 || 画.空裁剪() {
        return 0;
    }
    let 区 = match 画.区域(x, y, w, h) {
        Some(v) => v,
        None => return 0,
    };
    let 参 = 参数.clamp(-4000, 4000);
    let 色调 = (argb >> 16) & 0xFF;
    let 色g = (argb >> 8) & 0xFF;
    let 色b = argb & 0xFF;
    let mut py = 区.1;
    while py < 区.3 {
        let mut px = 区.0;
        while px < 区.2 {
            let p = 画.取(px, py);
            let mut r = ((p >> 16) & 0xFF) as i32;
            let mut g = ((p >> 8) & 0xFF) as i32;
            let mut b = (p & 0xFF) as i32;
            match 类型 {
                0 => {
                    let lum = (r * 77 + g * 150 + b * 29) >> 8;
                    r = lum;
                    g = lum;
                    b = lum;
                }
                1 => {
                    r = 255 - r;
                    g = 255 - g;
                    b = 255 - b;
                }
                2 => {
                    let 度 = if 参 == 0 { 100 } else { 参 };
                    let lum = (r * 77 + g * 150 + b * 29) >> 8;
                    r = lum + (r - lum) * 度 / 100;
                    g = lum + (g - lum) * 度 / 100;
                    b = lum + (b - lum) * 度 / 100;
                }
                3 => {
                    let 度 = if 参 == 0 { 100 } else { 参 };
                    r = r * 度 / 100;
                    g = g * 度 / 100;
                    b = b * 度 / 100;
                }
                4 => {
                    let 度 = if 参 == 0 { 100 } else { 参 };
                    r = (r - 128) * 度 / 100 + 128;
                    g = (g - 128) * 度 / 100 + 128;
                    b = (b - 128) * 度 / 100 + 128;
                }
                5 => {
                    let (h, s, v) = 转色相(r, g, b);
                    // 度 → 0..1535 色相单位
                    let 移 = 参 * 1536 / 360;
                    let (nr, ng, nb) = 由色相(h + 移, s, v);
                    r = nr;
                    g = ng;
                    b = nb;
                }
                6 => {
                    let nr = (r * 393 + g * 769 + b * 189) / 1000;
                    let ng = (r * 349 + g * 686 + b * 168) / 1000;
                    let nb = (r * 272 + g * 534 + b * 131) / 1000;
                    r = nr;
                    g = ng;
                    b = nb;
                }
                7 => {
                    let k = if 参 == 0 { 255 } else { 参.clamp(0, 255) };
                    r = (r * (255 - k) + (色调 as i32) * k) / 255;
                    g = (g * (255 - k) + (色g as i32) * k) / 255;
                    b = (b * (255 - k) + (色b as i32) * k) / 255;
                }
                _ => {}
            }
            画.设(
                px, py,
                0xFF00_0000
                    | ((r.clamp(0, 255) as u32) << 16)
                    | ((g.clamp(0, 255) as u32) << 8)
                    | (b.clamp(0, 255) as u32),
            );
            px += 1;
        }
        py += 1;
    }
    0
}
