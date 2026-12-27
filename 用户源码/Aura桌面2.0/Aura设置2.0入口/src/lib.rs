//! # Aura 设置 2.0 —— 可执行入口
//!
//! 壳负责三件事：配置文件读写、主题生效、系统信息与电源；
//! 19 页行表与交互在 `Aura设置2.0`，平台在 `Aura运行时2.0`。

#![no_std]
#![allow(non_snake_case)]

use core::panic::PanicInfo;

use aura_graphics_engine_2::图形行为::{事件, 按键};
use aura_graphics_engine_2::图形渲染::画布;
use aura_graphics_engine_2::图形结构::{点, 矩形};
use aura_graphics_engine_2::图形样式::颜色;
use aura_graphics_engine_2::文本;
use aura_runtime_2 as 运行时;
use aura_runtime_2::应用 as 应用接口;
use aura_settings_2::宿主::{系统信息, 配置容量};
use aura_settings_2::宿主接口 as 宿主;
use aura_settings_2::{动作, 设置, 设置快照};

#[panic_handler]
fn 恐慌(_: &PanicInfo) -> ! {
    运行时::退出(101)
}

#[no_mangle]
pub extern "C" fn exit_app(code: i32) {
    运行时::退出(code)
}

extern "C" {
    fn desktop_set_theme(深色: i32);
    fn mem_get_total_bytes() -> u64;
    fn mem_get_free_bytes() -> u64;
    fn sched_cpu_count() -> u32;
    fn kapi_gettime_ms() -> u64;
}

// ============================================================================
// 宿主
// ============================================================================

static mut 路径缓冲: [u8; 256] = [0; 256];
static mut 配置缓冲: [u8; 配置容量] = [0; 配置容量];
static mut 壁纸目录缓冲: [u8; 256] = [0; 256];
static mut 壁纸配置缓冲: [u8; 256] = [0; 256];

/// 家目录 + 后缀 → NUL 结尾 C 串，返回可用切片。
unsafe fn 家路径(缓冲: &'static mut [u8], 后缀: &[u8]) -> &'static [u8] {
    let 家 = 运行时::家目录();
    let mut 长 = 0usize;
    if !家.is_null() {
        while 长 + 1 < 缓冲.len() && *家.add(长) != 0 {
            缓冲[长] = *家.add(长);
            长 += 1;
        }
    }
    for b in 后缀 {
        if 长 < 缓冲.len() {
            缓冲[长] = *b;
            长 += 1;
        }
    }
    &缓冲[..长]
}

/// 配置文件路径：`<家目录>/settings.json`（键名与第 1 代完全一致）。
fn 配置路径() -> &'static [u8] {
    unsafe {
        let 缓冲 = &mut *core::ptr::addr_of_mut!(路径缓冲);
        let 家 = 运行时::家目录();
        let mut 长 = 0usize;
        if !家.is_null() {
            while 长 + 1 < 缓冲.len() && *家.add(长) != 0 {
                缓冲[长] = *家.add(长);
                长 += 1;
            }
        }
        for 字节 in "/settings.json\0".as_bytes() {
            if 长 + 1 >= 缓冲.len() {
                break;
            }
            缓冲[长] = *字节;
            长 += 1;
        }
        &缓冲[..长]
    }
}

fn 写数(出: &mut 文本<20>, mut 值: u32) {
    let mut 位 = [0u8; 10];
    let mut 长 = 0usize;
    if 值 == 0 {
        出.追加('0');
        return;
    }
    while 值 > 0 && 长 < 位.len() {
        位[长] = b'0' + (值 % 10) as u8;
        值 /= 10;
        长 += 1;
    }
    while 长 > 0 {
        长 -= 1;
        出.追加(位[长] as char);
    }
}

// ============================================================================
// 壁纸选择 / 导入对话框（第 1 代 wb_open 的 2.0 实现）
// ============================================================================

const 壁纸项最多: usize = 12;
const 壁纸项容量: usize = 96;
const 缩略宽: u32 = 64;
const 缩略高: u32 = 36;
const 缩略像素: usize = (缩略宽 as usize) * (缩略高 as usize);

/* 内置壁纸预览图：由共享服务库 /run/aura服务/图像解码服务.aua 的 aura_img_decode
   直接解码 PNG 后最近邻缩到 64×36（BSS，约 36KB）。 */
static mut 壁纸缩略图: [[u32; 缩略像素]; 4] = [[0; 缩略像素]; 4];
static mut 壁纸缩略有: [bool; 4] = [false; 4];
static mut 壁纸项来源: [[u8; 128]; 4] = [[0; 128]; 4];
static mut 壁纸项路径长: [usize; 4] = [0; 4];
static mut 壁纸项偏移: [u32; 4] = [0; 4];
static mut 壁纸项大小: [u32; 4] = [0; 4];
static mut 壁纸项可解: [bool; 4] = [false; 4];

/// 扫描 /run/aura_res/wallpapers*.pack（AURAWAL1 归档，与桌面同一批内置壁纸），
/// 记录前 4 张的包路径与偏移/长度，供预览图按需解码。
fn 扫描壁纸包() {
    unsafe {
        for i in 0..4 {
            壁纸缩略有[i] = false;
            壁纸项可解[i] = false;
            壁纸项路径长[i] = 0;
            壁纸项偏移[i] = 0;
            壁纸项大小[i] = 0;
        }
    }
    let mut 包: [[u8; 128]; 8] = [[0; 128]; 8];
    let mut 包长: [usize; 8] = [0; 8];
    let mut 包数 = 0usize;
    运行时::列目录(b"/run/aura_res\0", &mut |名, 是目录| {
        if 是目录 || 包数 >= 8 || !名.starts_with("wallpapers") || !名.ends_with(".pack") {
            return;
        }
        let mut 路 = [0u8; 128];
        let 前缀 = b"/run/aura_res/";
        let mut n = 0usize;
        for &b in 前缀 {
            路[n] = b;
            n += 1;
        }
        for &b in 名.as_bytes() {
            if n < 127 {
                路[n] = b;
                n += 1;
            }
        }
        包[包数] = 路;
        包长[包数] = n;
        包数 += 1;
    });
    // 按包名排序（wallpapers01..），与桌面 builtin 序号一致。
    let mut i = 1usize;
    while i < 包数 {
        let mut j = i;
        while j > 0 && 包[j - 1][..包长[j - 1]] > 包[j][..包长[j]] {
            包.swap(j - 1, j);
            包长.swap(j - 1, j);
            j -= 1;
        }
        i += 1;
    }
    let mut 已取 = 0usize;
    for p in 0..包数 {
        if 已取 >= 4 {
            break;
        }
        let 路 = 包[p];
        let n = 包长[p];
        let 切片 = &路[..=n];
        let mut 头 = [0u8; 12];
        if 运行时::读文件范围(切片, 0, &mut 头) != 12 || &头[..8] != b"AURAWAL1" {
            continue;
        }
        let 包内 = u32::from_le_bytes([头[8], 头[9], 头[10], 头[11]]) as usize;
        if 包内 == 0 || 包内 > 32 {
            continue;
        }
        let mut 表 = [0u8; 32 * 8];
        let 表长 = 包内 * 8;
        if 运行时::读文件范围(切片, 12, &mut 表[..表长]) != 表长 {
            continue;
        }
        for bi in 0..包内 {
            if 已取 >= 4 {
                break;
            }
            let b = bi * 8;
            let 偏 = u32::from_le_bytes([表[b], 表[b + 1], 表[b + 2], 表[b + 3]]);
            let 长 = u32::from_le_bytes([表[b + 4], 表[b + 5], 表[b + 6], 表[b + 7]]);
            if 长 < 33 || 长 > 8 * 1024 * 1024 {
                continue;
            }
            unsafe {
                壁纸项来源[已取] = 路;
                壁纸项路径长[已取] = n;
                壁纸项偏移[已取] = 偏;
                壁纸项大小[已取] = 长;
                壁纸项可解[已取] = true;
            }
            已取 += 1;
        }
    }
}

/// 每帧最多解一张缺失的内置壁纸预览（避免一次点击卡住界面）。
fn 推进壁纸预览() {
    for i in 0..4usize {
        unsafe {
            if !壁纸项可解[i] || 壁纸缩略有[i] {
                continue;
            }
            let 路 = &*core::ptr::addr_of!(壁纸项来源[i]);
            let n = *core::ptr::addr_of!(壁纸项路径长[i]);
            let 偏 = *core::ptr::addr_of!(壁纸项偏移[i]);
            let 长 = *core::ptr::addr_of!(壁纸项大小[i]) as usize;
            if let Some((像素, w, h)) = 运行时::解码PNG范围(&路[..=n], 偏, 长) {
                let sw = w as usize;
                let sh = h as usize;
                if sw > 0 && sh > 0 {
                    let 图 = &mut *core::ptr::addr_of_mut!(壁纸缩略图[i]);
                    for y in 0..缩略高 as usize {
                        let sy = y * sh / 缩略高 as usize;
                        for x in 0..缩略宽 as usize {
                            let sx = x * sw / 缩略宽 as usize;
                            图[y * 缩略宽 as usize + x] = 像素[sy * sw + sx];
                        }
                    }
                }
                运行时::媒体内存重置();
            }
            壁纸缩略有[i] = true;
            break;
        }
    }
}

struct 壁纸框 {
    开: bool,
    值: [文本<壁纸项容量>; 壁纸项最多],
    标签: [文本<壁纸项容量>; 壁纸项最多],
    数: usize,
    悬停: Option<usize>,
    宽: u32,
    高: u32,
}

impl 壁纸框 {
    fn 新建() -> Self {
        Self {
            开: false,
            值: [文本::空(); 壁纸项最多],
            标签: [文本::空(); 壁纸项最多],
            数: 0,
            悬停: None,
            宽: 1024,
            高: 768,
        }
    }

    fn 调整(&mut self, 宽: u32, 高: u32) {
        self.宽 = 宽;
        self.高 = 高;
    }

    fn 加(&mut self, 值: &str, 标签: &str) {
        if self.数 >= 壁纸项最多 {
            return;
        }
        self.值[self.数].设(值);
        self.标签[self.数].设(标签);
        self.数 += 1;
    }

    /// 4 张内置壁纸 + 家目录 `壁纸/` 下的 `.bgra` 文件（用户自己导入的素材）。
    fn 打开(&mut self) {
        self.数 = 0;
        self.悬停 = None;
        for i in 0..4u32 {
            let mut 值: 文本<壁纸项容量> = 文本::空();
            值.追加_str("builtin:");
            值.追加((b'0' + i as u8) as char);
            let mut 标: 文本<壁纸项容量> = 文本::空();
            标.追加_str("内置壁纸 ");
            标.追加((b'1' + i as u8) as char);
            self.加(值.取(), 标.取());
        }

        let 目录 = unsafe {
            let b = &mut *core::ptr::addr_of_mut!(壁纸目录缓冲);
            let p = 家路径(b, "/壁纸\0".as_bytes());
            // 导入目录不存在就建一个，用户把 .bgra 放进去即可出现在列表里。
            运行时::建目录(p);
            p
        };
        let mut 前缀: 文本<128> = 文本::空();
        if let Ok(s) = core::str::from_utf8(&目录[..目录.len().saturating_sub(1)]) {
            前缀.设(s);
        }
        let 前 = 前缀;
        let 值表 = &mut self.值;
        let 标签表 = &mut self.标签;
        let 数 = &mut self.数;
        运行时::列目录(目录, &mut |名, 是目录| {
            if 是目录 || *数 >= 壁纸项最多 || !名.ends_with(".bgra") {
                return;
            }
            let mut 路: 文本<壁纸项容量> = 文本::空();
            路.追加_str(前.取());
            路.追加('/');
            路.追加_str(名);
            let mut 标: 文本<壁纸项容量> = 文本::空();
            标.追加_str("导入: ");
            标.追加_str(名);
            值表[*数].设(路.取());
            标签表[*数].设(标.取());
            *数 += 1;
        });
        扫描壁纸包();
        self.开 = true;
    }

    fn 盒(&self) -> 矩形 {
        let 高 = 92 + self.数 as i32 * 44;
        let 宽 = 480i32;
        矩形::新(
            ((self.宽 as i32 - 宽) / 2).max(0),
            ((self.高 as i32 - 高) / 2).max(0),
            宽 as u32,
            高 as u32,
        )
    }

    fn 项盒(&self, 盒: 矩形, 序: usize) -> 矩形 {
        矩形::新(盒.x + 10, 盒.y + 48 + 序 as i32 * 44, 盒.宽 - 20, 40)
    }

    /// 返回 `true` = 对话框已消费该输入。
    fn 处理(&mut self, 输入: &事件) -> bool {
        if !self.开 {
            return false;
        }
        let 盒 = self.盒();
        match *输入 {
            事件::移动(p) => {
                let mut 悬 = None;
                for i in 0..self.数 {
                    if self.项盒(盒, i).包含(p) {
                        悬 = Some(i);
                        break;
                    }
                }
                self.悬停 = 悬;
                盒.包含(p)
            }
            事件::按下 { 位置, 键, .. } => {
                if 键 == 按键::左 {
                    for i in 0..self.数 {
                        if self.项盒(盒, i).包含(位置) {
                            self.应用(i);
                            return true;
                        }
                    }
                }
                if !盒.包含(位置) {
                    self.开 = false;
                    return false;
                }
                true
            }
            事件::键盘 { 码: 27, 按下: true, .. } => {
                self.开 = false;
                true
            }
            _ => true,
        }
    }

    /// 写 `<家目录>/wallpaper.cfg` 并通知桌面重新载入背景。
    fn 应用(&mut self, 序: usize) {
        let 值 = self.值[序];
        let 路径 = unsafe {
            let b = &mut *core::ptr::addr_of_mut!(壁纸配置缓冲);
            家路径(b, b"/wallpaper.cfg\0")
        };
        运行时::写文件(路径, 值.取().as_bytes());
        运行时::壁纸已变更();
        self.开 = false;
    }

    fn 绘制(&self, 画布: &mut dyn 画布) {
        if !self.开 {
            return;
        }
        let 盒 = self.盒();
        let 白 = 颜色::从ARGB(0xFFFFFFFF);
        let 灰 = 颜色::从ARGB(0xFFA8B0BC);
        画布.填矩形(盒, 颜色::从ARGB(0xFF4CC2FF));
        画布.填矩形(
            矩形::新(盒.x + 1, 盒.y + 1, 盒.宽 - 2, 盒.高 - 2),
            颜色::从ARGB(0xFF22262E),
        );
        画布.文本(点::新(盒.x + 14, 盒.y + 14), "选择壁纸 / 导入 .bgra", 白, 15);
        for i in 0..self.数 {
            let 项 = self.项盒(盒, i);
            let 底 = if self.悬停 == Some(i) {
                颜色::从ARGB(0xFF3D6EA8)
            } else {
                颜色::从ARGB(0xFF303742)
            };
            画布.填矩形(项, 底);
            if i < 4 {
                let 缩略盒 = 矩形::新(项.x + 6, 项.y + 2, 缩略宽, 缩略高);
                let 有 = unsafe { *core::ptr::addr_of!(壁纸缩略有[i]) };
                if 有 {
                    let 图 = unsafe { &*core::ptr::addr_of!(壁纸缩略图[i]) };
                    画布.拷贝(缩略盒, 图, 缩略宽);
                } else {
                    画布.填矩形(缩略盒, 颜色::从ARGB(0xFF1A1E24));
                }
                画布.文本(点::新(项.x + 80, 项.y + 12), self.标签[i].取(), 白, 13);
            } else {
                画布.文本(点::新(项.x + 10, 项.y + 12), self.标签[i].取(), 白, 13);
            }
        }
        画布.文本(
            点::新(盒.x + 14, 盒.y + 盒.高 as i32 - 26),
            "点击即生效 · Esc 关闭 · 导入请放 .bgra 到 家目录/壁纸/",
            灰,
            12,
        );
    }
}

struct 设置宿主;

impl 宿主 for 设置宿主 {
    fn 显示页(&self) -> aura_settings_2::显示::显示页 {
        let (模式, 缩放) = 运行时::读显示配置();
        let (宽, 高) = 模式.unwrap_or_else(运行时::当前物理尺寸);
        aura_settings_2::显示::显示页::新建(
            (宽, 高, 运行时::合适缩放(宽, 高, 缩放)),
            (0..运行时::分辨率档数()).filter_map(运行时::分辨率档),
            (0..运行时::缩放档数()).filter_map(运行时::缩放档),
        )
    }

    fn 保存显示(&mut self, 宽: u32, 高: u32, 缩放: u32) -> bool {
        运行时::写显示配置(宽, 高, 缩放)
    }

    fn 读配置(&mut self) -> 文本<配置容量> {
        let mut 出: 文本<配置容量> = 文本::空();
        unsafe {
            let 缓冲 = &mut *core::ptr::addr_of_mut!(配置缓冲);
            let 读 = 运行时::读文件(配置路径(), 缓冲);
            if 读 > 0 {
                let 长 = 读.min(缓冲.len());
                if let Ok(内容) = core::str::from_utf8(&缓冲[..长]) {
                    出.设(内容);
                }
            }
        }
        出
    }

    fn 写配置(&mut self, 内容: &str) -> bool {
        运行时::写文件(配置路径(), 内容.as_bytes())
    }

    fn 应用主题(&mut self, 主题号: u8) {
        // 桌面 2.0 的主题通道与旧 dt 桌面共用 `desktop_set_theme`。
        unsafe { desktop_set_theme(if 主题号 == 0 { 0 } else { 1 }) };
    }

    fn 系统信息(&self) -> 系统信息 {
        let mut 信 = 系统信息::空();
        信.版本.设("AuraOS 2.0");
        信.处理器.设("x86-64");
        信.厂商.设("HunDun");
        unsafe {
            信.核心数 = sched_cpu_count();
            信.内存mb = (mem_get_total_bytes() / (1024 * 1024)) as u32;
            信.可用mb = (mem_get_free_bytes() / (1024 * 1024)) as u32;
            信.运行秒 = kapi_gettime_ms() / 1000;
        }
        let mut 分辨率: 文本<20> = 文本::空();
        写数(&mut 分辨率, 运行时::屏宽());
        分辨率.追加('×');
        写数(&mut 分辨率, 运行时::屏高());
        信.分辨率 = 分辨率;
        信
    }

    fn 关机(&mut self) {
        运行时::关机();
    }

    fn 重启(&mut self) {
        运行时::重启();
    }
}

// ============================================================================
// 应用壳
// ============================================================================

struct 壳 {
    应: 设置,
    宿: 设置宿主,
    上次秒: u64,
    上次快照: 设置快照,
    壁纸框: 壁纸框,
}

impl 应用接口 for 壳 {
    fn 调整(&mut self, 宽: u32, 高: u32) {
        self.应.调整(宽, 高);
        self.壁纸框.调整(宽, 高);
    }

    fn 事件(&mut self, 输入: &事件) {
        // 壁纸选择框打开时优先吃掉输入（Esc 是关对话框，不是退出应用）。
        if self.壁纸框.处理(输入) {
            return;
        }
        if let 事件::键盘 { 码: 27, 按下: true, .. } = *输入 {
            运行时::退出(0);
        }
        let 动 = self.应.事件(&mut self.宿, 输入);
        match 动 {
            动作::无 => {}
            动作::主题(号) => {
                self.宿.应用主题(号);
                // 2.0 桌面不读旧 dt 主题通道，必须同时写内核全局设置。
                运行时::设键(运行时::键主题, 号 as u32);
            }
            动作::选择壁纸 => self.壁纸框.打开(),
            动作::关机 => 运行时::关机(),
            动作::重启 => 运行时::重启(),
        }
    }

    fn 更新(&mut self) {
        // 壁纸选择框打开时按帧生成缺失预览（直接调用共享服务库的图像解码器）。
        if self.壁纸框.开 {
            推进壁纸预览();
        }
        // 系统信息一秒刷一次；每帧刷会把界面一直标脏，光标就没法走增量路径。
        let 秒 = unsafe { kapi_gettime_ms() / 1000 };
        if 秒 != self.上次秒 {
            self.上次秒 = 秒;
            self.应.刷新系统信息(&self.宿);
        }
        // 设置项真实下发：值变了才写内核全局区，桌面每帧读取并生效。
        let 快 = self.应.快照();
        if 快 != self.上次快照 {
            self.上次快照 = 快;
            运行时::设键(运行时::键音量, 快.音量);
            运行时::设键(运行时::键静音, 快.静音);
            运行时::设键(运行时::键亮度, 快.亮度);
            运行时::设键(运行时::键鼠标速度, 快.鼠标速度);
            运行时::设键(运行时::键键盘速度, 快.键盘速度);
            运行时::设键(运行时::键触控板, 快.触控板);
            运行时::设键(运行时::键强调色, 快.强调色);
        }
    }

    fn 需要重绘(&self) -> bool {
        self.应.需要重绘() || self.壁纸框.开
    }

    fn 绘制(&mut self, 画布: &mut dyn 画布) {
        self.应.绘制(画布);
        self.壁纸框.绘制(画布);
    }

    fn 光标增量(&mut self, 画布: &mut dyn 画布) -> bool {
        self.应.光标增量(画布)
    }
}

#[no_mangle]
pub extern "C" fn main(_argc: i32, _argv: *const *const u8) -> i32 {
    let mut 宿 = 设置宿主;
    let 应 = 设置::新建(&mut 宿);
    let mut 应用 = 壳 {
        应,
        宿,
        上次秒: 0,
        上次快照: 设置快照::空(),
        壁纸框: 壁纸框::新建(),
    };
    // 只认领宿主分配的窗口槽，无槽时由运行时重试并退出，不能抢占桌面帧缓冲。
    运行时::跑应用(&mut 应用)
}
