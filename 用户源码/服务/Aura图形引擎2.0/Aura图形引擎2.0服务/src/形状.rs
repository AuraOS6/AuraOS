//! 形状与图案 —— 通用 SDF 形状填充/描边（矩形、圆角矩形、圆、椭圆、胶囊）与图案平铺。

use super::工具::*;

/// 各形状的有符号距离（单位 1/16 像素）。
/// `类型`：0 矩形 / 1 圆角矩形（`参数`=圆角）/ 2 圆 / 3 椭圆 / 4 胶囊（`参数`=圆角，0=半高）。
fn 形状距离16(类型: u32, x: i32, y: i32, 盒x: i32, 盒y: i32, 盒宽: u32, 盒高: u32, 参数: u32) -> i64 {
    match 类型 {
        3 => 椭圆距离16(x, y, 盒x, 盒y, 盒宽, 盒高),
        0 => 圆角盒距离16(x, y, 盒x, 盒y, 盒宽, 盒高, 0),
        1 => 圆角盒距离16(x, y, 盒x, 盒y, 盒宽, 盒高, 参数 as i32),
        2 => 圆角盒距离16(x, y, 盒x, 盒y, 盒宽, 盒高, (盒宽.min(盒高) / 2) as i32),
        4 => {
            let 默认 = (盒宽.min(盒高) / 2) as i32;
            let r = if 参数 == 0 { 默认 } else { (参数 as i32).min(默认) };
            圆角盒距离16(x, y, 盒x, 盒y, 盒宽, 盒高, r)
        }
        _ => 圆角盒距离16(x, y, 盒x, 盒y, 盒宽, 盒高, 0),
    }
}

/// 通用形状：`线宽` 为 0 时填充，否则描边（线宽居中于轮廓）。
/// 返回 0 成功，-1 参数非法。
pub fn 画形状(
    基址: *mut u32, 宽: u32, 高: u32, 跨距: u32,
    类型: u32, 盒x: i32, 盒y: i32, 盒宽: u32, 盒高: u32,
    参数: u32, 线宽: u32, argb: u32,
    裁剪x0: i32, 裁剪y0: i32, 裁剪x1: i32, 裁剪y1: i32,
) -> i32 {
    let Some(mut 画) = 画面::新建(基址, 宽, 高, 跨距, 裁剪x0, 裁剪y0, 裁剪x1, 裁剪y1) else {
        return -1;
    };
    if 盒宽 == 0 || 盒高 == 0 || ((argb >> 24) & 0xFF) == 0 || 画.空裁剪() {
        return 0;
    }
    let 伸 = if 线宽 > 0 { (线宽 as i32) / 2 + 2 } else { 0 };
    let 区 = match 画.区域(盒x - 伸, 盒y - 伸, 盒宽 + (伸 * 2) as u32, 盒高 + (伸 * 2) as u32) {
        Some(v) => v,
        None => return 0,
    };
    let 宽16 = 线宽 as i64 * 16;
    let mut y = 区.1;
    while y < 区.3 {
        let mut x = 区.0;
        while x < 区.2 {
            let d = 形状距离16(类型, x, y, 盒x, 盒y, 盒宽, 盒高, 参数);
            let cov = if 线宽 > 0 { 环覆盖(d, 宽16) } else { 边覆盖(d) };
            if cov > 0 {
                画.叠色覆盖(x, y, argb, (cov * 255) / 256);
            }
            x += 1;
        }
        y += 1;
    }
    0
}

/// 图案平铺：把 `源`（源宽 × 源高 的 B,G,R,A 位图）从盒左上角按偏移平铺铺满盒。
/// 返回 0 成功，-1 参数非法。
pub fn 画图案(
    基址: *mut u32, 宽: u32, 高: u32, 跨距: u32,
    盒x: i32, 盒y: i32, 盒宽: u32, 盒高: u32,
    源: *const u8, 源宽: u32, 源高: u32,
    偏移x: i32, 偏移y: i32, 不透明度: u32,
    裁剪x0: i32, 裁剪y0: i32, 裁剪x1: i32, 裁剪y1: i32,
) -> i32 {
    let Some(mut 画) = 画面::新建(基址, 宽, 高, 跨距, 裁剪x0, 裁剪y0, 裁剪x1, 裁剪y1) else {
        return -1;
    };
    if 盒宽 == 0 || 盒高 == 0 || 源.is_null() || 源宽 == 0 || 源高 == 0 || 不透明度 == 0 || 画.空裁剪() {
        return 0;
    }
    let 区 = match 画.区域(盒x, 盒y, 盒宽, 盒高) {
        Some(v) => v,
        None => return 0,
    };
    let 覆 = (不透明度.min(255) * 255 / 255) as i32;
    let mut y = 区.1;
    while y < 区.3 {
        let sy = (((y - 盒y + 偏移y) as i64).rem_euclid(源高 as i64)) as usize;
        let mut x = 区.0;
        while x < 区.2 {
            let sx = (((x - 盒x + 偏移x) as i64).rem_euclid(源宽 as i64)) as usize;
            let i = (sy * 源宽 as usize + sx) * 4;
            unsafe {
                let a = *源.add(i + 3) as u32;
                if a != 0 {
                    let b = *源.add(i) as u32;
                    let g = *源.add(i + 1) as u32;
                    let r = *源.add(i + 2) as u32;
                    let argb = (a << 24) | (r << 16) | (g << 8) | b;
                    画.叠色覆盖(x, y, argb, 覆);
                }
            }
            x += 1;
        }
        y += 1;
    }
    0
}
