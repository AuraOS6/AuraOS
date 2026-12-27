//! 双桌面镜像共用偏好，持久性取决于家目录所在的文件系统。
use crate::{写文件, 家目录, 文件长度, 读文件};

pub fn 可切换() -> bool {
    ["session.aua", "material.aua", "Aura图形引擎2.0.aua"]
        .iter()
        .all(|名| {
            let mut 路 = [0u8; 128];
            let 前缀 = "/run/Aura图形引擎2.0/".as_bytes();
            let 长 = 前缀.len() + 名.len();
            路[..前缀.len()].copy_from_slice(前缀);
            路[前缀.len()..长].copy_from_slice(名.as_bytes());
            文件长度(&路[..=长]) > 12
        })
}

pub fn 保存(材质: bool) -> bool {
    if !可切换() {
        return false;
    }
    let 家 = 家目录();
    if 家.is_null() {
        return false;
    }
    let mut 路 = [0u8; 256];
    let 后缀 = b"/desktop-style.cfg\0";
    let mut n = 0;
    // sys_get_home_dir 与运行时的其他配置使用同一个 NUL 结尾的目录串。
    while n + 后缀.len() < 路.len() {
        let b = unsafe { *家.add(n) };
        if b == 0 {
            break;
        }
        路[n] = b;
        n += 1;
    }
    if n == 0 || n + 后缀.len() >= 路.len() {
        return false;
    }
    路[n..n + 后缀.len()].copy_from_slice(后缀);
    let 值 = if 材质 { b'M' } else { b'G' };
    let mut 核对 = [0; 2];
    写文件(&路, &[值]) && 读文件(&路, &mut 核对) == 1 && 核对[0] == 值
}
