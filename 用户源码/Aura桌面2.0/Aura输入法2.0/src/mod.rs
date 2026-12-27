//! LVGL 9.3 lv_ime_pinyin 的键盘模式移植。保留前缀匹配和分组选字，
//! 改用有序 UTF-8 字典，优先整词，再逐段提交。来源见 LICENSES.txt。
#[path = "面板.rs"]
mod 面板;
include!("词典.rs");
const 每页: usize = 5;

// 在行首做二分，避免构建指针表。只在 ASCII 换行处分割 UTF-8。
fn 查找(码: &str) -> Option<(&'static str, &'static str)> {
    let mut 表 = 字典;
    let mut 最接近 = None;
    while !表.is_empty() {
        let 中 = 表.len() / 2;
        let 首 = 表.as_bytes()[..中]
            .iter()
            .rposition(|&b| b == 10)
            .map_or(0, |i| i + 1);
        let (行, 后) = 表[首..].split_once('\n').unwrap_or((&表[首..], ""));
        let (键, 值) = 行.trim_end().split_once(' ')?;
        if 键 < 码 {
            表 = 后;
        } else {
            if 键.starts_with(码) {
                最接近 = Some((键, 值));
            }
            if 键 == 码 {
                break;
            }
            表 = &表[..首];
        }
    }
    最接近
}

#[derive(Default)]
pub struct 输入法 {
    pub 中文: bool,
    缓冲: [u8; 24],
    长: usize,
    消耗: usize,
    候选: &'static str,
    页: usize,
}

#[derive(Debug, PartialEq)]
pub enum 结果 {
    直通,
    刷新,
    上屏(&'static str),
}

impl 输入法 {
    pub fn 编码(&self) -> &str {
        core::str::from_utf8(&self.缓冲[..self.长]).unwrap_or("")
    }
    pub fn 取消(&mut self) {
        self.长 = 0;
        self.更新();
    }
    fn 更新(&mut self) {
        self.页 = 0;
        self.候选 = "";
        self.消耗 = 0;
        for n in (1..=self.长).rev() {
            if let Some((键, 值)) = 查找(&self.编码()[..n]) {
                if 键.len() == n || n == self.长 {
                    self.候选 = 值;
                    self.消耗 = n;
                    break;
                }
            }
        }
    }
    fn 本页(&self) -> impl Iterator<Item = &'static str> {
        self.候选
            .split_ascii_whitespace()
            .skip(self.页 * 每页)
            .take(每页)
    }
    fn 可后翻(&self) -> bool {
        self.候选
            .split_ascii_whitespace()
            .nth((self.页 + 1) * 每页)
            .is_some()
    }
    pub fn 输入(&mut self, c: u8) -> 结果 {
        use 结果::*;
        if c == 96 {
            self.取消();
            self.中文 = !self.中文;
            return 刷新;
        }
        if !self.中文 {
            return 直通;
        }
        if c.is_ascii_lowercase() {
            if self.长 < self.缓冲.len() {
                self.缓冲[self.长] = c;
                self.长 += 1;
                self.更新();
            }
            return 刷新;
        }
        if self.长 == 0 {
            return 直通;
        }
        match c {
            8 | 127 => {
                self.长 -= 1;
                self.更新();
            }
            27 => self.取消(),
            b'-' => self.页 = self.页.saturating_sub(1),
            b'=' => {
                if self.可后翻() {
                    self.页 += 1;
                }
            }
            b'1'..=b'5' | b' ' | 10 | 13 => {
                let i = if c.is_ascii_digit() {
                    (c - b'1') as usize
                } else {
                    0
                };
                if let Some(词) = self.本页().nth(i) {
                    self.缓冲.copy_within(self.消耗..self.长, 0);
                    self.长 -= self.消耗;
                    self.更新();
                    return 上屏(词);
                }
            }
            _ => {
                self.取消();
                return 直通;
            }
        }
        刷新
    }
}

#[cfg(test)]
mod tests {
    use super::{结果::*, 输入法};
    fn 拼(s: &str) -> 输入法 {
        let mut ime = 输入法::default();
        assert_eq!(ime.输入(b'a'), 直通);
        ime.输入(96);
        for c in s.bytes() {
            assert_eq!(ime.输入(c), 刷新);
        }
        ime
    }
    #[test]
    fn 整词() {
        for (py, word) in [
            ("nihao", "你好"),
            ("zhongguo", "中国"),
            ("shurufa", "输入法"),
            ("nv", "女"),
            ("nihaoshijie", "你好世界"),
        ] {
            let mut ime = 拼(py);
            assert_eq!(ime.输入(b' '), 上屏(word));
            assert_eq!(ime.输入(b' '), 直通);
        }
    }
    #[test]
    fn 分段() {
        let mut ime = 拼("nihaozhongguo");
        assert_eq!(ime.输入(13), 上屏("你好"));
        assert_eq!(ime.编码(), "zhongguo");
        assert_eq!(ime.输入(b'1'), 上屏("中国"));
    }
    #[test]
    fn 翻页() {
        let mut ime = 拼("shi");
        let next = ime.候选.split_ascii_whitespace().nth(6).unwrap();
        ime.输入(b'=');
        assert_eq!(ime.输入(b'2'), 上屏(next));
        let mut ime = 拼("shi");
        for c in b"=--" {
            ime.输入(*c);
        }
        assert_eq!(ime.输入(b' '), 上屏("是"));
    }
    #[test]
    fn 退格取消切换() {
        let mut ime = 拼("nihaox");
        ime.输入(8);
        assert_eq!(ime.输入(b'5'), 刷新);
        assert_eq!(ime.编码(), "nihao");
        ime.输入(27);
        assert_eq!(ime.输入(8), 直通);
        ime.输入(b'a');
        ime.输入(96);
        assert_eq!(ime.编码(), "");
        assert_eq!(ime.输入(b'n'), 直通);
    }
    #[test]
    fn 容量() {
        let mut ime = 拼("uuuuuuuuuuuuuuuuuuuuuuuuuuuuuu");
        assert_eq!(ime.编码().len(), 24);
        assert_eq!(ime.输入(b' '), 刷新);
        ime.取消();
        assert_eq!(ime.输入(13), 直通);
    }
    #[test]
    fn 词典完整() {
        for row in super::字典.lines() {
            let (key, list) = row.split_once(' ').unwrap();
            assert_eq!(super::查找(key), Some((key, list)));
            assert!(key.len() <= 24 && key.bytes().all(|b| b.is_ascii_lowercase()));
            assert!(list
                .split_whitespace()
                .all(|w| w.chars().count() <= 5 && w.chars().all(|c| c as u32 <= 65535)));
        }
    }
}
