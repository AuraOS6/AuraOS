//! 在没有内核的宿主机记录面板绘制命令，生成 SVG，不参与系统构建。
#![allow(non_snake_case, dead_code)]
extern crate self as aura_graphics_engine_2;
extern crate self as aura_runtime_2;
pub mod 图形结构 {
    #[derive(Clone, Copy)]
    pub struct 点 {
        pub x: i32,
        pub y: i32,
    }
    impl 点 {
        pub fn 新(x: i32, y: i32) -> Self {
            Self { x, y }
        }
    }
    #[derive(Clone, Copy)]
    pub struct 尺寸 {
        pub 宽: u32,
        pub 高: u32,
    }
    impl 尺寸 {
        pub fn 新(宽: u32, 高: u32) -> Self {
            Self { 宽, 高 }
        }
    }
    #[derive(Clone, Copy)]
    pub struct 矩形 {
        pub x: i32,
        pub y: i32,
        pub 宽: u32,
        pub 高: u32,
    }
    impl 矩形 {
        pub fn 新(x: i32, y: i32, 宽: u32, 高: u32) -> Self {
            Self { x, y, 宽, 高 }
        }
        pub fn 包含(&self, p: 点) -> bool {
            p.x >= self.x
                && p.y >= self.y
                && p.x < self.x + self.宽 as i32
                && p.y < self.y + self.高 as i32
        }
    }
}
pub mod 图形样式 {
    #[derive(Clone, Copy)]
    pub struct 颜色(pub u32);
    impl 颜色 {
        pub fn 从ARGB(c: u32) -> Self {
            Self(c & 0xffffff)
        }
    }
}
use 图形样式::*;
use 图形结构::*;
pub mod 图形渲染 {
    use super::*;
    pub trait 画布 {
        fn 文本(&mut self, p: 点, t: &str, c: 颜色, n: u16);
    }
}
use 图形渲染::*;
pub fn 填圆角矩形(_: &mut dyn 画布, r: 矩形, k: u32, c: 颜色) {
    println!(
        "<rect x='{}' y='{}' width='{}' height='{}' rx='{}' fill='#{:06x}'/>",
        r.x, r.y, r.宽, r.高, k, c.0
    );
}
struct Canvas;
impl 画布 for Canvas {
    fn 文本(&mut self, p: 点, t: &str, c: 颜色, n: u16) {
        println!(
            "<text x='{}' y='{}' font-size='{}' fill='#{:06x}'>{}</text>",
            p.x,
            p.y + n as i32 - 3,
            n,
            c.0,
            t.replace("<", "&lt;")
        );
    }
}
#[path = "mod.rs"]
mod 拼音;
#[path = "查询.rs"]
mod 查询;
fn main() {
    println!("<svg xmlns='http://www.w3.org/2000/svg' viewBox='0 0 388 184' width='388' height='184' font-family='Microsoft YaHei, sans-serif'><rect width='388' height='92' fill='#fffbfe'/><rect y='92' width='388' height='92' fill='#141218'/>");
    for dy in [0, 92] {
        for (s, x, w) in [("shi", 0, 280), ("nihao", 270, 116)] {
            let mut ime = 拼音::输入法::default();
            ime.输入(96);
            for b in s.bytes() {
                ime.输入(b);
            }
            println!("<g transform='translate({} 0)'>", x);
            ime.绘制(&mut Canvas, 尺寸::新(w, 172 + dy), dy > 0);
            println!("</g>");
        }
    }
    println!("</svg>");
}
