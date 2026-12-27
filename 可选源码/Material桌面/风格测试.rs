//! 在宿主机上用内存文件验证桌面偏好，避免测试读写真实用户的家目录。
use std::cell::RefCell;

#[path = "../../用户源码/Aura桌面2.0/Aura运行时2.0/src/风格偏好.rs"]
mod 偏好;

#[derive(Default)]
struct 环境 {
    无家目录: bool,
    缺包: bool,
    只读: bool,
    写入截断: bool,
    内容: Vec<u8>,
}

thread_local! {
    static 文件: RefCell<环境> = RefCell::new(环境::default());
}

fn 家目录() -> *const u8 {
    if 文件.with(|f| f.borrow().无家目录) {
        std::ptr::null()
    } else {
        b"/usr/root\0".as_ptr()
    }
}

fn 文件长度(路径: &[u8]) -> u32 {
    assert!(路径.starts_with(b"/run/") && 路径.ends_with(b".aua\0"));
    if 路径.ends_with("/Material桌面.aua\0".as_bytes()) && 文件.with(|f| f.borrow().缺包) {
        0
    } else {
        4096
    }
}

fn 读文件(路径: &[u8], 数据: &mut [u8]) -> usize {
    assert!(路径.starts_with(b"/usr/root/desktop-style.cfg\0"));
    文件.with(|f| {
        let f = f.borrow();
        let n = f.内容.len().min(数据.len());
        数据[..n].copy_from_slice(&f.内容[..n]);
        n
    })
}

fn 写文件(路径: &[u8], 数据: &[u8]) -> bool {
    assert!(路径.starts_with(b"/usr/root/desktop-style.cfg\0"));
    文件.with(|f| {
        let mut f = f.borrow_mut();
        if f.只读 {
            return false;
        }
        f.内容 = 数据.to_vec();
        if f.写入截断 {
            f.内容.pop();
        }
        true
    })
}

#[test]
fn 兼容旧偏好并识别同一目标的重复切换() {
    文件.with(|f| f.borrow_mut().内容 = vec![b'M']);
    for (i, 材质) in [true, true, false].into_iter().enumerate() {
        assert!(偏好::保存(材质));
        文件.with(|f| {
            assert_eq!(f.borrow().内容, [if 材质 { b'M' } else { b'G' }, (i + 1) as u8]);
        });
    }
    文件.with(|f| f.borrow_mut().内容 = vec![b'G', 255]);
    assert!(偏好::保存(true));
    文件.with(|f| assert_eq!(f.borrow().内容, [b'M', 0]));
    assert!(偏好::布局文件().unwrap().starts_with(b"/usr/root/desktop-layout.bin\0"));
}

#[test]
fn 缺少桌面包或写入失败时不退出当前桌面() {
    文件.with(|f| f.borrow_mut().缺包 = true);
    assert!(!偏好::可切换());
    assert!(!偏好::保存(true));
    文件.with(|f| *f.borrow_mut() = 环境 { 无家目录: true, ..环境::default() });
    assert!(!偏好::保存(true));
    assert!(偏好::布局文件().is_none());
    文件.with(|f| *f.borrow_mut() = 环境 { 只读: true, ..环境::default() });
    assert!(!偏好::保存(true));
    文件.with(|f| *f.borrow_mut() = 环境 { 写入截断: true, ..环境::default() });
    assert!(!偏好::保存(true));
}
