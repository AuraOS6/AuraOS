//! Aura 计算器 2.0 —— 可执行入口。
//!
//! 运行在桌面为它创建的独立窗口中；客户区由计算器应用自己绘制。

#![no_std]
#![allow(non_snake_case)]

use core::panic::PanicInfo;
use aura_calculator_2::计算器;
use aura_graphics_engine_2::图形行为::事件;
use aura_graphics_engine_2::图形渲染::画布;
use aura_runtime_2 as 运行时;
use aura_runtime_2::应用 as 应用接口;

#[panic_handler]
fn 恐慌(_: &PanicInfo) -> ! {
    运行时::退出(101)
}

#[no_mangle]
pub extern "C" fn exit_app(code: i32) {
    运行时::退出(code)
}

struct 壳 {
    应: 计算器,
}

impl 应用接口 for 壳 {
    fn 调整(&mut self, 宽: u32, 高: u32) {
        self.应.调整(宽, 高);
    }

    fn 事件(&mut self, 输入: &事件) {
        self.应.事件(输入);
    }

    fn 更新(&mut self) { self.应.检查外观(); }

    fn 需要重绘(&self) -> bool {
        self.应.需要重绘()
    }

    fn 绘制(&mut self, 画布: &mut dyn 画布) {
        self.应.绘制(画布);
    }

    fn 光标增量(&mut self, _画布: &mut dyn 画布) -> bool {
        // 指针由桌面合成器盖在窗口之上；内容没变时不需要重画客户区。
        // 返回 true 表示“仅指针路径已处理”，计算器保持静止帧零光栅化。
        true
    }
}

#[no_mangle]
pub extern "C" fn main(_argc: i32, _argv: *const *const u8) -> i32 {
    let mut 应用 = 壳 { 应: 计算器::新建() };
    运行时::跑应用(&mut 应用)
}
