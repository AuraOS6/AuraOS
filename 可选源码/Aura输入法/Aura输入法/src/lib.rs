#![no_std]
#![allow(non_snake_case)]
#[path = "mod.rs"]
mod 拼音;
pub use 拼音::{输入法, 结果};
