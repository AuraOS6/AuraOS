//! 动效曲线 —— 缓动函数、三次贝塞尔求值与弹簧物理。
//!
//! 全整数运算（目标环境禁浮点）。时间轴/进度统一使用千分比 0..=1000，
//! 弹簧位置与速度使用 16.16 定点数，与引擎其他几何量纲一致。

/// 缓动进度上限（千分比 = 100%）。
pub const 全程: i32 = 1000;

#[inline]
fn 夹(t: i32) -> i64 {
    t.clamp(0, 1000) as i64
}

pub fn 线性(t: i32) -> i32 {
    t.clamp(0, 1000)
}

pub fn 缓入二次(t: i32) -> i32 {
    let t = 夹(t);
    (t * t / 1000) as i32
}

pub fn 缓出二次(t: i32) -> i32 {
    let t = 夹(t);
    let r = 1000 - t;
    (1000 - r * r / 1000) as i32
}

pub fn 缓入缓出二次(t: i32) -> i32 {
    let t = 夹(t);
    if t < 500 {
        (2 * t * t / 1000) as i32
    } else {
        let r = 1000 - t;
        (1000 - 2 * r * r / 1000) as i32
    }
}

pub fn 缓入三次(t: i32) -> i32 {
    let t = 夹(t);
    (t * t * t / 1_000_000) as i32
}

pub fn 缓出三次(t: i32) -> i32 {
    let t = 夹(t);
    let r = 1000 - t;
    (1000 - r * r * r / 1_000_000) as i32
}

pub fn 缓入缓出三次(t: i32) -> i32 {
    let t = 夹(t);
    if t < 500 {
        (4 * t * t * t / 1_000_000) as i32
    } else {
        let r = 1000 - t;
        (1000 - 4 * r * r * r / 1_000_000) as i32
    }
}

/// 缓出回弹（带一点过冲后回位，返回可能略大于 1000）。
pub fn 缓出回弹(t: i32) -> i32 {
    let t = 夹(t);
    let r = t - 1000; // -1000..0
    let c1: i64 = 1702; // 1.70158 × 1000
    let c3 = c1 + 1000;
    let v = 1000 + (c3 * r * r * r / 1_000_000_000 + c1 * r * r / 1_000_000);
    v.clamp(i32::MIN as i64, i32::MAX as i64) as i32
}

/// 缓入回弹。
pub fn 缓入回弹(t: i32) -> i32 {
    let t = 夹(t);
    let c1: i64 = 1702;
    let c3 = c1 + 1000;
    (c3 * t * t * t / 1_000_000_000 - c1 * t * t / 1_000_000) as i32
}

/// 三次贝塞尔一维求值（`s` 与控制点均为千分比 0..=1000）。
#[inline]
fn 贝塞尔一维(p1: i64, p2: i64, s: i64) -> i64 {
    let t = 1000 - s;
    (3 * t * t * s * p1 + 3 * t * s * s * p2 + s * s * s * 1000) / 1_000_000_000
}

/// 三次贝塞尔缓动：x 轴是时间（0..=1000），控制点 `(控1x, 控1y)` 与
/// `(控2x, 控2y)` 给定曲线形状，二分求解参数后返回 y 值（0..=1000）。
pub fn 三次贝塞尔(控1x: i32, 控1y: i32, 控2x: i32, 控2y: i32, 进度: i32) -> i32 {
    let 目标 = 夹(进度);
    let p1x = (控1x.clamp(0, 1000)) as i64;
    let p2x = (控2x.clamp(0, 1000)) as i64;
    let p1y = (控1y.clamp(0, 1000)) as i64;
    let p2y = (控2y.clamp(0, 1000)) as i64;
    let (mut 低, mut 高) = (0i64, 1000i64);
    let mut 次 = 0;
    while 次 < 12 {
        let 中 = (低 + 高) / 2;
        if 贝塞尔一维(p1x, p2x, 中) < 目标 {
            低 = 中 + 1;
        } else {
            高 = 中;
        }
        次 += 1;
    }
    贝塞尔一维(p1y, p2y, (低 + 高) / 2).clamp(0, 1000) as i32
}

/// 常用预设：Material 3 标准 / 强调减速（近似 cubic-bezier）。
pub const 标准曲线: (i32, i32, i32, i32) = (200, 0, 0, 1000);
pub const 强调曲线: (i32, i32, i32, i32) = (200, 0, 0, 1000);
pub const 减速曲线: (i32, i32, i32, i32) = (0, 0, 0, 1000);

/// 按千分比线性插值。
pub fn 过渡(起: i32, 止: i32, 进度: i32) -> i32 {
    let p = 夹(进度);
    (起 as i64 + (止 as i64 - 起 as i64) * p / 1000) as i32
}

/// 弹簧：半隐式欧拉积分（16.16 定点，位置/速度单位为像素与像素/秒）。
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct 弹簧 {
    pub 位置: i32,
    pub 速度: i32,
    pub 目标: i32,
    pub 刚度: i32,
    pub 阻尼: i32,
    pub 质量: i32,
}

impl 弹簧 {
    /// 默认参数（Material 标准风格：刚 180、阻 22、质 1）。
    pub const fn 新(起始: i32, 目标: i32) -> Self {
        Self {
            位置: 起始,
            速度: 0,
            目标,
            刚度: 180 << 16,
            阻尼: 22 << 16,
            质量: 1 << 16,
        }
    }

    /// 轻快（iOS 风格：刚 260、阻 24）。
    pub const fn 轻快(起始: i32, 目标: i32) -> Self {
        Self { 刚度: 260 << 16, 阻尼: 24 << 16, ..Self::新(起始, 目标) }
    }

    /// 沉稳（Android 风格：刚 120、阻 18）。
    pub const fn 沉稳(起始: i32, 目标: i32) -> Self {
        Self { 刚度: 120 << 16, 阻尼: 18 << 16, ..Self::新(起始, 目标) }
    }

    /// 推进 `毫秒` 毫秒（内部按 ≤16ms 子步长积分保证稳定），返回当前位置（16.16 定点）。
    pub fn 步进(&mut self, 毫秒: i32) -> i32 {
        let mut 剩 = 毫秒.clamp(0, 1000);
        let 质量 = self.质量.max(1) as i64;
        while 剩 > 0 {
            let 步 = 剩.min(16) as i64;
            let dt = 步 * 65536 / 1000; // 16.16 秒
            let 位移 = self.位置 as i64 - self.目标 as i64;
            let 弹力 = -((self.刚度 as i64 * 位移) >> 16);
            let 阻 = -((self.阻尼 as i64 * self.速度 as i64) >> 16);
            let 加 = ((弹力 + 阻) << 16) / 质量;
            let 新速 = self.速度 as i64 + ((加 * dt) >> 16);
            let 新位 = self.位置 as i64 + ((新速 * dt) >> 16);
            self.速度 = 新速.clamp(i32::MIN as i64 / 2, i32::MAX as i64 / 2) as i32;
            self.位置 = 新位.clamp(i32::MIN as i64, i32::MAX as i64) as i32;
            剩 -= 步 as i32;
        }
        self.位置
    }

    /// 是否基本静止且到位（位置误差 < 1/256 像素、速度 < 1/16 像素每秒）。
    pub fn 到位(&self) -> bool {
        (self.位置 - self.目标).abs() <= 256 && self.速度.abs() <= 4096
    }

    /// 直接落位。
    pub fn 落位(&mut self) {
        self.位置 = self.目标;
        self.速度 = 0;
    }
}
