// 桌面主循环和软件绘制器在同一个线程轮询 8042。只缓存键态变化，移动不占队列。
// 每条记录包括采样位置和时间，避免把绘制过程中完成的点击发到后来的指针位置。
use core::sync::atomic::{AtomicU64, AtomicU8, AtomicUsize, Ordering};
const 容量: usize = 64;
pub(super) struct 记录 {
    pub x: i16,
    pub y: i16,
    pub 键: u8,
    pub ms: u32,
}
pub(super) struct 序列 {
    数据: [AtomicU64; 容量],
    写: AtomicUsize,
    读: AtomicUsize,
    上次: AtomicU8,
}
impl 序列 {
    pub const fn 新() -> Self {
        Self {
            数据: [const { AtomicU64::new(0) }; 容量],
            写: AtomicUsize::new(0),
            读: AtomicUsize::new(0),
            上次: AtomicU8::new(0),
        }
    }
    pub fn 变化(&self, key: u8) -> bool {
        self.上次.load(Ordering::Relaxed) != key
    }
    pub fn 记录(&self, x: i16, y: i16, key: u8, ms: u32) {
        if !self.变化(key) {
            return;
        }
        let w = self.写.load(Ordering::Relaxed);
        // 队满时保留已记录的事件，下一圈再次采集尚未入队的状态，防止松键丢失。
        if w.wrapping_sub(self.读.load(Ordering::Acquire)) >= 容量 {
            return;
        }
        let pos = (x.clamp(0, 16383) as u64) | ((y.clamp(0, 16383) as u64) << 14);
        self.数据[w % 容量].store(
            pos | (((key & 7) as u64) << 28) | ((ms as u64) << 32),
            Ordering::Relaxed,
        );
        self.上次.store(key, Ordering::Relaxed);
        self.写.store(w.wrapping_add(1), Ordering::Release);
    }
    pub fn 取(&self) -> Option<记录> {
        let r = self.读.load(Ordering::Relaxed);
        if r == self.写.load(Ordering::Acquire) {
            return None;
        }
        let v = self.数据[r % 容量].load(Ordering::Relaxed);
        self.读.store(r.wrapping_add(1), Ordering::Release);
        Some(记录 {
            x: (v & 16383) as i16,
            y: ((v >> 14) & 16383) as i16,
            键: ((v >> 28) & 7) as u8,
            ms: (v >> 32) as u32,
        })
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn quick_pair_while_drawing() {
        let q = 序列::新();
        for (i, k) in [1, 1, 0, 1, 0, 0, 2, 0].into_iter().enumerate() {
            q.记录(321 + i as i16, 1079, k, 200 + i as u32 * 9);
        }
        for (i, k) in [(0, 1), (2, 0), (3, 1), (4, 0), (6, 2), (7, 0)] {
            let e = q.取().unwrap();
            assert_eq!(
                (e.x, e.y, e.键, e.ms),
                (321 + i, 1079, k, 200 + i as u32 * 9)
            );
        }
        assert!(q.取().is_none());
    }
    #[test]
    fn wrap_and_recover() {
        let q = 序列::新();
        for _ in 0..4 {
            for i in 0..容量 {
                q.记录(0, 0, [1, 3][i % 2], i as u32);
            }
            q.记录(0, 0, 0, 66);
            for i in 0..容量 {
                assert_eq!(q.取().unwrap().ms, i as u32);
            }
            assert!(q.变化(0));
            q.记录(0, 0, 0, 67);
            assert_eq!(q.取().unwrap().键, 0);
        }
    }
}
