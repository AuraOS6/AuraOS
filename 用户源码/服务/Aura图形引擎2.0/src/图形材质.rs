//! 图形材质与效果参数 —— 阴影、渐变、亚克力、混合模式、滤镜、形状、变换。
//!
//! 本模块只放 **Copy 纯数据** 的参数结构，不含任何光栅实现：上层样式/绘制命令
//! 与后端画布都使用同一份参数定义，具体像素工作由共享图形引擎服务承担。

use crate::图形样式::颜色;

/// 色标表上限。
pub const 最大色标: usize = 8;

// ============================================================================
// 阴影
// ============================================================================

/// 盒阴影（外阴影 / 内阴影），对应 Windows 11 / Android elevation / iOS shadow。
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct 阴影样式 {
    pub 启用: bool,
    /// 内阴影：在盒内贴近边缘处向内衰减。
    pub 内阴影: bool,
    pub 偏移x: i16,
    pub 偏移y: i16,
    /// 扩散（外阴影向外扩、内阴影向内缩），负值收缩。
    pub 扩散: i16,
    /// 模糊半径（像素）。
    pub 模糊: u16,
    pub 色: 颜色,
}

impl 阴影样式 {
    pub const fn 无() -> Self {
        Self {
            启用: false,
            内阴影: false,
            偏移x: 0,
            偏移y: 0,
            扩散: 0,
            模糊: 0,
            色: 颜色::透明,
        }
    }

    pub const fn 外(偏移x: i16, 偏移y: i16, 模糊: u16, 色: 颜色) -> Self {
        Self { 启用: true, 内阴影: false, 偏移x, 偏移y, 扩散: 0, 模糊, 色 }
    }

    pub const fn 内(偏移x: i16, 偏移y: i16, 模糊: u16, 色: 颜色) -> Self {
        Self { 启用: true, 内阴影: true, 偏移x, 偏移y, 扩散: 0, 模糊, 色 }
    }

    pub const fn 带扩散(mut self, 扩散: i16) -> Self {
        self.扩散 = 扩散;
        self
    }
}

impl Default for 阴影样式 {
    fn default() -> Self {
        Self::无()
    }
}

// ============================================================================
// 渐变
// ============================================================================

/// 渐变色标：`位置` 为 0..=4096（0%..100%）。
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct 渐变色标 {
    pub 位置: u16,
    pub 色: 颜色,
}

impl 渐变色标 {
    pub const fn 新(位置: u16, 色: 颜色) -> Self {
        Self { 位置, 色 }
    }
}

/// 渐变类型：线性 / 径向 / 角度（锥形）。
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum 渐变类型 {
    线性,
    径向,
    角度,
}

impl 渐变类型 {
    pub const fn 码(&self) -> u32 {
        match self {
            渐变类型::线性 => 0,
            渐变类型::径向 => 1,
            渐变类型::角度 => 2,
        }
    }
}

impl Default for 渐变类型 {
    fn default() -> Self {
        Self::线性
    }
}

/// 多色标渐变参数（最多 [`最大色标`] 个色标）。
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct 渐变参数 {
    pub 类型: 渐变类型,
    /// 角度（0.1 度）：线性为方向（0 = 左→右，顺时针增长），角度渐变为起始角。
    pub 角度: u16,
    pub 色标数: u8,
    pub 色标: [渐变色标; 最大色标],
}

impl 渐变参数 {
    pub const fn 无() -> Self {
        Self {
            类型: 渐变类型::线性,
            角度: 0,
            色标数: 0,
            色标: [渐变色标 { 位置: 0, 色: 颜色::透明 }; 最大色标],
        }
    }

    pub const fn 双色线性(起: 颜色, 止: 颜色, 角度: u16) -> Self {
        let mut g = Self::无();
        g.类型 = 渐变类型::线性;
        g.角度 = 角度;
        g.色标数 = 2;
        g.色标[0] = 渐变色标::新(0, 起);
        g.色标[1] = 渐变色标::新(4096, 止);
        g
    }

    pub const fn 双色径向(内: 颜色, 外: 颜色) -> Self {
        let mut g = Self::无();
        g.类型 = 渐变类型::径向;
        g.色标数 = 2;
        g.色标[0] = 渐变色标::新(0, 内);
        g.色标[1] = 渐变色标::新(4096, 外);
        g
    }

    pub const fn 双色角度(起: 颜色, 止: 颜色, 起始角: u16) -> Self {
        let mut g = Self::无();
        g.类型 = 渐变类型::角度;
        g.角度 = 起始角;
        g.色标数 = 2;
        g.色标[0] = 渐变色标::新(0, 起);
        g.色标[1] = 渐变色标::新(4096, 止);
        g
    }

    /// 追加一个色标（表满返回 false）。
    pub fn 加色标(&mut self, 位置: u16, 色: 颜色) -> bool {
        let i = self.色标数 as usize;
        if i >= 最大色标 {
            return false;
        }
        self.色标[i] = 渐变色标::新(位置, 色);
        self.色标数 += 1;
        true
    }
}

impl Default for 渐变参数 {
    fn default() -> Self {
        Self::无()
    }
}

// ============================================================================
// 亚克力
// ============================================================================

/// 亚克力 / 云母类材质参数（模糊 + 调色 + 颗粒噪声 + 着色）。
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct 亚克力参数 {
    /// 模糊半径（像素，1..=16）。
    pub 半径: u8,
    /// 着色叠加（source-over，同毛玻璃色调）。
    pub 色调: 颜色,
    /// 饱和度百分比（100 = 不变，0 = 灰度）。
    pub 饱和度: i16,
    /// 亮度百分比（100 = 不变）。
    pub 亮度: i16,
    /// 颗粒噪声强度（0..=255）。
    pub 噪点: u8,
    pub 种子: u32,
}

impl 亚克力参数 {
    pub const fn 默认() -> Self {
        Self { 半径: 8, 色调: 颜色::透明, 饱和度: 100, 亮度: 100, 噪点: 0, 种子: 0 }
    }

    pub const fn 新(半径: u8, 色调: 颜色) -> Self {
        Self { 半径, 色调, 饱和度: 100, 亮度: 100, 噪点: 0, 种子: 0 }
    }
}

impl Default for 亚克力参数 {
    fn default() -> Self {
        Self::默认()
    }
}

// ============================================================================
// 混合模式 / 噪声
// ============================================================================

/// 混合模式（对应 CSS/Skia/Android BlendMode 常用子集）。
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum 混合模式 {
    常规,
    正片叠底,
    滤色,
    叠加,
    柔光,
    相加,
    差值,
}

impl 混合模式 {
    pub const fn 码(&self) -> u32 {
        match self {
            混合模式::常规 => 0,
            混合模式::正片叠底 => 1,
            混合模式::滤色 => 2,
            混合模式::叠加 => 3,
            混合模式::柔光 => 4,
            混合模式::相加 => 5,
            混合模式::差值 => 6,
        }
    }
}

impl Default for 混合模式 {
    fn default() -> Self {
        Self::常规
    }
}

/// 噪声模式：彩色颗粒 / 抖动（消除色带）。
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum 噪声模式 {
    颗粒,
    抖动,
}

impl 噪声模式 {
    pub const fn 码(&self) -> u32 {
        match self {
            噪声模式::颗粒 => 0,
            噪声模式::抖动 => 1,
        }
    }
}

impl Default for 噪声模式 {
    fn default() -> Self {
        Self::颗粒
    }
}

// ============================================================================
// 滤镜
// ============================================================================

/// 区域图像滤镜类型。
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum 滤镜类型 {
    灰度,
    反相,
    饱和度,
    亮度,
    对比度,
    色相,
    棕褐,
    着色,
}

impl 滤镜类型 {
    pub const fn 码(&self) -> u32 {
        match self {
            滤镜类型::灰度 => 0,
            滤镜类型::反相 => 1,
            滤镜类型::饱和度 => 2,
            滤镜类型::亮度 => 3,
            滤镜类型::对比度 => 4,
            滤镜类型::色相 => 5,
            滤镜类型::棕褐 => 6,
            滤镜类型::着色 => 7,
        }
    }
}

impl Default for 滤镜类型 {
    fn default() -> Self {
        Self::灰度
    }
}

/// 滤镜参数：`参数` 依类型解释（百分比 / 角度 / 强度），`色` 用于着色。
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct 滤镜参数 {
    pub 类型: 滤镜类型,
    pub 参数: i16,
    pub 色: 颜色,
}

impl 滤镜参数 {
    pub const fn 新(类型: 滤镜类型, 参数: i16) -> Self {
        Self { 类型, 参数, 色: 颜色::透明 }
    }

    pub const fn 着色(色: 颜色, 强度: i16) -> Self {
        Self { 类型: 滤镜类型::着色, 参数: 强度, 色 }
    }
}

impl Default for 滤镜参数 {
    fn default() -> Self {
        Self::新(滤镜类型::灰度, 0)
    }
}

// ============================================================================
// 形状 / 变换
// ============================================================================

/// 通用形状类型。
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum 形状类型 {
    矩形,
    圆角矩形,
    圆,
    椭圆,
    胶囊,
}

impl 形状类型 {
    pub const fn 码(&self) -> u32 {
        match self {
            形状类型::矩形 => 0,
            形状类型::圆角矩形 => 1,
            形状类型::圆 => 2,
            形状类型::椭圆 => 3,
            形状类型::胶囊 => 4,
        }
    }
}

impl Default for 形状类型 {
    fn default() -> Self {
        Self::矩形
    }
}

/// 位图仿射变换参数：缩放（百分比）、旋转（0.1 度）、镜像。
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct 变换参数 {
    /// 缩放百分比（100 = 原大，负值翻转）。
    pub 缩放百分: i16,
    /// 顺时针旋转，单位 0.1 度。
    pub 旋转十分度: i32,
    pub 翻横: bool,
    pub 翻纵: bool,
}

impl 变换参数 {
    pub const fn 默认() -> Self {
        Self { 缩放百分: 100, 旋转十分度: 0, 翻横: false, 翻纵: false }
    }

    pub const fn 新(缩放百分: i16, 旋转十分度: i32) -> Self {
        Self { 缩放百分, 旋转十分度, 翻横: false, 翻纵: false }
    }
}

impl Default for 变换参数 {
    fn default() -> Self {
        Self::默认()
    }
}
