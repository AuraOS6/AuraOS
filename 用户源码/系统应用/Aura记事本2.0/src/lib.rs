#![no_std]
#![allow(non_snake_case)]

#[path = "记事本.rs"]
mod 实现;
pub use 实现::记事本;
