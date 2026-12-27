//! 双桌面镜像共用偏好，持久性取决于家目录所在的文件系统。
use crate::{写文件, 家目录, 文件长度, 读文件};

pub fn 可切换() -> bool {
    [
        "/run/Aura图形引擎2.0/Aura图形引擎2.0.aua\0",
        "/run/Aura桌面2.0/session.aua\0",
        "/run/Aura桌面2.0/Aura桌面2.0.aua\0",
        "/run/Material桌面/Material桌面.aua\0",
    ]
    .iter()
    .all(|路径| 文件长度(路径.as_bytes()) > 12)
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
    // 显式 gui -1/-2 可以覆盖上次风格。即使目标与旧偏好相同，也要能识别本次切换。
    let mut 核对 = [0; 3];
    let 序号 = if 读文件(&路, &mut 核对) == 2 {
        核对[1].wrapping_add(1)
    } else {
        1
    };
    let 偏好 = [值, 序号];
    写文件(&路, &偏好) && 读文件(&路, &mut 核对) == 2 && 核对[..2] == 偏好
}

pub fn 布局文件() -> Option<[u8; 256]> {
    let mut 路 = [0; 256];
    let 家 = 家目录();
    if 家.is_null() {
        return None;
    }
    let 尾 = b"/desktop-layout.bin\0";
    for i in 0..=路.len() - 尾.len() {
        let b = unsafe { *家.add(i) };
        if b == 0 {
            if i == 0 {
                return None;
            }
            路[i..i + 尾.len()].copy_from_slice(尾);
            return Some(路);
        }
        路[i] = b;
    }
    None
}
