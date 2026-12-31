//! 渐变材质 —— 多色标线性 / 径向 / 角度（锥形）渐变，圆角填充与圆角描边统一实现。
//!
//! 调用方传入色标表（ARGB 数组 + 位置数组，位置 0..=4096 表示 0%..100%），
//! 模块按像素求参数 t 后在色标间线性插值，并用圆角盒有符号距离做 1px 抗锯齿。

use super::工具::*;

const 最大色标: usize = 8;

fn 取渐变色(
    t: i32, 色表: &[u32; 最大色标], 偏表: &[u16; 最大色标], n: usize,
) -> u32 {
    let t = t.clamp(0, 4096);
    if t <= 偏表[0] as i32 {
        return 色表[0];
    }
    if t >= 偏表[n - 1] as i32 {
        return 色表[n - 1];
    }
    let mut i = 0;
    while i + 1 < n {
        let a = 偏表[i] as i32;
        let b = 偏表[i + 1] as i32;
        if t >= a && t <= b {
            if b <= a {
                return 色表[i + 1];
            }
            let k = t - a;
            let d = b - a;
            let c0 = 色表[i];
            let c1 = 色表[i + 1];
            let 混 = |s: u32, e: u32| -> u32 {
                (s as i32 + ((e as i32 - s as i32) * k) / d).clamp(0, 255) as u32
            };
            let a0 = (c0 >> 24) & 0xFF;
            let a1 = (c1 >> 24) & 0xFF;
            let r = 混((c0 >> 16) & 0xFF, (c1 >> 16) & 0xFF);
            let g = 混((c0 >> 8) & 0xFF, (c1 >> 8) & 0xFF);
            let b = 混(c0 & 0xFF, c1 & 0xFF);
            let a = 混(a0, a1);
            return (a << 24) | (r << 16) | (g << 8) | b;
        }
        i += 1;
    }
    色表[n - 1]
}

/// 求某像素在渐变场里的 t（0..=4096）。
#[inline]
fn 渐变参数(
    x: i32, y: i32, 盒x: i32, 盒y: i32, 盒宽: u32, 盒高: u32,
    模式: u32, 角度: u16,
) -> i32 {
    let 宽 = 盒宽 as i64;
    let 高 = 盒高 as i64;
    let dx2 = (2 * x as i64 + 1) - (2 * 盒x as i64 + 宽); // 半像素单位
    let dy2 = (2 * y as i64 + 1) - (2 * 盒y as i64 + 高);
    match 模式 {
        1 => {
            // 径向：从盒中心到四角归一化
            let dist = 整数开方((dx2 * dx2 + dy2 * dy2).max(0) as u64) as i64;
            let maxd = 整数开方((宽 * 宽 + 高 * 高).max(1) as u64) as i64;
            ((dist * 4096) / maxd.max(1)).clamp(0, 4096) as i32
        }
        2 => {
            // 角度（锥形）：0 度处起按顺时针扫一圈
            let ang = 反正切10(dy2, dx2);
            let rel = (ang - (角度 as i32).rem_euclid(3600)).rem_euclid(3600);
            ((rel as i64 * 4096) / 3600).clamp(0, 4096) as i32
        }
        _ => {
            // 线性：0 度 = 从左到右，顺时针增长；按投影范围归一化
            let a = (角度 as i32).rem_euclid(3600);
            let sn = 正弦10(a) as i64;
            let cs = 余弦10(a) as i64;
            let dot = dx2 * cs + dy2 * sn;
            let ext = 宽 * cs.abs() + 高 * sn.abs();
            if ext <= 0 {
                return 2048;
            }
            (((dot + ext) * 4096) / (2 * ext)).clamp(0, 4096) as i32
        }
    }
}

/// 画渐变圆角矩形（描边为 0）或渐变圆角描边（描边非 0，`线宽` 居中于盒边）。
/// 返回 0 成功，-1 参数非法。
pub fn 画渐变(
    基址: *mut u32, 宽: u32, 高: u32, 跨距: u32,
    盒x: i32, 盒y: i32, 盒宽: u32, 盒高: u32,
    圆角: u32, 模式: u32, 角度: u16,
    色标: *const u32, 偏移: *const u16, 色标数: u32,
    描边: u32, 线宽: u32,
    裁剪x0: i32, 裁剪y0: i32, 裁剪x1: i32, 裁剪y1: i32,
) -> i32 {
    let Some(mut 画) = 画面::新建(基址, 宽, 高, 跨距, 裁剪x0, 裁剪y0, 裁剪x1, 裁剪y1) else {
        return -1;
    };
    if 盒宽 == 0 || 盒高 == 0 || 画.空裁剪() {
        return 0;
    }
    if 色标.is_null() || 偏移.is_null() || 色标数 < 2 || 描边 != 0 && 线宽 == 0 {
        return -1;
    }
    let n = (色标数 as usize).min(最大色标);
    let mut 色表 = [0u32; 最大色标];
    let mut 偏表 = [0u16; 最大色标];
    let mut i = 0usize;
    let mut 上一偏 = 0i32;
    while i < n {
        let mut p = unsafe { *偏移.add(i) };
        if p as i32 > 4096 {
            p = 4096;
        }
        if (p as i32) < 上一偏 {
            p = 上一偏 as u16;
        }
        上一偏 = p as i32;
        偏表[i] = p;
        色表[i] = unsafe { *色标.add(i) };
        i += 1;
    }
    // 描边向外伸出 线宽/2，区域相应外扩。
    let 伸 = if 描边 != 0 { (线宽 as i32) / 2 + 2 } else { 0 };
    let 区 = match 画.区域(盒x - 伸, 盒y - 伸, 盒宽 + (伸 * 2) as u32, 盒高 + (伸 * 2) as u32) {
        Some(v) => v,
        None => return 0,
    };
    let 圆 = 圆角 as i32;
    let mut y = 区.1;
    while y < 区.3 {
        let mut x = 区.0;
        while x < 区.2 {
            let d = 圆角盒距离16(x, y, 盒x, 盒y, 盒宽, 盒高, 圆);
            let cov = if 描边 != 0 {
                环覆盖(d, 线宽 as i64 * 16)
            } else {
                边覆盖(d)
            };
            if cov > 0 {
                let t = 渐变参数(x, y, 盒x, 盒y, 盒宽, 盒高, 模式, 角度);
                let c = 取渐变色(t, &色表, &偏表, n);
                画.叠色覆盖(x, y, c, (cov * 255) / 256);
            }
            x += 1;
        }
        y += 1;
    }
    0
}
