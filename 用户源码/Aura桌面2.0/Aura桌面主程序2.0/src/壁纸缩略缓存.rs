//! 运行时壁纸缩略图缓存：直接用媒体解码器现解 PNG，双线性压到 118×66。
//! 不嵌入、不预生成任何缩略图像素；同一路径只解码一次，失败也记录避免反复重试。

pub const 宽: u32 = 118;
pub const 高: u32 = 66;
const 像素数: usize = (宽 as usize) * (高 as usize);
const 容量: usize = 48;

static mut 像素: [u32; 像素数 * 容量] = [0; 像素数 * 容量];
static mut 哈希: [u64; 容量] = [0; 容量];
static mut 状态: [u8; 容量] = [0; 容量]; // 0=空 1=已生成 2=失败

fn 路径哈希(路径: &str) -> u64 {
    let mut h = 0xcbf29ce484222325u64;
    for b in 路径.as_bytes() {
        h ^= *b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    h | 1
}

fn 槽(路径: &str) -> usize {
    let h = 路径哈希(路径);
    let 基 = (h as usize) % 容量;
    unsafe {
        let mut i = 0usize;
        while i < 容量 {
            let s = (基 + i) % 容量;
            if 状态[s] != 0 && 哈希[s] == h {
                return s;
            }
            if 状态[s] == 0 {
                return s;
            }
            i += 1;
        }
    }
    基
}

pub fn 已尝试(路径: &str) -> bool {
    let h = 路径哈希(路径);
    unsafe {
        let mut i = 0usize;
        while i < 容量 {
            if 状态[i] != 0 && 哈希[i] == h {
                return true;
            }
            i += 1;
        }
    }
    false
}

pub fn 取字节(路径: &str) -> Option<&'static [u8]> {
    let h = 路径哈希(路径);
    unsafe {
        let mut i = 0usize;
        while i < 容量 {
            if 状态[i] == 1 && 哈希[i] == h {
                let p = core::ptr::addr_of!(像素)
                    .cast::<u32>()
                    .add(i * 像素数);
                return Some(core::slice::from_raw_parts(p.cast::<u8>(), 像素数 * 4));
            }
            i += 1;
        }
    }
    None
}

pub fn 标失败(路径: &str) {
    let s = 槽(路径);
    unsafe {
        哈希[s] = 路径哈希(路径);
        状态[s] = 2;
    }
}

fn 通道混(a: u32, b: u32, w: u32) -> u32 {
    (a * (256 - w) + b * w + 128) >> 8
}

/// 现解出来的 ARGB 源图写入缓存；采用双线性缩放，返回是否成功。
pub fn 写入(路径: &str, 源: &[u32], 源宽: u32, 源高: u32) -> bool {
    if 源宽 == 0 || 源高 == 0 || 源.len() < (源宽 as usize) * (源高 as usize) {
        return false;
    }
    let s = 槽(路径);
    let 基 = s * 像素数;
    unsafe {
        let 出 = &mut *core::ptr::addr_of_mut!(像素);
        let mut y = 0u32;
        while y < 高 {
            let mut fy = (y as f32 + 0.5) * 源高 as f32 / 高 as f32 - 0.5;
            if fy < 0.0 {
                fy = 0.0;
            }
            if fy > (源高 - 1) as f32 {
                fy = (源高 - 1) as f32;
            }
            let y0 = fy as usize;
            let y1 = (y0 + 1).min(源高 as usize - 1);
            let wy = ((fy - y0 as f32) * 256.0) as u32;
            let mut x = 0u32;
            while x < 宽 {
                let mut fx = (x as f32 + 0.5) * 源宽 as f32 / 宽 as f32 - 0.5;
                if fx < 0.0 {
                    fx = 0.0;
                }
                if fx > (源宽 - 1) as f32 {
                    fx = (源宽 - 1) as f32;
                }
                let x0 = fx as usize;
                let x1 = (x0 + 1).min(源宽 as usize - 1);
                let wx = ((fx - x0 as f32) * 256.0) as u32;
                let p00 = 源[y0 * 源宽 as usize + x0];
                let p01 = 源[y0 * 源宽 as usize + x1];
                let p10 = 源[y1 * 源宽 as usize + x0];
                let p11 = 源[y1 * 源宽 as usize + x1];
                let 插 = |移: u32| -> u32 {
                    let a = 通道混((p00 >> 移) & 255, (p01 >> 移) & 255, wx);
                    let b = 通道混((p10 >> 移) & 255, (p11 >> 移) & 255, wx);
                    通道混(a, b, wy)
                };
                出[基 + (y * 宽 + x) as usize] = 0xFF00_0000 | (插(16) << 16) | (插(8) << 8) | 插(0);
                x += 1;
            }
            y += 1;
        }
        哈希[s] = 路径哈希(路径);
        状态[s] = 1;
    }
    true
}
