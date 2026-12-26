//! 图像重采样：缩小用面积覆盖（盒式低通）抗锯齿，放大用双线性插值。
//!
//! 所有轴权重都是整数定点（放大固定 1/256，缩小按源像素覆盖面积精确加权），
//! 颜色按预乘 alpha 平均后再反预乘，透明图标的边缘不会出现暗边/白边。

/// 单轴抽头迭代器：对目标像素 `i` 给出 `(源坐标, 整数权重)`。
#[derive(Clone, Copy)]
pub struct 轴抽头 {
    放大: bool,
    i0: u32,
    i1: u32,
    w0: u32,
    w1: u32,
    idx: u8,
    b0: u64,
    b1: u64,
    step: u64,
    k: u32,
    k_end: u32,
}

impl 轴抽头 {
    /// `源长 > 0 && 目标长 > 0`；否则调用方不应构造。
    pub fn 新建(i: u32, 源长: u32, 目标长: u32) -> Self {
        if 目标长 >= 源长 {
            let p = if 目标长 == 0 {
                0
            } else {
                ((2 * i as u64 + 1) * 源长 as u64 * 256) / (2 * 目标长 as u64)
            };
            let p = p.saturating_sub(128).min((源长 as u64 - 1) * 256);
            let i0 = (p >> 8) as u32;
            let frac = (p & 255) as u32;
            let i1 = (i0 + 1).min(源长 - 1);
            Self {
                放大: true,
                i0,
                i1,
                w0: 256 - frac,
                w1: frac,
                idx: 0,
                b0: 0,
                b1: 0,
                step: 0,
                k: 0,
                k_end: 0,
            }
        } else {
            let d = 目标长 as u64;
            let s = 源长 as u64;
            let b0 = i as u64 * s;
            let b1 = (i as u64 + 1) * s;
            let k = (b0 / d) as u32;
            let k_end = (((b1 + d - 1) / d) as u32).min(源长);
            Self {
                放大: false,
                i0: 0,
                i1: 0,
                w0: 0,
                w1: 0,
                idx: 0,
                b0,
                b1,
                step: d,
                k,
                k_end,
            }
        }
    }

    /// 下一个抽头。权重恒 > 0；迭代次数有界。
    #[inline]
    pub fn 下一个(&mut self) -> Option<(u32, u32)> {
        if self.放大 {
            while self.idx < 2 {
                let t = self.idx;
                self.idx += 1;
                let (si, w) = if t == 0 {
                    (self.i0, self.w0)
                } else {
                    (self.i1, self.w1)
                };
                if w > 0 {
                    return Some((si, w));
                }
            }
            None
        } else {
            while self.k < self.k_end {
                let k = self.k;
                self.k += 1;
                let lo = self.b0.max(k as u64 * self.step);
                let hi = self.b1.min((k as u64 + 1) * self.step);
                if hi > lo {
                    return Some((k, (hi - lo) as u32));
                }
            }
            None
        }
    }
}

/// 对目标像素 `(tx, ty)` 做预乘 alpha 加权重采样，返回 0xAARRGGBB。
/// 调用方保证 `源.len() >= 源宽 * 源高`、`tx < 目宽`、`ty < 目高`、尺寸非 0。
#[inline]
pub fn 采样ARGB(
    源: &[u32],
    源宽: u32,
    源高: u32,
    tx: u32,
    ty: u32,
    目宽: u32,
    目高: u32,
) -> u32 {
    let mut 纵 = 轴抽头::新建(ty, 源高, 目高);
    let mut 权重和 = 0u64;
    let mut 和a = 0u64;
    let mut 和r = 0u64;
    let mut 和g = 0u64;
    let mut 和b = 0u64;
    while let Some((sy, wy)) = 纵.下一个() {
        let 行起 = sy as usize * 源宽 as usize;
        let mut 横 = 轴抽头::新建(tx, 源宽, 目宽);
        while let Some((sx, wx)) = 横.下一个() {
            let w = wy as u64 * wx as u64;
            权重和 += w;
            let p = 源[行起 + sx as usize];
            let a = (p >> 24) & 0xFF;
            if a != 0 {
                let aw = a as u64 * w;
                和a += aw;
                和r += ((p >> 16) & 0xFF) as u64 * aw;
                和g += ((p >> 8) & 0xFF) as u64 * aw;
                和b += (p & 0xFF) as u64 * aw;
            }
        }
    }
    if 权重和 == 0 || 和a == 0 {
        0
    } else {
        let a = ((和a + (权重和 >> 1)) / 权重和).min(255) as u32;
        if a == 0 {
            0
        } else {
            let r = ((和r + (和a >> 1)) / 和a).min(255) as u32;
            let g = ((和g + (和a >> 1)) / 和a).min(255) as u32;
            let b = ((和b + (和a >> 1)) / 和a).min(255) as u32;
            (a << 24) | (r << 16) | (g << 8) | b
        }
    }
}

/// 高质量缩放 ARGB（0xAARRGGBB）图像。预乘 alpha 平均，返回是否成功。
/// 同尺寸走整段拷贝；缩小抗锯齿，放大双线性。
pub fn 缩放ARGB(
    源: &[u32],
    源宽: u32,
    源高: u32,
    出: &mut [u32],
    目标宽: u32,
    目标高: u32,
) -> bool {
    if 源宽 == 0 || 源高 == 0 || 目标宽 == 0 || 目标高 == 0 {
        return false;
    }
    let 源数 = match (源宽 as usize).checked_mul(源高 as usize) {
        Some(n) if n > 0 && 源.len() >= n => n,
        _ => return false,
    };
    let 出数 = match (目标宽 as usize).checked_mul(目标高 as usize) {
        Some(n) if n > 0 && 出.len() >= n => n,
        _ => return false,
    };
    if 源宽 == 目标宽 && 源高 == 目标高 {
        出[..出数].copy_from_slice(&源[..源数]);
        return true;
    }
    let mut ty = 0u32;
    while ty < 目标高 {
        let mut tx = 0u32;
        while tx < 目标宽 {
            出[ty as usize * 目标宽 as usize + tx as usize] =
                采样ARGB(源, 源宽, 源高, tx, ty, 目标宽, 目标高);
            tx += 1;
        }
        ty += 1;
    }
    true
}
