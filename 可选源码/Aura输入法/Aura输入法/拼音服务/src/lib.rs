//! 桌面、试打窗口与其他用户态应用共享同一份离线词典。
#![no_std]
#![allow(non_snake_case)]
#[path = "../../src/查询.rs"]
mod 查询;

#[panic_handler]
fn 恐慌(_: &core::panic::PanicInfo) -> ! {
    loop {
        core::hint::spin_loop();
    }
}

// 共享库不链接用户态运行时。以逐字节比较满足 core 的字符串比较调用。
#[no_mangle]
pub unsafe extern "C" fn memcmp(a: *const u8, b: *const u8, n: usize) -> i32 {
    for i in 0..n {
        let d = *a.add(i) as i32 - *b.add(i) as i32;
        if d != 0 {
            return d;
        }
    }
    0
}
#[no_mangle]
pub unsafe extern "C" fn bcmp(a: *const u8, b: *const u8, n: usize) -> i32 {
    memcmp(a, b, n)
}
