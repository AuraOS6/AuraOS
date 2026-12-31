//! 混合与噪声 —— 混合模式矩形叠加、颗粒噪声与抖动（消除渐变色带）。

use super::工具::*;

/// 以指定混合模式在矩形内叠加纯色。`模式` 见 [`混合通道`]：
/// 0 常规 / 1 正片叠底 / 2 滤色 / 3 叠加 / 4 柔光 / 5 相加 / 6 差值。
pub fn 画混合矩形(
    基址: *mut u32, 宽: u32, 高: u32, 跨距: u32,
    盒x: i32, 盒y: i32, 盒宽: u32, 盒高: u32,
    argb: u32, 模式: u32,
    裁剪x0: i32, 裁剪y0: i32, 裁剪x1: i32, 裁剪y1: i32,
) -> i32 {
    let Some(mut 画) = 画面::新建(基址, 宽, 高, 跨距, 裁剪x0, 裁剪y0, 裁剪x1, 裁剪y1) else {
        return -1;
    };
    if 盒宽 == 0 || 盒高 == 0 || ((argb >> 24) & 0xFF) == 0 || 画.空裁剪() {
        return 0;
    }
    let 区 = match 画.区域(盒x, 盒y, 盒宽, 盒高) {
        Some(v) => v,
        None => return 0,
    };
    let mut y = 区.1;
    while y < 区.3 {
        let mut x = 区.0;
        while x < 区.2 {
            画.叠色模式(x, y, argb, 模式, 255);
            x += 1;
        }
        y += 1;
    }
    0
}

/// 颗粒噪声 / 抖动。`模式`：0 颗粒（彩色颗粒，`强度` 0..255），1 抖动（±强度 LSB）。
pub fn 画噪点(
    基址: *mut u32, 宽: u32, 高: u32, 跨距: u32,
    盒x: i32, 盒y: i32, 盒宽: u32, 盒高: u32,
    强度: u32, 种子: u32, 模式: u32,
    裁剪x0: i32, 裁剪y0: i32, 裁剪x1: i32, 裁剪y1: i32,
) -> i32 {
    let Some(mut 画) = 画面::新建(基址, 宽, 高, 跨距, 裁剪x0, 裁剪y0, 裁剪x1, 裁剪y1) else {
        return -1;
    };
    if 盒宽 == 0 || 盒高 == 0 || 强度 == 0 || 画.空裁剪() {
        return 0;
    }
    let 区 = match 画.区域(盒x, 盒y, 盒宽, 盒高) {
        Some(v) => v,
        None => return 0,
    };
    let mut y = 区.1;
    while y < 区.3 {
        let mut x = 区.0;
        while x < 区.2 {
            let p = 画.取(x, y);
            let h = 哈希(x, y, 种子);
            let mut r = ((p >> 16) & 0xFF) as i32;
            let mut g = ((p >> 8) & 0xFF) as i32;
            let mut b = (p & 0xFF) as i32;
            if 模式 == 1 {
                let 基 = 强度.clamp(1, 8) as i32;
                let 范 = (基 * 2 + 1) as u32;
                r += (h % 范) as i32 - 基;
                g += ((h >> 8) % 范) as i32 - 基;
                b += ((h >> 16) % 范) as i32 - 基;
            } else {
                let 幅 = 强度.min(255) as i32;
                r += (((h & 0xFF) as i32) - 128) * 幅 / 128;
                g += ((((h >> 8) & 0xFF) as i32) - 128) * 幅 / 128;
                b += ((((h >> 16) & 0xFF) as i32) - 128) * 幅 / 128;
            }
            画.设(
                x, y,
                0xFF00_0000
                    | ((r.clamp(0, 255) as u32) << 16)
                    | ((g.clamp(0, 255) as u32) << 8)
                    | (b.clamp(0, 255) as u32),
            );
            x += 1;
        }
        y += 1;
    }
    0
}
