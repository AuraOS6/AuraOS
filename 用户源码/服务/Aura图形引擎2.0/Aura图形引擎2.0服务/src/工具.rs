//! 材质/效果模块共用工具：帧画面视图、圆角盒有符号距离、整数三角与伪随机、混合模式。
//!
//! 全部为整数运算（AuraOS 用户态在 `-msoft-float -mno-80387` 下编译，禁浮点）。

use super::校验缓冲;

/// 帧缓冲视图：像素 + 屏幕尺寸 + 已夹到屏幕内的裁剪矩形。
pub struct 画面<'a> {
    pub 像: &'a mut [u32],
    pub 跨距: u32,
    pub 宽: i32,
    pub 高: i32,
    pub 裁剪x0: i32,
    pub 裁剪y0: i32,
    pub 裁剪x1: i32,
    pub 裁剪y1: i32,
}

impl<'a> 画面<'a> {
    pub fn 新建(
        基址: *mut u32, 宽: u32, 高: u32, 跨距: u32,
        裁剪x0: i32, 裁剪y0: i32, 裁剪x1: i32, 裁剪y1: i32,
    ) -> Option<Self> {
        let 总 = 校验缓冲(基址, 宽, 高, 跨距)?;
        let 像 = unsafe { core::slice::from_raw_parts_mut(基址, 总) };
        let 宽i = 宽 as i32;
        let 高i = 高 as i32;
        Some(Self {
            像, 跨距,
            宽: 宽i,
            高: 高i,
            裁剪x0: 裁剪x0.clamp(0, 宽i),
            裁剪y0: 裁剪y0.clamp(0, 高i),
            裁剪x1: 裁剪x1.clamp(0, 宽i),
            裁剪y1: 裁剪y1.clamp(0, 高i),
        })
    }

    #[inline]
    pub fn 空裁剪(&self) -> bool {
        self.裁剪x1 <= self.裁剪x0 || self.裁剪y1 <= self.裁剪y0
    }

    /// 矩形与裁剪区/屏幕求交。
    #[inline]
    pub fn 区域(&self, x: i32, y: i32, w: u32, h: u32) -> Option<(i32, i32, i32, i32)> {
        if w == 0 || h == 0 {
            return None;
        }
        let x0 = x.max(self.裁剪x0);
        let y0 = y.max(self.裁剪y0);
        let x1 = (x as i64 + w as i64).min(self.裁剪x1 as i64) as i32;
        let y1 = (y as i64 + h as i64).min(self.裁剪y1 as i64) as i32;
        if x1 <= x0 || y1 <= y0 {
            None
        } else {
            Some((x0, y0, x1, y1))
        }
    }

    #[inline]
    pub fn 取(&self, x: i32, y: i32) -> u32 {
        self.像[y as usize * self.跨距 as usize + x as usize]
    }

    #[inline]
    pub fn 设(&mut self, x: i32, y: i32, v: u32) {
        self.像[y as usize * self.跨距 as usize + x as usize] = v;
    }

    /// 以 source-over 叠一个 ARGB 颜色，`覆盖` 是 0..=255 的附加覆盖率（抗锯齿/阴影衰减）。
    #[inline]
    pub fn 叠色覆盖(&mut self, x: i32, y: i32, argb: u32, 覆盖: i32) {
        if 覆盖 <= 0 {
            return;
        }
        let a0 = ((argb >> 24) & 0xFF) as i32;
        if a0 == 0 {
            return;
        }
        let a = if 覆盖 >= 255 { a0 } else { (a0 * 覆盖 + 127) / 255 };
        if a <= 0 {
            return;
        }
        let s = argb;
        let 旧 = self.取(x, y);
        if a >= 255 {
            self.设(x, y, 0xFF00_0000 | (s & 0x00FF_FFFF));
            return;
        }
        let 反 = 255 - a;
        let r = (((s >> 16) & 0xFF) as i32 * a + ((旧 >> 16) & 0xFF) as i32 * 反) / 255;
        let g = (((s >> 8) & 0xFF) as i32 * a + ((旧 >> 8) & 0xFF) as i32 * 反) / 255;
        let b = ((s & 0xFF) as i32 * a + (旧 & 0xFF) as i32 * 反) / 255;
        self.设(x, y, 0xFF00_0000 | ((r as u32) << 16) | ((g as u32) << 8) | b as u32);
    }

    /// 以指定混合模式叠一个 ARGB 颜色（`覆盖` 附加覆盖率 0..=255）。
    #[inline]
    pub fn 叠色模式(&mut self, x: i32, y: i32, argb: u32, 模式: u32, 覆盖: i32) {
        if 覆盖 <= 0 {
            return;
        }
        let a0 = ((argb >> 24) & 0xFF) as i32;
        if a0 == 0 {
            return;
        }
        let a = if 覆盖 >= 255 { a0 } else { (a0 * 覆盖 + 127) / 255 };
        if a <= 0 {
            return;
        }
        if 模式 == 0 {
            self.叠色覆盖(x, y, argb, 覆盖);
            return;
        }
        let 旧 = self.取(x, y);
        let sr = ((argb >> 16) & 0xFF) as i32;
        let sg = ((argb >> 8) & 0xFF) as i32;
        let sb = (argb & 0xFF) as i32;
        let dr = ((旧 >> 16) & 0xFF) as i32;
        let dg = ((旧 >> 8) & 0xFF) as i32;
        let db = (旧 & 0xFF) as i32;
        let br = 混合通道(模式, dr, sr);
        let bg = 混合通道(模式, dg, sg);
        let bb = 混合通道(模式, db, sb);
        let 反 = 255 - a;
        let r = (br * a + dr * 反) / 255;
        let g = (bg * a + dg * 反) / 255;
        let b = (bb * a + db * 反) / 255;
        self.设(x, y, 0xFF00_0000 | ((r as u32) << 16) | ((g as u32) << 8) | b as u32);
    }
}

/// 64 位整数开方（逐位试商）。
pub fn 整数开方(v: u64) -> u64 {
    let mut 余 = v;
    let mut 果: u64 = 0;
    let mut 位: u64 = 1u64 << 62;
    while 位 > 余 {
        位 >>= 2;
    }
    while 位 != 0 {
        if 余 >= 果 + 位 {
            余 -= 果 + 位;
            果 = (果 >> 1) + 位;
        } else {
            果 >>= 1;
        }
        位 >>= 2;
    }
    果
}

/// 圆角盒有符号距离（单位 1/16 像素，负数在形状内）。像素中心 (x+0.5, y+0.5)。
pub fn 圆角盒距离16(x: i32, y: i32, 盒x: i32, 盒y: i32, 盒宽: u32, 盒高: u32, 圆角: i32) -> i64 {
    let 宽 = 盒宽 as i64;
    let 高 = 盒高 as i64;
    let cx16 = (2 * 盒x as i64 + 宽) * 8;
    let cy16 = (2 * 盒y as i64 + 高) * 8;
    let px16 = x as i64 * 16 + 8;
    let py16 = y as i64 * 16 + 8;
    let hw16 = 宽 * 8;
    let hh16 = 高 * 8;
    let rmax = (宽.min(高) / 2).max(0);
    let r16 = (圆角 as i64).clamp(0, rmax) * 16;
    let dx = (px16 - cx16).abs() - (hw16 - r16);
    let dy = (py16 - cy16).abs() - (hh16 - r16);
    let ox = if dx > 0 { dx } else { 0 };
    let oy = if dy > 0 { dy } else { 0 };
    let out = 整数开方((ox * ox + oy * oy) as u64) as i64;
    let m = if dx > dy { dx } else { dy };
    let inside = if m < 0 { m } else { 0 };
    out + inside - r16
}

/// 椭圆有符号距离（单位 1/16 像素，负数在椭圆内）。盒是椭圆外接矩形。
pub fn 椭圆距离16(x: i32, y: i32, 盒x: i32, 盒y: i32, 盒宽: u32, 盒高: u32) -> i64 {
    let 宽 = 盒宽 as i64;
    let 高 = 盒高 as i64;
    if 宽 <= 0 || 高 <= 0 {
        return 1 << 20;
    }
    let cx16 = (2 * 盒x as i64 + 宽) * 8;
    let cy16 = (2 * 盒y as i64 + 高) * 8;
    let rx = 宽 * 8;
    let ry = 高 * 8;
    let dx = x as i64 * 16 + 8 - cx16;
    let dy = y as i64 * 16 + 8 - cy16;
    // q = (dx/rx)² + (dy/ry)²，缩放 65536；q=65536 表示正好在椭圆边界。
    let q = (dx * dx * 65536) / (rx * rx) + (dy * dy * 65536) / (ry * ry);
    let f = 整数开方((q.max(1) as u64) * 65536) as i64; // f = sqrt(q)*256
    let 最短 = rx.min(ry);
    (f - 65536) * 最短 / 65536
}

/// 有符号距离 → 1 像素抗锯齿覆盖率（0..=256）。
#[inline]
pub fn 边覆盖(dist16: i64) -> i32 {
    (8 - dist16).clamp(0, 16) as i32 * 16
}

/// 阴影衰减：形状内(d<=0)为满，窗外按 模糊 像素线性衰减（返回 0..=256）。
#[inline]
pub fn 阴影因子(dist16: i64, 模糊16: i64) -> i32 {
    if dist16 <= 0 {
        return 256;
    }
    if 模糊16 <= 0 {
        return 0;
    }
    let f = (模糊16 - dist16).clamp(0, 模糊16);
    ((f * 256) / 模糊16) as i32
}

/// 描边环覆盖率：线宽居中于轮廓（|d| < 宽/2 为实，边缘 1px 抗锯齿），返回 0..=256。
#[inline]
pub fn 环覆盖(dist16: i64, 宽16: i64) -> i32 {
    let ad = dist16.abs() - 宽16 / 2;
    (8 - ad).clamp(0, 16) as i32 * 16
}

/// 正弦（角度单位 0.1°，返回 1_000_000 倍）。Bhaskara 整数近似。
pub fn 正弦10(角度x10: i32) -> i32 {
    let mut a = 角度x10.rem_euclid(3600);
    let mut 负 = false;
    if a >= 1800 {
        a -= 1800;
        负 = true;
    }
    if a > 900 {
        a = 1800 - a;
    }
    // 0..=900 (0..90°)，毫弧度近似：0.1° = 1.745 mrad
    let rad = (a as i64 * 1745) / 1000;
    let p: i64 = 3142;
    if rad <= 0 {
        return 0;
    }
    if rad >= p {
        return 0;
    }
    let t = rad * (p - rad);
    let 分母 = 5 * p * p - 4 * t;
    let v = if 分母 != 0 { (16 * t * 1_000_000) / 分母 } else { 0 };
    let v = v.clamp(0, 1_000_000) as i32;
    if 负 { -v } else { v }
}

/// 余弦（角度单位 0.1°，返回 1_000_000 倍）。
#[inline]
pub fn 余弦10(角度x10: i32) -> i32 {
    正弦10(角度x10 + 900)
}

/// 反正切：返回 0..3599（0.1°），角度从 +x 轴起、屏幕坐标 y 向下为正。
pub fn 反正切10(dy: i64, dx: i64) -> i32 {
    if dx == 0 && dy == 0 {
        return 0;
    }
    let ax = dx.abs();
    let ay = dy.abs();
    let (大, 小) = if ax >= ay { (ax, ay) } else { (ay, ax) };
    // t = 小/大，Q16
    let t16 = if 大 == 0 { 0 } else { (小 * 65536) / 大 };
    let 一维 = 65536i64;
    let 角 = if t16 > 0 {
        let t2 = (t16 * (一维 - t16)) >> 16; // t*(1-t), Q16
        let 系 = 1402 + ((t16 * 380) >> 16); // 0.01° 单位的二次项系数（14.02 + 3.8t）
        let a01 = (t16 * 4500) >> 16; // t*45° 转 0.01°
        a01 + ((t2 * 系) >> 16)
    } else {
        0
    };
    let 角10 = (角 / 10) as i32; // 0.01° → 0.1°（0..450）
    // 八分象限还原到 0..3599
    let 共 = if ax >= ay { 角10 } else { 900 - 角10 };
    let mut 度 = 共;
    if dx < 0 {
        度 = 1800 - 度;
    }
    if dy < 0 {
        度 = 3600 - 度;
    }
    度.rem_euclid(3600)
}

/// 整数哈希噪声（返回 32 位伪随机）。
#[inline]
pub fn 哈希(x: i32, y: i32, 种子: u32) -> u32 {
    let mut h = (x as u32)
        .wrapping_mul(374761393)
        .wrapping_add((y as u32).wrapping_mul(668265263))
        .wrapping_add(种子.wrapping_mul(2246822519));
    h ^= h >> 13;
    h = h.wrapping_mul(1274126177);
    h ^ (h >> 16)
}

/// 单个通道的混合模式运算（全部 0..=255，返回 0..=255）。
#[inline]
pub fn 混合通道(模式: u32, d: i32, s: i32) -> i32 {
    let d = d.clamp(0, 255);
    let s = s.clamp(0, 255);
    match 模式 {
        1 => (d * s) / 255,                                     // 正片叠底
        2 => 255 - ((255 - d) * (255 - s)) / 255,               // 滤色
        3 => if d < 128 { (2 * d * s) / 255 } else { 255 - (2 * (255 - d) * (255 - s)) / 255 }, // 叠加
        4 => {                                                  // 柔光（Pegtop 化简）
            let 项 = (d as i64 * ((255 - 2 * s) as i64 * d as i64 + 2 * s as i64 * 255)) / 65025;
            项.clamp(0, 255) as i32
        }
        5 => (d + s).min(255),                                  // 相加
        6 => (d - s).abs(),                                     // 差值
        _ => s,
    }
}
