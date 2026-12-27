use super::输入法;
use aura_graphics_engine_2::{
    图形样式::颜色,
    图形渲染::画布,
    图形结构::{尺寸, 点, 矩形},
};
use aura_runtime_2::填圆角矩形;

const 编号: [&str; 5] = ["1", "2", "3", "4", "5"];

impl 输入法 {
    // Aura 屏幕画布按 8×16 / 16×16 点阵推进，字号参数不改变实际字宽。
    fn 项宽(词: &str) -> u32 {
        28 + 16 * 词.chars().count() as u32
    }
    fn 可翻(&self, 后: bool) -> bool {
        if 后 {
            self.可后翻()
        } else {
            self.页 > 0
        }
    }
    pub fn 区域(&self, 屏: 尺寸) -> 矩形 {
        if self.长 == 0 {
            return 矩形::新(
                屏.宽.saturating_sub(40) as i32,
                屏.高.saturating_sub(124) as i32,
                28,
                28,
            );
        }
        let 内容 = if self.候选.is_empty() {
            80
        } else {
            self.本页().map(Self::项宽).sum::<u32>()
        };
        let 翻页宽 = if self.页 > 0 || self.可后翻() {
            48
        } else {
            0
        };
        let 宽 = (12 + 内容).max(24 + 8 * self.长 as u32 + 翻页宽);
        矩形::新(
            (屏.宽.saturating_sub(宽) / 2) as i32,
            屏.高.saturating_sub(156) as i32,
            宽,
            60,
        )
    }
    fn 项区(&self, 盒: 矩形, i: usize) -> 矩形 {
        let mut 项 = self.本页();
        let 前宽 = 项.by_ref().take(i).map(Self::项宽).sum::<u32>();
        矩形::新(
            盒.x + 6 + 前宽 as i32,
            盒.y + 26,
            项.next().map_or(0, Self::项宽),
            28,
        )
    }
    fn 翻页区(盒: 矩形, 后: bool) -> 矩形 {
        矩形::新(
            盒.x + 盒.宽 as i32 - if 后 { 30 } else { 54 },
            盒.y + 2,
            24,
            24,
        )
    }
    pub fn 点击(&self, 屏: 尺寸, p: 点) -> Option<u8> {
        let 盒 = self.区域(屏);
        if !self.中文 || !盒.包含(p) {
            return None;
        }
        if self.长 == 0 {
            return Some(96);
        }
        for (i, _) in self.本页().enumerate() {
            if self.项区(盒, i).包含(p) {
                return Some(b'1' + i as u8);
            }
        }
        for 后 in [false, true] {
            if self.可翻(后) && Self::翻页区(盒, 后).包含(p) {
                return Some(if 后 { b'=' } else { b'-' });
            }
        }
        Some(0)
    }
    pub fn 绘制(&self, 画: &mut dyn 画布, 屏: 尺寸, 暗: bool) {
        if !self.中文 {
            return;
        }
        let 色 = |亮, 深| 颜色::从ARGB(if 暗 { 深 } else { 亮 });
        let 底 = 色(0xfff3edf7, 0xff2b2930);
        let 墨 = 色(0xff1d1b20, 0xffe6e0e9);
        let 次 = 色(0xff625b71, 0xffcac4d0);
        let 主 = 色(0xff6750a4, 0xffd0bcff);
        let 主字 = 色(0xffffffff, 0xff381e72);
        let 盒 = self.区域(屏);
        let (x, y) = (盒.x, 盒.y);
        if self.长 == 0 {
            填圆角矩形(画, 盒, 14, 主);
            画.文本(点::新(x + 6, y + 6), "中", 主字, 16);
            return;
        }
        填圆角矩形(画, 盒, 14, 底);
        画.文本(点::新(x + 14, y + 6), self.编码(), 主, 16);
        for 后 in [false, true] {
            if self.可翻(后) {
                let r = Self::翻页区(盒, 后);
                画.文本(点::新(r.x + 8, r.y + 4), if 后 { ">" } else { "<" }, 次, 16);
            }
        }
        if self.候选.is_empty() {
            画.文本(点::新(x + 14, y + 32), "无匹配", 次, 16);
        }
        for (i, 词) in self.本页().enumerate() {
            let r = self.项区(盒, i);
            if i == 0 {
                填圆角矩形(画, r, 10, 主);
            }
            画.文本(
                点::新(r.x + 8, r.y + 6),
                编号[i],
                if i == 0 { 主字 } else { 次 },
                16,
            );
            画.文本(
                点::新(r.x + 20, r.y + 6),
                词,
                if i == 0 { 主字 } else { 墨 },
                16,
            );
        }
    }
}
#[test]
fn 鼠标命中与翻页() {
    let mut ime = 输入法::default();
    let 屏 = 尺寸::新(800, 600);
    ime.输入(96);
    for c in b"shi" {
        ime.输入(*c);
    }
    let 盒 = ime.区域(屏);
    let 点选 = |r: 矩形| ime.点击(屏, 点::新(r.x + 8, r.y + 8));
    assert_eq!(点选(ime.项区(盒, 2)), Some(b'3'));
    assert_eq!(点选(输入法::翻页区(盒, true)), Some(b'='));
    assert_eq!(ime.点击(屏, 点::新(0, 0)), None);
}

#[test]
fn 单词收宽与翻页边界() {
    let mut ime = 输入法::default();
    let 屏 = 尺寸::新(800, 600);
    ime.输入(96);
    for c in b"nihao" {
        ime.输入(*c);
    }
    let 盒 = ime.区域(屏);
    assert_eq!((盒.宽, 盒.高), (72, 60));
    assert_eq!(ime.点击(屏, 点::新(盒.x + 55, 盒.y + 12)), Some(0));
    assert_eq!(ime.点击(屏, 点::新(盒.x + 55, 盒.y + 38)), Some(b'1'));
    ime.取消();
    for c in b"shi" {
        ime.输入(*c);
    }
    assert_eq!(ime.区域(屏).宽, 232);
    for _ in 0..30 {
        let 盒 = ime.区域(屏);
        for (i, _) in ime.本页().enumerate() {
            let r = ime.项区(盒, i);
            assert!(r.x + r.宽 as i32 <= 盒.x + 盒.宽 as i32 - 6);
            assert_eq!(ime.点击(屏, 点::新(r.x, r.y)), Some(b'1' + i as u8));
        }
        ime.输入(b'=');
    }
}
