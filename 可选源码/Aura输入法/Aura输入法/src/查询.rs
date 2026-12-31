include!("词典.rs");

// 在行首做二分，避免构建指针表。只在 ASCII 换行处分割 UTF-8。
pub fn 查找(码: &str) -> Option<(&'static str, &'static str)> {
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

/// # Safety
/// 输入为可读的 ASCII 字节，两个输出各指向独立可写 u32。返回值只读，服务常驻期间有效。
#[no_mangle]
pub unsafe extern "C" fn aura_ime_lookup(
    输入: *const u8,
    长: u32,
    键长: *mut u32,
    字节数: *mut u32,
) -> *const u8 {
    if 输入.is_null() || 键长.is_null() || 字节数.is_null() || !(1..=24).contains(&长) {
        return core::ptr::null();
    }
    let 码 = core::slice::from_raw_parts(输入, 长 as usize);
    if !码.iter().all(u8::is_ascii_lowercase) {
        return core::ptr::null();
    }
    // 上面已逐字节检查 ASCII。
    if let Some((键, 词)) = 查找(core::str::from_utf8_unchecked(码)) {
        *键长 = 键.len() as u32;
        *字节数 = 词.len() as u32;
        return 词.as_ptr();
    }
    core::ptr::null()
}

#[test]
fn 公共接口拒绝非法输入() {
    let (mut k, mut n) = (0, 0);
    unsafe {
        for s in ["", "Ni", "12", "中文", "abcdefghijklmnopqrstuvwxyz"] {
            assert!(aura_ime_lookup(s.as_ptr(), s.len() as u32, &mut k, &mut n).is_null());
        }
        assert!(aura_ime_lookup(core::ptr::null(), 2, &mut k, &mut n).is_null());
        assert!(aura_ime_lookup(b"ni".as_ptr(), 2, core::ptr::null_mut(), &mut n).is_null());
    }
}
