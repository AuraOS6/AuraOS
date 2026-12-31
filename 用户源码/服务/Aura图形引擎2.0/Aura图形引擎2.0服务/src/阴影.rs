//! 阴影材质 —— 外阴影与内阴影的统一渲染器。
//!
//! 参照 Windows 11 / Android elevation / iOS shadow 的盒阴影语义：圆角矩形
//! 有符号距离场 + 模糊衰减；外阴影支持偏移、扩散与模糊，内阴影在盒内贴近
//! 边缘处向内衰减。纯整数运算，不依赖光栅器草稿区。

use super::工具::*;

/// 画阴影（`内` 非 0 为内阴影）。返回 0 成功，-1 参数非法。
pub fn 画阴影(
    基址: *mut u32, 宽: u32, 高: u32, 跨距: u32,
    盒x: i32, 盒y: i32, 盒宽: u32, 盒高: u32,
    圆角: u32, 偏移x: i32, 偏移y: i32, 扩散: i32, 模糊: u32, argb: u32,
    内: u32,
    裁剪x0: i32, 裁剪y0: i32, 裁剪x1: i32, 裁剪y1: i32,
) -> i32 {
    let Some(mut 画) = 画面::新建(基址, 宽, 高, 跨距, 裁剪x0, 裁剪y0, 裁剪x1, 裁剪y1) else {
        return -1;
    };
    if 盒宽 == 0 || 盒高 == 0 || ((argb >> 24) & 0xFF) == 0 || 画.空裁剪() {
        return 0;
    }
    let 模 = 模糊.min(64) as i32 * 16;
    if 内 != 0 {
        // 内阴影：把阴影源盒按偏移平移；盒内像素按它到源盒的距离衰减。
        let 区 = match 画.区域(盒x, 盒y, 盒宽, 盒高) {
            Some(v) => v,
            None => return 0,
        };
        let 源x = 盒x + 偏移x;
        let 源y = 盒y + 偏移y;
        let mut y = 区.1;
        while y < 区.3 {
            let mut x = 区.0;
            while x < 区.2 {
                let 外 = 边覆盖(圆角盒距离16(x, y, 盒x, 盒y, 盒宽, 盒高, 圆角 as i32));
                if 外 <= 0 {
                    x += 1;
                    continue;
                }
                let d = 圆角盒距离16(x, y, 源x, 源y, 盒宽, 盒高, 圆角 as i32);
                // 源盒内部(d<=0)不透暗；源盒外(d>0)按模糊过渡到满。
                let 深 = if d <= 0 {
                    0
                } else if 模 <= 0 {
                    256
                } else {
                    ((d.min(模 as i64) * 256) / 模 as i64) as i32
                };
                if 深 > 0 {
                    let 共 = (深 * 外) / 256;
                    画.叠色覆盖(x, y, argb, (共 * 255) / 256);
                }
                x += 1;
            }
            y += 1;
        }
        return 0;
    }
    // 外阴影：阴影盒 = 盒平移 + 扩散外扩；圆角随扩散同步。
    let 半短 = (盒宽.min(盒高) / 2) as i32;
    let 扩 = 扩散.clamp(-半短, 半短.max(0));
    let 影宽 = (盒宽 as i32 + 扩 * 2).max(0) as u32;
    let 影高 = (盒高 as i32 + 扩 * 2).max(0) as u32;
    if 影宽 == 0 || 影高 == 0 {
        return 0;
    }
    let 影x = 盒x + 偏移x - 扩;
    let 影y = 盒y + 偏移y - 扩;
    let 影圆 = (圆角 as i32 + 扩).max(0);
    let 外扩 = (模 / 16) + 1;
    let bx = 影x - 外扩;
    let by = 影y - 外扩;
    let bw = (影宽 as i32 + 外扩 * 2).max(0) as u32;
    let bh = (影高 as i32 + 外扩 * 2).max(0) as u32;
    let 区 = match 画.区域(bx, by, bw, bh) {
        Some(v) => v,
        None => return 0,
    };
    let mut y = 区.1;
    while y < 区.3 {
        let mut x = 区.0;
        while x < 区.2 {
            let d = 圆角盒距离16(x, y, 影x, 影y, 影宽, 影高, 影圆);
            let f = 阴影因子(d, 模 as i64);
            if f > 0 {
                画.叠色覆盖(x, y, argb, (f * 255) / 256);
            }
            x += 1;
        }
        y += 1;
    }
    0
}
