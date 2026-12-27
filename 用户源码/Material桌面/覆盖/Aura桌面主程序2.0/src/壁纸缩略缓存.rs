//! Material 版的六张系统壁纸按打包顺序读取预览。大图仍按需解码。
pub const 宽: u32 = 352;
pub const 高: u32 = 198;
const 单图字节: usize = (宽 * 高 * 4) as usize;
const 预览: &[u8; 单图字节 * 6] = include_bytes!("../../../缩略图.bgra");

pub fn 取字节(序: usize) -> Option<&'static [u8]> {
    预览.chunks_exact(单图字节).nth(序)
}
