//! 简约概念光标皮肤数据 —— 由 `鼠标指针/工具/转换光标.py` 生成，勿手改。
//! 源素材：`鼠标指针/简约概念光标/{dark,light}/*.cur|*.ani`（32×32 RGBA）。

use aura_graphics_engine_2::图形管理::鼠标::{位图动画, 位图帧, 位图皮肤};

static 像_暗色_arrow: &[u8] = include_bytes!("光标皮肤/暗色/arrow.bin");
static 像_暗色_link: &[u8] = include_bytes!("光标皮肤/暗色/link.bin");
static 像_暗色_beam: &[u8] = include_bytes!("光标皮肤/暗色/beam.bin");
static 像_暗色_move: &[u8] = include_bytes!("光标皮肤/暗色/move.bin");
static 像_暗色_horz: &[u8] = include_bytes!("光标皮肤/暗色/horz.bin");
static 像_暗色_vert: &[u8] = include_bytes!("光标皮肤/暗色/vert.bin");
static 像_暗色_dgnl: &[u8] = include_bytes!("光标皮肤/暗色/dgnl.bin");
static 像_暗色_dgnr: &[u8] = include_bytes!("光标皮肤/暗色/dgnr.bin");
static 像_暗色_precision: &[u8] = include_bytes!("光标皮肤/暗色/precision.bin");
static 像_暗色_unavailable: &[u8] = include_bytes!("光标皮肤/暗色/unavailable.bin");
static 像_暗色_help: &[u8] = include_bytes!("光标皮肤/暗色/help.bin");
static 像_暗色_pen: &[u8] = include_bytes!("光标皮肤/暗色/pen.bin");
static 像_暗色_person: &[u8] = include_bytes!("光标皮肤/暗色/person.bin");
static 像_暗色_pin: &[u8] = include_bytes!("光标皮肤/暗色/pin.bin");
static 像_暗色_up: &[u8] = include_bytes!("光标皮肤/暗色/up.bin");
static 像_暗色_wait: &[u8] = include_bytes!("光标皮肤/暗色/wait.bin");
static 像_暗色_working: &[u8] = include_bytes!("光标皮肤/暗色/working.bin");

static 像_亮色_arrow: &[u8] = include_bytes!("光标皮肤/亮色/arrow.bin");
static 像_亮色_link: &[u8] = include_bytes!("光标皮肤/亮色/link.bin");
static 像_亮色_beam: &[u8] = include_bytes!("光标皮肤/亮色/beam.bin");
static 像_亮色_move: &[u8] = include_bytes!("光标皮肤/亮色/move.bin");
static 像_亮色_horz: &[u8] = include_bytes!("光标皮肤/亮色/horz.bin");
static 像_亮色_vert: &[u8] = include_bytes!("光标皮肤/亮色/vert.bin");
static 像_亮色_dgnl: &[u8] = include_bytes!("光标皮肤/亮色/dgnl.bin");
static 像_亮色_dgnr: &[u8] = include_bytes!("光标皮肤/亮色/dgnr.bin");
static 像_亮色_precision: &[u8] = include_bytes!("光标皮肤/亮色/precision.bin");
static 像_亮色_unavailable: &[u8] = include_bytes!("光标皮肤/亮色/unavailable.bin");
static 像_亮色_help: &[u8] = include_bytes!("光标皮肤/亮色/help.bin");
static 像_亮色_pen: &[u8] = include_bytes!("光标皮肤/亮色/pen.bin");
static 像_亮色_person: &[u8] = include_bytes!("光标皮肤/亮色/person.bin");
static 像_亮色_pin: &[u8] = include_bytes!("光标皮肤/亮色/pin.bin");
static 像_亮色_up: &[u8] = include_bytes!("光标皮肤/亮色/up.bin");
static 像_亮色_wait: &[u8] = include_bytes!("光标皮肤/亮色/wait.bin");
static 像_亮色_working: &[u8] = include_bytes!("光标皮肤/亮色/working.bin");

/// 浅色主题使用（黑色填充）。
pub static 暗色: 位图皮肤 = 位图皮肤 {
    静态: [
        位图帧 { 宽: 32, 高: 32, 热点x: 1, 热点y: 1, 像素: 像_暗色_arrow },
        位图帧 { 宽: 32, 高: 32, 热点x: 7, 热点y: 2, 像素: 像_暗色_link },
        位图帧 { 宽: 32, 高: 32, 热点x: 15, 热点y: 15, 像素: 像_暗色_beam },
        位图帧 { 宽: 32, 高: 32, 热点x: 15, 热点y: 15, 像素: 像_暗色_move },
        位图帧 { 宽: 32, 高: 32, 热点x: 15, 热点y: 15, 像素: 像_暗色_horz },
        位图帧 { 宽: 32, 高: 32, 热点x: 15, 热点y: 15, 像素: 像_暗色_vert },
        位图帧 { 宽: 32, 高: 32, 热点x: 15, 热点y: 15, 像素: 像_暗色_dgnl },
        位图帧 { 宽: 32, 高: 32, 热点x: 15, 热点y: 15, 像素: 像_暗色_dgnr },
        位图帧 { 宽: 32, 高: 32, 热点x: 16, 热点y: 15, 像素: 像_暗色_precision },
        位图帧 { 宽: 32, 高: 32, 热点x: 1, 热点y: 1, 像素: 像_暗色_unavailable },
        位图帧 { 宽: 32, 高: 32, 热点x: 1, 热点y: 1, 像素: 像_暗色_help },
        位图帧 { 宽: 32, 高: 32, 热点x: 1, 热点y: 1, 像素: 像_暗色_pen },
        位图帧 { 宽: 32, 高: 32, 热点x: 7, 热点y: 2, 像素: 像_暗色_person },
        位图帧 { 宽: 32, 高: 32, 热点x: 7, 热点y: 2, 像素: 像_暗色_pin },
        位图帧 { 宽: 32, 高: 32, 热点x: 15, 热点y: 4, 像素: 像_暗色_up },
    ],
    等待: 位图动画 { 宽: 32, 高: 32, 热点x: 1, 热点y: 1, 帧数: 12, 步进毫秒: 67, 步序: &[0, 1, 2, 3, 4, 5, 6, 7, 6, 8, 3, 9, 10, 0, 11], 像素: 像_暗色_wait },
    工作中: 位图动画 { 宽: 32, 高: 32, 热点x: 1, 热点y: 1, 帧数: 12, 步进毫秒: 67, 步序: &[0, 1, 2, 3, 4, 5, 6, 7, 6, 8, 3, 9, 10, 0, 11], 像素: 像_暗色_working },
};

/// 深色主题使用（白色填充）。
pub static 亮色: 位图皮肤 = 位图皮肤 {
    静态: [
        位图帧 { 宽: 32, 高: 32, 热点x: 1, 热点y: 1, 像素: 像_亮色_arrow },
        位图帧 { 宽: 32, 高: 32, 热点x: 7, 热点y: 2, 像素: 像_亮色_link },
        位图帧 { 宽: 32, 高: 32, 热点x: 15, 热点y: 15, 像素: 像_亮色_beam },
        位图帧 { 宽: 32, 高: 32, 热点x: 15, 热点y: 15, 像素: 像_亮色_move },
        位图帧 { 宽: 32, 高: 32, 热点x: 15, 热点y: 15, 像素: 像_亮色_horz },
        位图帧 { 宽: 32, 高: 32, 热点x: 15, 热点y: 15, 像素: 像_亮色_vert },
        位图帧 { 宽: 32, 高: 32, 热点x: 15, 热点y: 15, 像素: 像_亮色_dgnl },
        位图帧 { 宽: 32, 高: 32, 热点x: 15, 热点y: 15, 像素: 像_亮色_dgnr },
        位图帧 { 宽: 32, 高: 32, 热点x: 16, 热点y: 15, 像素: 像_亮色_precision },
        位图帧 { 宽: 32, 高: 32, 热点x: 1, 热点y: 1, 像素: 像_亮色_unavailable },
        位图帧 { 宽: 32, 高: 32, 热点x: 1, 热点y: 1, 像素: 像_亮色_help },
        位图帧 { 宽: 32, 高: 32, 热点x: 2, 热点y: 2, 像素: 像_亮色_pen },
        位图帧 { 宽: 32, 高: 32, 热点x: 7, 热点y: 2, 像素: 像_亮色_person },
        位图帧 { 宽: 32, 高: 32, 热点x: 7, 热点y: 2, 像素: 像_亮色_pin },
        位图帧 { 宽: 32, 高: 32, 热点x: 15, 热点y: 4, 像素: 像_亮色_up },
    ],
    等待: 位图动画 { 宽: 32, 高: 32, 热点x: 1, 热点y: 1, 帧数: 12, 步进毫秒: 67, 步序: &[0, 1, 2, 3, 4, 5, 6, 7, 6, 8, 3, 9, 10, 0, 11], 像素: 像_亮色_wait },
    工作中: 位图动画 { 宽: 32, 高: 32, 热点x: 1, 热点y: 1, 帧数: 12, 步进毫秒: 67, 步序: &[0, 1, 2, 3, 4, 5, 6, 7, 6, 8, 3, 9, 10, 0, 11], 像素: 像_亮色_working },
};
