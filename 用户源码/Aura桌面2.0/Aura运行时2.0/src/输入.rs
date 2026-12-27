#[path = "按键队列.rs"]
mod 按键队列;
static 键流: 按键队列::序列 = 按键队列::序列::新();
#[inline]
fn 捕获按键() {
    let key = unsafe { mouse_get_buttons() } & 7;
    if 键流.变化(key) {
        let (mut x, mut y) = (0, 0);
        unsafe { mouse_get_position(&mut x, &mut y) };
        键流.记录(x, y, key, (微秒() / 1000) as u32);
    }
}
#[inline]
fn 读取输入包() {
    for _ in 0..128 {
        if unsafe { ps2_input_poll_ex() } == 0 {
            break;
        }
        捕获按键();
    }
}
/// 一次轮询的结果。
pub struct 输入结果 {
    pub 按键时刻: u32,
    pub 位置: 点,
    pub 移动: bool,
    /// 本帧新按下的键位（bit0 左 / bit1 右 / bit2 中）。
    pub 按下位: u8,
    /// 本帧松开的键位。
    pub 抬起位: u8,
    /// 本圈取到的一个键盘字符（没有则 `None`）。
    pub 字符: Option<u8>,
    /// 本圈累计的滚轮档数（正=向下；0 = 没滚）。
    pub 滚轮: i16,
}

/// 鼠标边沿在主循环和绘制时采集，逐个按原顺序派发。
pub struct 输入 {
    上次报x: i16,
    上次报y: i16,
    当前键: u8,
}
impl 输入 {
    pub const fn 新建() -> Self {
        Self {
            上次报x: 0,
            上次报y: 0,
            当前键: 0,
        }
    }
    pub fn 每圈(&mut self, 按键: bool) -> 输入结果 {
        读取输入包();
        unsafe { usb_xhci_poll() };
        捕获按键();
        let (mut x, mut y) = (0, 0);
        let (mut down, mut up, mut ms) = (0, 0, 0);
        if let Some(e) = if 按键 { 键流.取() } else { None } {
            x = e.x;
            y = e.y;
            ms = e.ms;
            down = e.键 & !self.当前键;
            up = self.当前键 & !e.键;
            self.当前键 = e.键;
        } else {
            unsafe { mouse_get_position(&mut x, &mut y) };
        }
        let moved = x != self.上次报x || y != self.上次报y;
        self.上次报x = x;
        self.上次报y = y;
        let c = unsafe { kbd_read_char() };
        输入结果 {
            位置: 点::新(x as i32, y as i32),
            移动: moved,
            按键时刻: ms,
            按下位: down,
            抬起位: up,
            字符: if c < 0 { None } else { Some(c as u8) },
            滚轮: 取滚轮().clamp(i16::MIN as i32, i16::MAX as i32) as i16,
        }
    }
}
