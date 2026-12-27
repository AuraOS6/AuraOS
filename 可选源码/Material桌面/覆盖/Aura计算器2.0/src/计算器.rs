use aura_graphics_engine_2::图形样式::颜色;
use aura_graphics_engine_2::图形渲染::画布;
use aura_graphics_engine_2::图形结构::{点, 矩形};
use aura_graphics_engine_2::图形行为::{事件, 按键};
use aura_graphics_engine_2::文本;
use aura_runtime_2 as 运行时;

const 面板底: 颜色 = 颜色::从ARGB(0xFFF3FAF8);
const 显示底: 颜色 = 颜色::从ARGB(0xFFE6EFED);
const 数字键底: 颜色 = 颜色::从ARGB(0xFFE6EFED);
const 功能键底: 颜色 = 颜色::从ARGB(0xFFA2F2E9);
const 运算键底: 颜色 = 颜色::从ARGB(0xFFD2E4FF);
const 等号键底: 颜色 = 颜色::从ARGB(0xFF006A65);
const 主文字: 颜色 = 颜色::rgba(24, 33, 33, 255);
const 运算文字: 颜色 = 颜色::rgba(15, 59, 97, 255);
const 按键标签: [&str; 20] = [
    "AC", "(", ")", "÷", "7", "8", "9", "×", "4", "5", "6", "−", "1", "2", "3", "+", "0", ".", "⌫",
    "=",
];

/// 独立计算器应用的完整模型：表达式、求值状态、窗口尺寸与脏标记。
pub struct 计算器 {
    计算器式: 文本<64>,
    计算器已算: bool,
    计算器错误: bool,
    宽: u32,
    高: u32,
    脏: bool,
}

impl 计算器 {
    pub fn 试算(q: &str) -> Option<文本<64>> {
        if q.len() < 3 || q.len() > 60 || !q.contains(['+', '-', '*', '/']) {
            return None;
        }
        let mut t = 文本::<64>::空();
        for c in q.chars() {
            if !c.is_whitespace() {
                t.追加(c);
            }
        }
        格式化(解析(t.取())?)
    }
    pub fn 置结果(&mut self, t: 文本<64>) {
        self.计算器式 = t;
        self.计算器已算 = true;
        self.计算器错误 = false;
        self.脏 = true;
    }

    pub const fn 新建() -> Self {
        Self {
            计算器式: 文本::空(),
            计算器已算: false,
            计算器错误: false,
            宽: 0,
            高: 0,
            脏: true,
        }
    }

    pub fn 调整(&mut self, 宽: u32, 高: u32) {
        if 宽 != self.宽 || 高 != self.高 {
            self.宽 = 宽;
            self.高 = 高;
            self.脏 = true;
        }
    }

    pub fn 需要重绘(&self) -> bool {
        self.脏
    }

    pub fn 事件(&mut self, 输入: &事件) {
        match *输入 {
            事件::按下 {
                位置, 键: 按键::左,
            ..
            } => {
                for i in 0..20usize {
                    if 键盒(self.宽, self.高, i).包含(位置) {
                        self.按(i);
                        return;
                    }
                }
            }
            事件::键盘 {
                码, 按下: true, ..
            } => {
                if let Some(键) = 键盘映射(码) {
                    self.按(键);
                }
            }
            _ => {}
        }
    }

    fn 复位(&mut self) {
        self.计算器式 = 文本::空();
        self.计算器已算 = false;
        self.计算器错误 = false;
        self.脏 = true;
    }

    fn 求值(&mut self) {
        if self.计算器错误 {
            return;
        }
        let 串 = self.计算器式.取();
        if 串.is_empty() {
            return;
        }
        self.脏 = true;
        if let Some(值) = 解析(串) {
            if let Some(文) = 格式化(值) {
                self.计算器式 = 文;
                self.计算器已算 = true;
                self.计算器错误 = false;
                return;
            }
        }
        self.计算器式 = 文本::空();
        self.计算器已算 = false;
        self.计算器错误 = true;
    }

    fn 运算符(&mut self, 符: u8) {
        self.脏 = true;
        if self.计算器错误 {
            self.复位();
            return;
        }
        self.计算器已算 = false;
        let mut 式 = self.计算器式;
        let s = 式.取();
        if s.is_empty() {
            if 符 == b'-' {
                let _ = 式.追加('-');
            }
            self.计算器式 = 式;
            return;
        }
        let b = s.as_bytes();
        let 长 = b.len();
        let 末 = b[长 - 1];
        let 负号开头 = 符 == b'-' && 长 >= 2 && 是计算符(b[长 - 2]);
        if 是计算符(末) {
            式.退格();
            if 负号开头 {
                let _ = 式.追加('(');
                let _ = 式.追加('-');
                self.计算器式 = 式;
                return;
            }
            let _ = 式.追加(符 as char);
        } else if 末 == b'(' {
            if 符 == b'-' {
                let _ = 式.追加('-');
            }
        } else {
            if 末 == b'.' {
                let _ = 式.追加('0');
            }
            if 式.取().len() < 60 {
                let _ = 式.追加(符 as char);
            }
        }
        self.计算器式 = 式;
    }

    /// 0..19 对应界面20个键，也为逻辑层独立测试提供入口。
    pub fn 按(&mut self, 键: usize) {
        if 键 >= 20 {
            return;
        }
        self.脏 = true;
        if self.计算器错误 && 键 != 0 && 键 != 18 && 键 != 19 {
            self.复位();
        }
        if self.计算器已算 && matches!(键, 1 | 4..=10 | 12..=14 | 16 | 17) {
            self.计算器式 = 文本::空();
            self.计算器已算 = false;
        }
        match 键 {
            0 => self.复位(),
            1 => {
                let mut 式 = self.计算器式;
                let s = 式.取();
                if s.is_empty()
                    || s.as_bytes()[s.len() - 1] == b'('
                    || 是计算符(s.as_bytes()[s.len() - 1])
                {
                    if 式.取().len() < 60 {
                        let _ = 式.追加('(');
                    }
                } else if s.as_bytes()[s.len() - 1].is_ascii_digit()
                    || s.as_bytes()[s.len() - 1] == b')'
                {
                    if 式.取().len() + 2 <= 62 {
                        let _ = 式.追加_str("*(");
                    }
                }
                self.计算器式 = 式;
            }
            2 => {
                let s = self.计算器式.取();
                if s.is_empty() {
                    return;
                }
                let b = s.as_bytes();
                let 末 = b[b.len() - 1];
                if !末.is_ascii_digit() && 末 != b')' {
                    return;
                }
                let mut 开 = 0usize;
                let mut 闭 = 0usize;
                for c in b {
                    if *c == b'(' {
                        开 += 1;
                    }
                    if *c == b')' {
                        闭 += 1;
                    }
                }
                if 开 > 闭 {
                    let _ = self.计算器式.追加(')');
                }
            }
            3 => self.运算符(b'/'),
            7 => self.运算符(b'*'),
            11 => self.运算符(b'-'),
            15 => self.运算符(b'+'),
            18 => {
                if self.计算器错误 || self.计算器已算 {
                    self.复位();
                } else {
                    self.计算器式.退格();
                }
            }
            19 => self.求值(),
            17 => {
                let mut 式 = self.计算器式;
                let s = 式.取();
                if s.is_empty()
                    || s.as_bytes()[s.len() - 1] == b'('
                    || 是计算符(s.as_bytes()[s.len() - 1])
                {
                    if 式.取().len() + 2 <= 62 {
                        let _ = 式.追加_str("0.");
                    }
                } else if s.as_bytes()[s.len() - 1] == b')' {
                    if 式.取().len() + 3 <= 62 {
                        let _ = 式.追加_str("*0.");
                    }
                } else {
                    let mut i = s.len();
                    let mut 有小数点 = false;
                    while i > 0 {
                        let c = s.as_bytes()[i - 1];
                        if c.is_ascii_digit() {
                            i -= 1;
                            continue;
                        }
                        if c == b'.' {
                            有小数点 = true;
                        }
                        break;
                    }
                    if !有小数点 && 式.取().len() < 60 {
                        let _ = 式.追加('.');
                    }
                }
                self.计算器式 = 式;
            }
            _ => {
                let c = match 键 {
                    4 => '7',
                    5 => '8',
                    6 => '9',
                    8 => '4',
                    9 => '5',
                    10 => '6',
                    12 => '1',
                    13 => '2',
                    14 => '3',
                    16 => '0',
                    _ => return,
                };
                let mut 式 = self.计算器式;
                if !式.取().is_empty() && 式.取().as_bytes()[式.取().len() - 1] == b')' {
                    if 式.取().len() < 59 {
                        let _ = 式.追加('*');
                    }
                }
                if 式.取().len() < 62 {
                    let _ = 式.追加(c);
                }
                self.计算器式 = 式;
            }
        }
    }

    pub fn 绘制(&mut self, 目标: &mut dyn 画布) {
        if self.宽 == 0 || self.高 == 0 {
            return;
        }
        目标.填矩形(矩形::新(0, 0, self.宽, self.高), 面板底);
        let 显示 = 显示盒(self.宽, self.高);
        运行时::填圆角矩形(目标, 显示, 22, 显示底);
        let mut 文: 文本<72> = 文本::空();
        if self.计算器错误 {
            文.追加_str("错误");
        } else {
            let s = self.计算器式.取();
            if s.is_empty() {
                文.追加('0');
            } else {
                let 总数 = s.chars().count();
                for c in s.chars().skip(总数.saturating_sub(22)) {
                    let 替代 = match c {
                        '*' => '×',
                        '/' => '÷',
                        '-' => '−',
                        _ => c,
                    };
                    文.追加(替代);
                }
            }
        }
        let 字号: u16 = if self.计算器错误 { 30 } else { 36 };
        let 字号 = if 目标.文本度量(文.取(), 字号) > 显示.宽.saturating_sub(40) {
            if 文.取().len() > 15 {
                15
            } else {
                22
            }
        } else {
            字号
        };
        let 文宽 = 目标.文本度量(文.取(), 字号);
        目标.文本(
            点::新(显示.右() as i32 - 20 - 文宽 as i32, 显示.y + 32),
            文.取(),
            主文字,
            字号,
        );
        for i in 0..20usize {
            let 格 = 键盒(self.宽, self.高, i);
            let 底 = if i == 19 {
                等号键底
            } else if i % 4 == 3 {
                运算键底
            } else if i <= 2 || i == 18 {
                功能键底
            } else {
                数字键底
            };
            运行时::填圆角矩形(目标, 格, 格.高.min(格.宽) / 2, 底);
            let 文色 = if i == 19 {
                颜色::rgba(255, 255, 255, 255)
            } else if i % 4 == 3 {
                运算文字
            } else {
                主文字
            };
            let 字宽 = 目标.文本度量(按键标签[i], 22) as i32;
            目标.文本(
                点::新(
                    格.x + (格.宽 as i32 - 字宽) / 2,
                    格.y + (格.高 as i32 - 22) / 2,
                ),
                按键标签[i],
                文色,
                22,
            );
        }
        self.脏 = false;
    }
}

fn 键盘映射(键: u32) -> Option<usize> {
    Some(match 键 {
        8 | 127 => 18,
        10 | 13 | 61 => 19,
        27 | 67 | 99 => 0,
        48 => 16,
        49 => 12,
        50 => 13,
        51 => 14,
        52 => 8,
        53 => 9,
        54 => 10,
        55 => 4,
        56 => 5,
        57 => 6,
        46 | 44 => 17,
        43 => 15,
        45 => 11,
        42 | 88 | 120 => 7,
        47 => 3,
        40 => 1,
        41 => 2,
        _ => return None,
    })
}

fn 显示盒(宽: u32, 高: u32) -> 矩形 {
    矩形::新(8, 7, 宽.saturating_sub(16), 100.min(高.saturating_sub(135)))
}

fn 键盒(宽: u32, 高: u32, 序: usize) -> 矩形 {
    let 边 = 8i32;
    let 缝 = 5i32;
    let 顶 = 115i32;
    let 可用宽 = 宽 as i32 - 边 * 2 - 缝 * 3;
    let 可用高 = 高 as i32 - 边 - 顶 - 缝 * 4;
    let 键宽 = (可用宽 / 4).max(44);
    let 键高 = (可用高 / 5).max(44);
    let 列 = (序 % 4) as i32;
    let 行 = (序 / 4) as i32;
    矩形::新(
        边 + 列 * (键宽 + 缝),
        顶 + 行 * (键高 + 缝),
        键宽 as u32,
        键高 as u32,
    )
}

fn 是计算符(c: u8) -> bool {
    matches!(c, b'+' | b'-' | b'*' | b'/')
}

fn 追加大整数<const N: usize>(出: &mut 文本<N>, mut 值: u64) {
    if 值 == 0 {
        let _ = 出.追加('0');
        return;
    }
    let mut 位 = [0u8; 20];
    let mut 数 = 0usize;
    while 值 > 0 {
        位[数] = (值 % 10) as u8;
        值 /= 10;
        数 += 1;
    }
    while 数 > 0 {
        数 -= 1;
        let _ = 出.追加((b'0' + 位[数]) as char);
    }
}

fn 格式化(值: f64) -> Option<文本<64>> {
    if !值.is_finite() {
        return None;
    }
    let mut 负 = 值 < 0.0;
    let mut 绝对 = if 负 { -值 } else { 值 };
    if 绝对 < 0.000000005 {
        负 = false;
        绝对 = 0.0;
    }
    if 绝对 >= 1.0e18 {
        return None;
    }
    let mut 整 = 绝对 as u64;
    let mut 分 = ((绝对 - 整 as f64) * 100_000_000.0 + 0.5) as u64;
    if 分 >= 100_000_000 {
        整 += 1;
        分 = 0;
    }
    let mut 出: 文本<64> = 文本::空();
    if 负 && (整 > 0 || 分 > 0) {
        let _ = 出.追加('-');
    }
    追加大整数(&mut 出, 整);
    if 分 > 0 {
        let _ = 出.追加('.');
        let mut 位 = 100_000_000u64 / 10;
        while 位 > 0 {
            let 数 = (分 / 位) % 10;
            let _ = 出.追加((b'0' + 数 as u8) as char);
            位 /= 10;
        }
        while 出.取().ends_with('0') {
            出.退格();
        }
    }
    Some(出)
}

struct 计解析<'a> {
    串: &'a [u8],
    位: usize,
}

impl<'a> 计解析<'a> {
    fn 看(&self) -> Option<u8> {
        self.串.get(self.位).copied()
    }

    fn 加减(&mut self) -> Option<f64> {
        let mut 值 = self.乘除()?;
        loop {
            match self.看() {
                Some(b'+') => {
                    self.位 += 1;
                    值 += self.乘除()?;
                }
                Some(b'-') => {
                    self.位 += 1;
                    值 -= self.乘除()?;
                }
                _ => break,
            }
        }
        Some(值)
    }

    fn 乘除(&mut self) -> Option<f64> {
        let mut 值 = self.因子()?;
        loop {
            match self.看() {
                Some(b'*') => {
                    self.位 += 1;
                    值 *= self.因子()?;
                }
                Some(b'/') => {
                    self.位 += 1;
                    let 除 = self.因子()?;
                    if 除 == 0.0 {
                        return None;
                    }
                    值 /= 除;
                }
                _ => break,
            }
        }
        Some(值)
    }

    fn 因子(&mut self) -> Option<f64> {
        match self.看()? {
            b'+' => {
                self.位 += 1;
                self.因子()
            }
            b'-' => {
                self.位 += 1;
                Some(-self.因子()?)
            }
            b'(' => {
                self.位 += 1;
                let 值 = self.加减()?;
                if self.看()? != b')' {
                    return None;
                }
                self.位 += 1;
                Some(值)
            }
            b'.' | b'0'..=b'9' => {
                let mut 值 = 0.0f64;
                let mut 有数字 = false;
                while let Some(c) = self.看() {
                    if c.is_ascii_digit() {
                        值 = 值 * 10.0 + (c - b'0') as f64;
                        self.位 += 1;
                        有数字 = true;
                    } else {
                        break;
                    }
                }
                if self.看() == Some(b'.') {
                    self.位 += 1;
                    let mut 比例 = 0.1f64;
                    while let Some(c) = self.看() {
                        if c.is_ascii_digit() {
                            值 += (c - b'0') as f64 * 比例;
                            比例 *= 0.1;
                            self.位 += 1;
                            有数字 = true;
                        } else {
                            break;
                        }
                    }
                }
                if 有数字 {
                    Some(值)
                } else {
                    None
                }
            }
            _ => None,
        }
    }
}

fn 解析(串: &str) -> Option<f64> {
    let mut 解 = 计解析 {
        串: 串.as_bytes(),
        位: 0,
    };
    let 值 = 解.加减()?;
    if 解.位 != 解.串.len() || !值.is_finite() {
        return None;
    }
    Some(值)
}
