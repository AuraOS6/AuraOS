//! 全局真实目录浏览弹层。打开时从家目录/给定起点现场列出 VFS，点击目录进入，
//! 点击文件返回绝对路径；支持“打开文件”和“选择壁纸位置”两种用途。
#![no_std]
#![allow(non_snake_case)]

use aura_graphics_engine_2::图形渲染::画布;
use aura_graphics_engine_2::图形结构::{点, 矩形};
use aura_graphics_engine_2::图形样式::颜色;
use aura_graphics_engine_2::文本;
use aura_runtime_2 as 运行时;

pub const 打开文件: u8 = 0;
pub const 选择壁纸位置: u8 = 1;
const 最多项: usize = 32;

pub enum 选择 {
    无,
    取消,
    文件(文本<192>),
    目录(文本<192>),
}

pub struct 文件选择器 {
    开: bool,
    模式: u8,
    目录: 文本<192>,
    项: [文本<72>; 最多项],
    是目录: [bool; 最多项],
    数: usize,
}

impl 文件选择器 {
    pub const fn 新建() -> Self {
        Self { 开: false, 模式: 打开文件, 目录: 文本::空(), 项: [文本::空(); 最多项], 是目录: [false; 最多项], 数: 0 }
    }
    pub fn 已打开(&self) -> bool { self.开 }
    pub fn 当前目录(&self) -> &str { self.目录.取() }
    pub fn 关闭(&mut self) { self.开 = false; }

    fn 家目录() -> 文本<192> {
        let mut 出: 文本<192> = 文本::空();
        unsafe {
            let p = 运行时::家目录();
            if !p.is_null() {
                let mut n = 0usize;
                while n < 150 && *p.add(n) != 0 { let _ = 出.追加(*p.add(n) as char); n += 1; }
            }
        }
        if 出.为空() { let _ = 出.追加_str("/usr/root"); }
        出
    }

    pub fn 打开(&mut self, 起始: &str, 模式: u8) {
        self.模式 = 模式;
        self.开 = true;
        self.目录 = 文本::空();
        if !起始.is_empty() { let _ = self.目录.设(起始); }
        if self.目录.为空() { self.目录 = Self::家目录(); }
        self.刷新();
    }

    fn 刷新(&mut self) {
        let mut 项: [文本<72>; 最多项] = [文本::空(); 最多项];
        let mut 目录表: [bool; 最多项] = [false; 最多项];
        let mut n = 0usize;
        if self.目录.取() != "/" { let _ = 项[0].设(".."); 目录表[0] = true; n = 1; }
        let 路径 = self.目录;
        let pb = 路径.取().as_bytes();
        let mut 路 = [0u8; 193];
        let 长 = pb.len().min(191);
        路[..长].copy_from_slice(&pb[..长]);
        路[长] = 0;
        let 数 = &mut n;
        let 项表 = &mut 项;
        let 目录标志 = &mut 目录表;
        let 过滤 = self.模式 == 选择壁纸位置;
        运行时::列目录(&路[..=长], &mut |名: &str, 是目录: bool| {
            if *数 >= 最多项 || 名 == "." || 名.is_empty() { return; }
            if !是目录 && 过滤 {
                let b = 名.as_bytes();
                if b.len() < 4 || b[b.len() - 1].to_ascii_lowercase() != b'g'
                    || b[b.len() - 3].to_ascii_lowercase() != b'p' || b[b.len() - 2] != b'n' { return; }
            }
            if 项表[*数].设(名) { 目录标志[*数] = 是目录; *数 += 1; }
        });
        self.项 = 项; self.是目录 = 目录表; self.数 = n;
    }

    fn 进入(&mut self, 名: &str) {
        if 名 == ".." {
            let 原 = self.目录;
            let s = 原.取().trim_end_matches('/');
            let 上 = match s.rfind('/') { Some(0) => "/", Some(k) => &s[..k], None => "/" };
            self.目录.设(上);
        } else {
            let mut 新 = self.目录;
            if !新.取().ends_with('/') { let _ = 新.追加('/'); }
            if !新.追加_str(名) { return; }
            self.目录 = 新;
        }
        self.刷新();
    }

    pub fn 处理键盘(&mut self, 码: u32) -> 选择 {
        if !self.开 { return 选择::无; }
        if 码 == 27 { self.开 = false; return 选择::取消; }
        if 码 == 8 && self.目录.取() != "/" {
            let mut 上: 文本<72> = 文本::空();
            上.设("..");
            self.进入(上.取());
        } else if (码 == 13 || 码 == 10) && self.模式 == 选择壁纸位置 {
            self.开 = false;
            return 选择::目录(self.目录);
        }
        选择::无
    }

    pub fn 处理按下(&mut self, p: 点, 屏宽: u32, 屏高: u32) -> 选择 {
        if !self.开 { return 选择::无; }
        let 面 = 面板盒(屏宽, 屏高);
        if !面.包含(p) { self.开 = false; return 选择::取消; }
        if self.模式 == 选择壁纸位置 && 确认钮盒(面).包含(p) {
            self.开 = false;
            return 选择::目录(self.目录);
        }
        let 顶数 = if self.模式 == 选择壁纸位置 { 128 } else { 84 };
        let 可见 = ((面.高 as i32 - 顶数 - 28) / 32).max(1) as usize;
        for i in 0..self.数.min(可见) {
            let 行 = 矩形::新(面.x + 14, 面.y + 顶数 + i as i32 * 32, 面.宽.saturating_sub(28), 30);
            if 行.包含(p) {
                let 名暂 = self.项[i];
                let 名 = 名暂.取();
                if self.是目录[i] { self.进入(名); return 选择::无; }
                let mut 全 = self.目录;
                if !全.取().ends_with('/') { let _ = 全.追加('/'); }
                if 全.追加_str(名) { self.开 = false; return 选择::文件(全); }
                return 选择::无;
            }
        }
        选择::无
    }

    pub fn 绘制(&self, 目标: &mut dyn 画布, 宽: u32, 高: u32) {
        if !self.开 || 宽 == 0 || 高 == 0 { return; }
        let 全面 = 矩形::新(0, 0, 宽, 高);
        目标.填矩形(全面, 颜色::rgba(2, 9, 19, 150));
        let 面 = 面板盒(宽, 高);
        let 边 = 颜色::从ARGB(0xFF315A79);
        let 底 = 颜色::从ARGB(0xFF11283E);
        let 主 = 颜色::rgba(239, 245, 252, 255);
        let 次 = 颜色::rgba(151, 179, 204, 255);
        let 亮 = 颜色::rgba(76, 194, 255, 255);
        运行时::填圆角矩形(目标, 面, 12, 边);
        运行时::填圆角矩形(目标, 矩形::新(面.x + 1, 面.y + 1, 面.宽 - 2, 面.高 - 2), 11, 底);
        let 题 = if self.模式 == 选择壁纸位置 { "选择壁纸位置" } else { "打开本地文件" };
        目标.文本(点::新(面.x + 20, 面.y + 15), 题, 主, 17);
        目标.文本(点::新(面.x + 20, 面.y + 47), self.目录.取(), 亮, 13);
        目标.填矩形(矩形::新(面.x + 16, 面.y + 75, 面.宽 - 32, 1), 边);
        let 顶数 = if self.模式 == 选择壁纸位置 { 128 } else { 84 };
        let 可见 = ((面.高 as i32 - 顶数 - 28) / 32).max(1) as usize;
        for i in 0..self.数.min(可见) {
            let y = 面.y + 顶数 + i as i32 * 32;
            let 名 = self.项[i].取();
            let mut 显: 文本<82> = 文本::空();
            if self.是目录[i] { let _ = 显.追加_str("▸ "); }
            let _ = 显.追加_str(名);
            目标.文本(点::新(面.x + 24, y + 6), 显.取(), if self.是目录[i] { 亮 } else { 主 }, 14);
        }
        if self.数 == 0 { 目标.文本(点::新(面.x + 22, 面.y + 顶数 + 8), "此目录为空", 次, 14); }
        let 提示 = if self.模式 == 选择壁纸位置 {
            "点击目录进入 / 返回，点击 PNG 直接设为壁纸 · Esc 取消"
        } else { "点击目录进入 / 返回，点击文件打开 · Esc 取消" };
        目标.文本(点::新(面.x + 20, 面.y + 面.高 as i32 - 30), 提示, 次, 12);
        if self.模式 == 选择壁纸位置 {
            let 钮 = 确认钮盒(面);
            运行时::填圆角矩形(目标, 钮, 8, 颜色::从ARGB(0xFF2F8BFF));
            let 文 = "使用当前文件夹";
            let w = 文.chars().map(|c| if (c as u32) < 128 { 8 } else { 16 }).sum::<u32>() as i32;
            目标.文本(点::新(钮.x + (钮.宽 as i32 - w) / 2, 钮.y + 7), 文, 颜色::rgba(255, 255, 255, 255), 14);
        }
    }
}

fn 面板盒(宽: u32, 高: u32) -> 矩形 {
    let 面宽 = 540.min(宽.saturating_sub(24)).max(200);
    let 面高 = (高 as i32 - 120).clamp(210, 510) as u32;
    矩形::新((宽 as i32 - 面宽 as i32) / 2, 76, 面宽, 面高)
}
fn 确认钮盒(面: 矩形) -> 矩形 {
    矩形::新(面.x + 20, 面.y + 面.高 as i32 - 86, 164, 36)
}
