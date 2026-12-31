//! Aura 输入法安装包入口：离线拼音词典随包自带，
//! 安装到 /run/Aura输入法/Aura输入法.aua 后由托盘输入法列表收录并启用中文组字。
#![no_std]
#![allow(non_snake_case)]
use aura_graphics_engine_2::{
    图形样式::颜色,
    图形渲染::画布,
    图形结构::{尺寸, 点, 矩形},
    图形行为::{事件, 按键},
    文本,
};
use aura_ime::{结果, 输入法};
use aura_runtime_2 as 运行时;

#[panic_handler]
fn 恐慌(_: &core::panic::PanicInfo) -> ! {
    运行时::退出(101)
}
#[no_mangle]
pub extern "C" fn exit_app(code: i32) {
    运行时::退出(code)
}

struct 试打 {
    拼音: 输入法,
    内容: 文本<256>,
    屏: 尺寸,
    脏: bool,
}
impl 试打 {
    fn 输入(&mut self, 码: u32) {
        // 桌面已提交的汉字直接显示，不再次组字。
        if 码 > 127 {
            if let Some(c) = char::from_u32(码) {
                self.拼音.取消();
                self.内容.追加(c);
            }
        } else {
            match self.拼音.输入(码 as u8) {
                结果::上屏(词) => {
                    self.内容.追加_str(词);
                }
                结果::刷新 => {}
                结果::直通 => match 码 {
                    8 | 127 => self.内容.退格(),
                    27 => self.内容 = 文本::空(),
                    32..=126 => {
                        self.内容.追加(码 as u8 as char);
                    }
                    _ => {}
                },
            }
        }
        self.脏 = true;
    }
}

impl 运行时::应用 for 试打 {
    fn 调整(&mut self, 宽: u32, 高: u32) {
        self.屏 = 尺寸::新(宽, 高);
        self.脏 = true;
    }
    fn 事件(&mut self, 输入: &事件) {
        match *输入 {
            事件::键盘 {
                码, 按下: true, ..
            } => self.输入(码),
            事件::按下 {
                位置, 键: 按键::左,
            ..
            } => {
                let 坞 = 矩形::新(0, self.屏.高.saturating_sub(64) as i32, self.屏.宽, 64);
                if let Some(c) = self.拼音.点击(self.屏, 坞, 位置) {
                    if c != 0 {
                        self.输入(c as u32);
                    }
                }
            }
            _ => {}
        }
    }
    fn 更新(&mut self) {}
    fn 需要重绘(&self) -> bool {
        self.脏
    }
    fn 光标增量(&mut self, _: &mut dyn 画布) -> bool {
        true
    }
    fn 绘制(&mut self, 画: &mut dyn 画布) {
        let 区 = 矩形::新(0, 0, self.屏.宽, self.屏.高);
        画.设裁剪(区);
        画.填矩形(区, 颜色::从ARGB(0xfffffbfe));
        画.文本(点::新(20, 18), "Aura 输入法", 颜色::从ARGB(0xff4cc2ff), 16);
        画.文本(
            点::新(20, 46),
            if self.拼音.中文 {
                "当前：中文拼音   ` 切换英文   空格/1-5 选词   Esc 取消"
            } else {
                "当前：英文直通   ` 切换中文拼音"
            },
            颜色::从ARGB(0xffb0b0b0),
            16,
        );
        let mut x = 20;
        let mut y = 82;
        for 字 in self.内容.取().chars() {
            let 宽 = if 字.is_ascii() { 8 } else { 16 };
            if x + 宽 > self.屏.宽 as i32 - 20 {
                x = 20;
                y += 22;
            }
            if y + 16 > self.屏.高 as i32 - 164 {
                break;
            }
            画.文本(
                点::新(x, y),
                字.encode_utf8(&mut [0; 4]),
                颜色::从ARGB(0xff1d1b20),
                16,
            );
            x += 宽;
        }
        self.拼音.绘制(画, self.屏, false);
        self.脏 = false;
    }
}
#[no_mangle]
pub extern "C" fn main(_argc: i32, _argv: *const *const u8) -> i32 {
    let mut 应用 = 试打 {
        拼音: 输入法::default(),
        内容: 文本::空(),
        屏: 尺寸::新(0, 0),
        脏: true,
    };
    应用.拼音.中文 = true;
    运行时::跑应用(&mut 应用)
}
