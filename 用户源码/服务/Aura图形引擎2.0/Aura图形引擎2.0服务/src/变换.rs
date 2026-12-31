//! 变换与图层 —— 任意仿射变换贴图（缩放/旋转/镜像 + 双线性采样）与离屏图层贴图
//! （缩放 + 组不透明度 + 混合模式，用于缩略图与窗口/图层合成）。

use super::工具::*;

/// 双线性采样 BGRA 源图（像素越界视为透明），返回加权后的 (r, g, b, a) 与权重和。
#[inline]
fn 采样双线性(
    源: *const u8, 源宽: u32, 源高: u32, x_q8: i64, y_q8: i64,
) -> (i64, i64, i64, i64) {
    let tx = x_q8 - 128;
    let ty = y_q8 - 128;
    let x0 = tx >> 8;
    let y0 = ty >> 8;
    let fx = (tx & 255) as i64;
    let fy = (ty & 255) as i64;
    let mut 和a = 0i64;
    let mut 和r = 0i64;
    let mut 和g = 0i64;
    let mut 和b = 0i64;
    let 权 = [((256 - fx) * (256 - fy)), (fx * (256 - fy)), ((256 - fx) * fy), (fx * fy)];
    let 点 = [(x0, y0), (x0 + 1, y0), (x0, y0 + 1), (x0 + 1, y0 + 1)];
    let mut k = 0usize;
    while k < 4 {
        let (sx, sy) = 点[k];
        let w = 权[k];
        if w > 0 && sx >= 0 && sy >= 0 && sx < 源宽 as i64 && sy < 源高 as i64 {
            let si = (sy as usize * 源宽 as usize + sx as usize) * 4;
            unsafe {
                let a = *源.add(si + 3) as i64;
                if a != 0 {
                    let aw = a * w;
                    和a += aw;
                    和b += *源.add(si) as i64 * aw;
                    和g += *源.add(si + 1) as i64 * aw;
                    和r += *源.add(si + 2) as i64 * aw;
                }
            }
        }
        k += 1;
    }
    let _ = 源高;
    (和r, 和g, 和b, 和a)
}

/// 任意仿射变换贴图：源图以 `中心` 为中心，按 `缩放百分`（100=原大）、
/// `旋转十分度`（0.1 度）、镜像标志绘制到帧缓冲（双线性采样，透明处不画）。
/// 返回 0 成功，-1 参数非法。
pub fn 画变换位图(
    基址: *mut u32, 宽: u32, 高: u32, 跨距: u32,
    裁剪x0: i32, 裁剪y0: i32, 裁剪x1: i32, 裁剪y1: i32,
    源: *const u8, 源宽: u32, 源高: u32,
    中心x: i32, 中心y: i32,
    缩放百分: i32, 旋转十分度: i32, 翻横: u32, 翻纵: u32,
) -> i32 {
    let Some(mut 画) = 画面::新建(基址, 宽, 高, 跨距, 裁剪x0, 裁剪y0, 裁剪x1, 裁剪y1) else {
        return -1;
    };
    if 源.is_null() || 源宽 == 0 || 源高 == 0 || 画.空裁剪() {
        return 0;
    }
    let 缩 = 缩放百分.clamp(-1600, 1600);
    if 缩 == 0 {
        return 0;
    }
    let sn = 正弦10(旋转十分度) as i64;
    let cs = 余弦10(旋转十分度) as i64;
    let 半 = ((源宽 as i64 + 源高 as i64) * 缩.abs() as i64) / 200 + 4;
    let 区 = match 画.区域(
        中心x - 半 as i32, 中心y - 半 as i32,
        (半 * 2) as u32, (半 * 2) as u32,
    ) {
        Some(v) => v,
        None => return 0,
    };
    let 源中x = 源宽 as i64 * 128;
    let 源中y = 源高 as i64 * 128;
    let mut y = 区.1;
    while y < 区.3 {
        let dy = (2 * y as i64 + 1 - 2 * 中心y as i64) * 128;
        let mut x = 区.0;
        while x < 区.2 {
            let dx = (2 * x as i64 + 1 - 2 * 中心x as i64) * 128;
            // 逆旋转（正向为顺时针）后再除以缩放
            let u = (dx * cs + dy * sn) / 1_000_000;
            let v = (-dx * sn + dy * cs) / 1_000_000;
            let mut sx = 源中x + (u * 100) / 缩 as i64;
            let mut sy = 源中y + (v * 100) / 缩 as i64;
            if 翻横 != 0 {
                sx = 2 * 源中x - sx;
            }
            if 翻纵 != 0 {
                sy = 2 * 源中y - sy;
            }
            if sx < 0 || sy < 0 || sx >= 源宽 as i64 * 256 || sy >= 源高 as i64 * 256 {
                x += 1;
                continue;
            }
            let (和r, 和g, 和b, 和a) = 采样双线性(源, 源宽, 源高, sx, sy);
            if 和a > 0 {
                let a = (和a / 65536).clamp(0, 255);
                let r = (和r / 和a).clamp(0, 255);
                let g = (和g / 和a).clamp(0, 255);
                let bb = (和b / 和a).clamp(0, 255);
                let argb = ((a as u32) << 24) | ((r as u32) << 16) | ((g as u32) << 8) | bb as u32;
                画.叠色覆盖(x, y, argb, 255);
            }
            x += 1;
        }
        y += 1;
    }
    0
}

/// 离屏图层贴图：把 ARGB 源图缩放到目标矩形，叠加组不透明度与混合模式。
/// 用于缩略图、图层合成与截图贴屏。返回 0 成功，-1 参数非法。
pub fn 画图层(
    基址: *mut u32, 宽: u32, 高: u32, 跨距: u32,
    目标x: i32, 目标y: i32, 目标宽: u32, 目标高: u32,
    源: *const u32, 源宽: u32, 源高: u32, 源跨距: u32,
    不透明度: u32, 模式: u32,
    裁剪x0: i32, 裁剪y0: i32, 裁剪x1: i32, 裁剪y1: i32,
) -> i32 {
    let Some(mut 画) = 画面::新建(基址, 宽, 高, 跨距, 裁剪x0, 裁剪y0, 裁剪x1, 裁剪y1) else {
        return -1;
    };
    if 目标宽 == 0 || 目标高 == 0 || 源.is_null() || 源宽 == 0 || 源高 == 0 || 不透明度 == 0 || 画.空裁剪() {
        return 0;
    }
    let 区 = match 画.区域(目标x, 目标y, 目标宽, 目标高) {
        Some(v) => v,
        None => return 0,
    };
    let 不 = 不透明度.min(255);
    let 跨 = 源跨距.max(源宽) as usize;
    let mut y = 区.1;
    while y < 区.3 {
        let sy = (((y - 目标y) as u64 * 源高 as u64) / 目标高 as u64).min(源高 as u64 - 1) as usize;
        let mut x = 区.0;
        while x < 区.2 {
            let sx = (((x - 目标x) as u64 * 源宽 as u64) / 目标宽 as u64).min(源宽 as u64 - 1) as usize;
            let s = unsafe { *源.add(sy * 跨 + sx) };
            let mut a = (s >> 24) & 0xFF;
            if a == 0 {
                x += 1;
                continue;
            }
            if 不 < 255 {
                a = (a * 不) / 255;
            }
            let argb = (a << 24) | (s & 0x00FF_FFFF);
            画.叠色模式(x, y, argb, 模式, 255);
            x += 1;
        }
        y += 1;
    }
    0
}
