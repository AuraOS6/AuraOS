//! 两套桌面与设置应用共用的显示页。设备切换、配置读写由宿主负责。
use aura_graphics_engine_2::图形样式::颜色;
use aura_graphics_engine_2::图形渲染::画布;
use aura_graphics_engine_2::图形结构::{点, 矩形};
use aura_graphics_engine_2::文本;

#[derive(Debug, PartialEq, Eq)]
pub enum 操作 {
    亮度(u8),
    缩放(u32),
    分辨率(u32, u32),
    浏览,
    返回,
    已到边界,
}

pub struct 显示页 {
    pub 宽: u32,
    pub 高: u32,
    pub 缩放: u32,
    档: [(u32, u32); 16],
    数: usize,
    比例: [u32; 16],
    比例数: usize,
}

pub struct 配色 {
    pub 字: 颜色,
    pub 次: 颜色,
    pub 卡: 颜色,
    pub 钮: 颜色,
    pub 强调: 颜色,
}

impl 显示页 {
    pub fn 新建(
        (宽, 高, 缩放): (u32, u32, u32),
        模式: impl Iterator<Item = (u32, u32)>,
        比例: impl Iterator<Item = u32>,
    ) -> Self {
        let mut 页 = Self {
            宽,
            高,
            缩放,
            档: [(0, 0); 16],
            数: 0,
            比例: [0; 16],
            比例数: 0,
        };
        for (w, h) in 模式 {
            if w >= 640 && h >= 480 && 页.数 < 页.档.len() && !页.档[..页.数].contains(&(w, h))
            {
                页.档[页.数] = (w, h);
                页.数 += 1;
            }
        }
        for p in 比例 {
            if (50..=400).contains(&p) && 页.比例数 < 页.比例.len() {
                页.比例[页.比例数] = p;
                页.比例数 += 1;
            }
        }
        页
    }

    pub fn 更新(&mut self, (宽, 高, 缩放): (u32, u32, u32)) {
        if 宽 != 0 && 高 != 0 {
            self.宽 = 宽;
            self.高 = 高;
            self.缩放 = 缩放;
        }
    }

    fn 相邻(&self, 加: bool) -> Option<u32> {
        let 可用 = self.比例[..self.比例数]
            .iter()
            .copied()
            .filter(|&p| self.宽 * 100 / p >= 640 && self.高 * 100 / p >= 480);
        if 加 {
            可用.filter(|&p| p > self.缩放).min()
        } else {
            可用.filter(|&p| p < self.缩放).max()
        }
    }

    fn 格(&self, 区: 矩形, i: usize) -> 矩形 {
        let 列 = if 区.宽 < 384 { 2 } else { 3 };
        let 行 = (self.数 as u32 + 列 - 1) / 列;
        let 宽 = 区.宽.saturating_sub(32) / 列;
        let 高 = (区.高.saturating_sub(90) / 行.max(1)).min(54);
        矩形::新(
            区.x + 18 + (i as u32 % 列 * 宽) as i32,
            区.y + 80 + (i as u32 / 列 * 高) as i32,
            宽.saturating_sub(6),
            高.saturating_sub(5),
        )
    }

    pub fn 命中(&self, 区: 矩形, p: 点) -> Option<usize> {
        (0..self.数).find(|&i| self.格(区, i).包含(p))
    }

    pub fn 点击(&self, 区: 矩形, p: 点, 二级: bool, 亮度: u8) -> Option<操作> {
        if !区.包含(p) {
            return None;
        }
        if 二级 {
            if 返回钮(区).包含(p) {
                return Some(操作::返回);
            }
            let (w, h) = self.档[self.命中(区, p)?];
            return ((w, h) != (self.宽, self.高)).then_some(操作::分辨率(w, h));
        }
        if 卡片(区, 2).包含(p) {
            return Some(操作::浏览);
        }
        for i in 0..2 {
            for 加 in [false, true] {
                if 按钮(卡片(区, i), 加).包含(p) {
                    return Some(if i == 0 {
                        操作::亮度(if 加 {
                            亮度.saturating_add(10).min(100)
                        } else {
                            亮度.saturating_sub(10)
                        })
                    } else {
                        self.相邻(加).map(操作::缩放).unwrap_or(操作::已到边界)
                    });
                }
            }
        }
        None
    }

    pub fn 绘制(
        &self,
        画: &mut dyn 画布,
        区: 矩形,
        色: 配色,
        亮度: u8,
        二级: bool,
        悬停: Option<usize>,
        填: fn(&mut dyn 画布, 矩形, u32, 颜色),
    ) {
        if 二级 {
            if self.数 == 0 {
                画.文本(
                    点::新(区.x + 24, 区.y + 80),
                    "驱动未提供可切换的分辨率",
                    色.次,
                    14,
                );
            }
            for i in 0..self.数 {
                let 格 = self.格(区, i);
                let (w, h) = self.档[i];
                let 选 = (w, h) == (self.宽, self.高);
                if 选 || 悬停 == Some(i) {
                    填(画, 格, 10, if 选 { 色.强调 } else { 色.次 });
                    填(
                        画,
                        矩形::新(
                            格.x + 2,
                            格.y + 2,
                            格.宽.saturating_sub(4),
                            格.高.saturating_sub(4),
                        ),
                        8,
                        色.钮,
                    );
                } else {
                    填(画, 格, 10, 色.卡);
                }
                let t = 尺寸文本(w, h);
                let x = 格.x + ((格.宽 as i32 - t.取().len() as i32 * 8) / 2).max(3);
                画.文本(点::新(x, 格.y + (格.高 as i32 - 16) / 2), t.取(), 色.字, 15);
            }
            return;
        }
        for i in 0..3 {
            let 卡 = 卡片(区, i);
            填(画, 卡, 10, 色.卡);
            let y = 卡.y + (卡.高 as i32 - 16) / 2;
            画.文本(
                点::新(卡.x + 14, y),
                ["显示亮度", "显示缩放", "屏幕分辨率"][i],
                色.字,
                16,
            );
            let x = 卡.x + (卡.宽 / 3).clamp(104, 220) as i32;
            if i == 2 {
                画.文本(点::新(x, y), 尺寸文本(self.宽, self.高).取(), 色.次, 15);
                画.文本(点::新(卡.右() as i32 - 29, y), "›", 色.字, 18);
            } else {
                let mut 值: 文本<16> = 文本::空();
                追加数(&mut 值, if i == 0 { 亮度 as u32 } else { self.缩放 });
                值.追加('%');
                画.文本(点::新(x, y), 值.取(), 色.次, 15);
                for 加 in [false, true] {
                    let r = 按钮(卡, 加);
                    let 可用 = if i == 0 {
                        if 加 {
                            亮度 < 100
                        } else {
                            亮度 > 0
                        }
                    } else {
                        self.相邻(加).is_some()
                    };
                    填(画, r, 9, 色.钮);
                    画.文本(
                        点::新(r.x + r.宽 as i32 / 2 - 5, y),
                        if 加 { "+" } else { "−" },
                        if 可用 {
                            色.字
                        } else {
                            色.次.不透明(0x70)
                        },
                        18,
                    );
                }
            }
        }
    }
}
pub fn 返回钮(区: 矩形) -> 矩形 {
    矩形::新(区.x + 20, 区.y + 14, 36, 36)
}
pub fn 卡片(区: 矩形, i: usize) -> 矩形 {
    let 步 = (区.高.saturating_sub(78) / 3).min(74);
    矩形::新(
        区.x + 24,
        区.y + 78 + (i as u32 * 步) as i32,
        区.宽.saturating_sub(48),
        步.saturating_sub(12),
    )
}
fn 按钮(卡: 矩形, 加: bool) -> 矩形 {
    let 宽 = if 卡.宽 < 360 { 36 } else { 56 };
    let 高 = 卡.高.saturating_sub(4).min(34);
    矩形::新(
        卡.右() as i32 - (宽 as i32 + 12) * if 加 { 1 } else { 2 },
        卡.y + (卡.高 - 高) as i32 / 2,
        宽,
        高,
    )
}
fn 尺寸文本(w: u32, h: u32) -> 文本<32> {
    let mut t = 文本::空();
    追加数(&mut t, w);
    t.追加_str(" × ");
    追加数(&mut t, h);
    t
}
fn 追加数<const N: usize>(出: &mut 文本<N>, 值: u32) {
    let mut 位 = [0u8; 10];
    let mut 长 = 0usize;
    let mut v = 值;
    if v == 0 {
        出.追加('0');
        return;
    }
    while v > 0 && 长 < 位.len() {
        位[长] = b'0' + (v % 10) as u8;
        v /= 10;
        长 += 1;
    }
    while 长 > 0 {
        长 -= 1;
        出.追加(位[长] as char);
    }
}

#[cfg(test)]
mod 显示回归 {
    use super::*;

    #[test]
    fn 小窗和大窗的各档均可单击() {
        let 页 = 显示页::新建(
            (1920, 1080, 100),
            (0..16).map(|i| (800 + i * 8, 600)),
            [100, 125].into_iter(),
        );
        for (w, h) in [(310, 320), (384, 322), (556, 488), (900, 660)] {
            let 区 = 矩形::新(225, 35, w, h);
            for i in 0..16 {
                let r = 页.格(区, i);
                assert!(!r.空() && r.下() <= 区.下() && r.右() <= 区.右());
                let p = 点::新(r.x + 6, r.y + 6);
                assert_eq!(
                    页.点击(区, p, true, 60),
                    Some(操作::分辨率(800 + i as u32 * 8, 600))
                );
            }
            let 加 = 按钮(卡片(区, 1), true);
            assert_eq!(
                页.点击(区, 点::新(加.x + 2, 加.y + 2), false, 60),
                Some(操作::缩放(125))
            );
            assert_eq!(
                页.点击(区, 点::新(区.x + 22, 区.y + 20), true, 60),
                Some(操作::返回)
            );
        }
    }

    #[test]
    fn 无效重复与过大档位不进入列表() {
        let mut 页 = 显示页::新建(
            (800, 600, 100),
            [(0, 0), (800, 600), (800, 600)].into_iter(),
            [0, 200, 125, 100, 500].into_iter(),
        );
        assert_eq!(页.数, 1);
        assert_eq!(页.相邻(true), Some(125));
        页.更新((800, 600, 125));
        assert_eq!(页.相邻(true), None);
        assert_eq!(页.相邻(false), Some(100));
    }
}
