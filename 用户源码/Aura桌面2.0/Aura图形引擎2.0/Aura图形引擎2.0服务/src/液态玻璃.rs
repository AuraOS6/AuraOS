//! 液态玻璃材质 —— Dock、开始菜单、控制中心、日历与搜索面板共用的渲染器。
//!
//! 同一套参数完成：壁纸柔焦透射 + 自适应染色、边缘折射位移、锐利顶缘反光、
//! 内侧焦散亮带/暗缝，以及圆角外的柔和投影。调用方只需给出面板矩形、圆角
//! 半径和深浅主题；弧线边界由本模块统一做 8×8 颜色超采样抗锯齿。

use aura_graphics_engine_2::图形结构::矩形;
use aura_graphics_engine_2::图形渲染::画布;
use aura_graphics_engine_2::图形样式::颜色;

/// 玻璃外侧投影/辉光的外扩范围（像素）。局部分损需按它把整块面板纳入重绘。
pub const 液态玻璃外扩: i32 = 16;

/// 柔焦半径（当前 2~3px 清澈透射）与滑动窗口采样数。
const 模糊半径: i32 = 3;
const 采样数: i32 = 模糊半径 * 2 + 1;
/// 流式模糊的行环大小：输出第 y 行时需保留模糊行 y-7..y+7 共 15 行，
/// 再给横向模糊预取留出余量，16 行环足够且不会覆盖仍在使用的行。
const 行环: usize = 16;
/// 单行最大宽度：覆盖当前最高分辨率 2560 并留足余量。
const 单行上限: usize = 4096;
#[allow(unsafe_code)]
static mut 横环: [u32; 单行上限 * 行环] = [0; 单行上限 * 行环];
#[allow(unsafe_code)]
static mut 糊环: [u32; 单行上限 * 行环] = [0; 单行上限 * 行环];
#[allow(unsafe_code)]
static mut 横标: [i32; 行环] = [-1; 行环];
#[allow(unsafe_code)]
static mut 糊标: [i32; 行环] = [-1; 行环];
#[allow(unsafe_code)]
static mut 列和: [[i32; 单行上限]; 3] = [[0; 单行上限]; 3];
#[allow(unsafe_code)]
static mut 下一糊行: usize = 0;

#[allow(unsafe_code)]
fn 液态整数根(v: u64) -> i64 {
    let mut lo = 0i64;
    let mut hi = 8192i64;
    while lo + 1 < hi {
        let mid = (lo + hi) / 2;
        if (mid as u64) * (mid as u64) <= v {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    lo
}

#[inline]
fn 液态限色(v: i32) -> i32 {
    v.clamp(0, 255)
}

/// a 向 b 做 source-over 混合，权重 0..255。
#[inline]
fn 液态混通道(a: i32, b: i32, alpha: i32) -> i32 {
    (a * (255 - alpha) + b * alpha + 127) / 255
}

fn 液态超采样像素<C: 画布 + ?Sized>(目标: &mut C, x: i32, y: i32, 色: 颜色) {
    if let Some(底) = 目标.读像素(x, y) {
        let 混 = 色.混合(底);
        目标.填像素(x, y, 颜色::rgba(混.r, 混.g, 混.b, 255));
    }
}

/// 单个玻璃像素的着色：自适应染色 → 顶部柔光 → 窄镜面高光 → 亮边/焦散带/内暗缝。
/// `深度16` 是到圆角轮廓内部距离的 16 倍（1/16 像素单位）。
fn 液态调色(
    br: i32,
    bg: i32,
    bb: i32,
    lx: i32,
    ly: i32,
    w: i32,
    h: i32,
    深度16: i64,
    深色: bool,
) -> (i32, i32, i32) {
    let lum = (br * 77 + bg * 150 + bb * 29) >> 8;
    let (tr, tg, tb, ta, lift, sat) = if 深色 {
        // 暗背景轻染（约 16%），亮背景自适应加到最多约 51%，保证白字可读。
        let a = 40 + (lum - 45).clamp(0, 160) * 90 / 160;
        (10, 18, 32, a, 0, 135)
    } else {
        // 浅色主题：亮壁纸上薄白玻璃，暗壁纸上适当提高白色浓度保住深色文字。
        let a = 120 + (120 - lum.min(120)) * 90 / 120;
        (240, 246, 255, a, 10, 125)
    };
    let mut r = 液态限色(lum + (br - lum) * sat / 100 + lift);
    let mut g = 液态限色(lum + (bg - lum) * sat / 100 + lift);
    let mut b = 液态限色(lum + (bb - lum) * sat / 100 + lift);
    r = (r * (255 - ta) + tr * ta + 127) / 255;
    g = (g * (255 - ta) + tg * ta + 127) / 255;
    b = (b * (255 - ta) + tb * ta + 127) / 255;

    let fy2 = ly * 2 + 1;
    // 顶部极淡的柔光（上缘约三分之一高度，最多 14/255），避免整块发灰。
    let th2 = h * 110 / 100;
    let sh = (th2 - fy2).max(0);
    let a_sheen = if sh > 0 {
        let 分子 = 14i64 * sh as i64 * sh as i64 * sh as i64;
        let 分母 = th2 as i64 * th2 as i64 * th2 as i64;
        (分子 / 分母) as i32
    } else { 0 };
    r = 液态混通道(r, 170, a_sheen);
    g = 液态混通道(g, 205, a_sheen);
    b = 液态混通道(b, 255, a_sheen);
    // 底部略收暗，给通透的玻璃一点落座感。
    let a_bot = ((fy2 - 2 * (h - 26)).clamp(0, 44) * 20) / 44;
    r = r * (255 - a_bot) / 255;
    g = g * (255 - a_bot) / 255;
    b = b * (255 - a_bot) / 255;
    // 顶缘两处窄镜面高光：左偏中较宽、右侧较窄。
    let c1 = w * 24 / 100;
    let hw1 = (w * 17 / 100).max(1);
    let d1 = ((lx - c1).abs() * 100) / hw1;
    let b1 = if d1 >= 100 { 0 } else { let n = 100 - d1; n * n * 255 / 10000 };
    let c2 = w * 73 / 100;
    let hw2 = (w * 13 / 100).max(1);
    let d2 = ((lx - c2).abs() * 100) / hw2;
    let b2 = if d2 >= 100 { 0 } else { let n = 100 - d2; n * n * 255 / 10000 };
    let hot = (b1 + b2 * 45 / 100).min(255);
    let vd = (fy2 - 4).abs();
    let topv = if vd >= 8 { 0 } else { let n = 8 - vd; n * n * 255 / 64 };
    let a_top = hot * topv * 41 / (255 * 255);
    r = 液态混通道(r, 238, a_top);
    g = 液态混通道(g, 247, a_top);
    b = 液态混通道(b, 255, a_top);
    // 窄而锐的镜面边：约 1.2px 亮线贴着轮廓，顶部最亮，底部仍有细反光。
    let vert_q = (((h * 112 - fy2 * 41) * 255) / (h * 100)).clamp(77, 255);
    let dep = 深度16 as i32;
    let rd = (dep - 8).abs();
    let rim = if rd >= 24 { 0 } else { let n = 24 - rd; n * n * 255 / 576 };
    let a_rim = rim * vert_q / 255 * 148 / 255;
    r = 液态混通道(r, 250, a_rim);
    g = 液态混通道(g, 253, a_rim);
    b = 液态混通道(b, 255, a_rim);
    // 内侧很淡的冷色焦散带与一条窄暗缝，叠出“有厚度”的玻璃边。
    let bd = (dep - 40).abs();
    let band = if bd >= 40 { 0 } else { let n = 40 - bd; n * n * 255 / 1600 };
    let a_band = band * vert_q / 255 * 14 / 255;
    r = 液态混通道(r, 200, a_band);
    g = 液态混通道(g, 225, a_band);
    b = 液态混通道(b, 255, a_band);
    let sd = (dep - 32).abs();
    let seam = if sd >= 16 { 0 } else { let n = 16 - sd; n * n * 255 / 256 };
    let a_seam = seam * 25 / 255;
    r = r * (255 - a_seam) / 255;
    g = g * (255 - a_seam) / 255;
    b = b * (255 - a_seam) / 255;
    (液态限色(r), 液态限色(g), 液态限色(b))
}

fn 液态回退<C: 画布 + ?Sized>(目标: &mut C, 盒: 矩形, 圆角: u32, 深色: bool) {
    let 色调 = if 深色 {
        颜色::rgba(10, 18, 32, 118)
    } else {
        颜色::rgba(240, 246, 255, 176)
    };
    目标.毛玻璃(盒, 圆角.min(u16::MAX as u32) as u16, 20, 色调);
}

/// 读取盒内第 `r` 行原始像素并做横向 7 点盒式模糊，写入横环缓存。
/// 流式顺序保证：只在原始行尚未被本帧玻璃覆盖时读取它。
#[allow(unsafe_code)]
unsafe fn 取横糊行<C: 画布 + ?Sized>(
    目标: &C,
    盒x: i32,
    盒y: i32,
    w: usize,
    r: usize,
) -> Option<usize> {
    let 槽 = r % 行环;
    let 标 = core::ptr::addr_of_mut!(横标) as *mut i32;
    if *标.add(槽) == r as i32 {
        return Some(槽);
    }
    let 基 = 槽 * 单行上限;
    let 环 = core::ptr::addr_of_mut!(横环) as *mut u32;
    let wm = w as i32 - 1;
    let 读 = |x: usize| -> Option<u32> {
        目标
            .读像素(盒x + x as i32, 盒y + r as i32)
            .map(|c| c.到ARGB() & 0x00FF_FFFF)
    };
    let mut sr = 0i32;
    let mut sg = 0i32;
    let mut sb = 0i32;
    let mut k = -模糊半径;
    while k <= 模糊半径 {
        let sx = k.clamp(0, wm) as usize;
        let v = 读(sx)?;
        sr += ((v >> 16) & 0xFF) as i32;
        sg += ((v >> 8) & 0xFF) as i32;
        sb += (v & 0xFF) as i32;
        k += 1;
    }
    let mut x = 0usize;
    while x < w {
        if x > 0 {
            let 出 = (x as i32 - 1 - 模糊半径).clamp(0, wm) as usize;
            let 入 = (x as i32 + 模糊半径).clamp(0, wm) as usize;
            let vo = 读(出)?;
            let vi = 读(入)?;
            sr += ((vi >> 16) & 0xFF) as i32 - ((vo >> 16) & 0xFF) as i32;
            sg += ((vi >> 8) & 0xFF) as i32 - ((vo >> 8) & 0xFF) as i32;
            sb += (vi & 0xFF) as i32 - (vo & 0xFF) as i32;
        }
        *环.add(基 + x) = 0xFF00_0000
            | (((sr / 采样数) as u32) << 16)
            | (((sg / 采样数) as u32) << 8)
            | ((sb / 采样数) as u32);
        x += 1;
    }
    *标.add(槽) = r as i32;
    Some(槽)
}

/// 顺序生成盒内 0..=目标行 的纵向模糊结果行，写入糊环缓存。
/// 使用按列维护的滑动和，整盒 O(w*h)，内存只占固定行环（与窗口面积无关）。
#[allow(unsafe_code)]
unsafe fn 确保糊到<C: 画布 + ?Sized>(
    目标: &C,
    盒x: i32,
    盒y: i32,
    w: usize,
    h: usize,
    目标行: usize,
) -> Option<()> {
    let hm = h as i32 - 1;
    let 横基 = core::ptr::addr_of_mut!(横环) as *const u32;
    let 糊基 = core::ptr::addr_of_mut!(糊环) as *mut u32;
    let 糊标基 = core::ptr::addr_of_mut!(糊标) as *mut i32;
    let 列和基 = core::ptr::addr_of_mut!(列和) as *mut i32;
    let 下一 = core::ptr::addr_of_mut!(下一糊行);
    while *下一 <= 目标行 && *下一 < h {
        let r = *下一;
        if r == 0 {
            let mut k = -模糊半径;
            while k <= 模糊半径 {
                let sy = k.clamp(0, hm) as usize;
                let 横槽 = 取横糊行(目标, 盒x, 盒y, w, sy)?;
                let 源 = 横基.add(横槽 * 单行上限);
                let mut x = 0usize;
                while x < w {
                    let v = *源.add(x);
                    *列和基.add(x) += ((v >> 16) & 0xFF) as i32;
                    *列和基.add(单行上限 + x) += ((v >> 8) & 0xFF) as i32;
                    *列和基.add(单行上限 * 2 + x) += (v & 0xFF) as i32;
                    x += 1;
                }
                k += 1;
            }
        } else {
            let 出行 = (r as i32 - 4).clamp(0, hm) as usize;
            let 入行 = (r as i32 + 3).clamp(0, hm) as usize;
            let 出槽 = 取横糊行(目标, 盒x, 盒y, w, 出行)?;
            let 入槽 = 取横糊行(目标, 盒x, 盒y, w, 入行)?;
            let 出源 = 横基.add(出槽 * 单行上限);
            let 入源 = 横基.add(入槽 * 单行上限);
            let mut x = 0usize;
            while x < w {
                let vo = *出源.add(x);
                let vi = *入源.add(x);
                *列和基.add(x) += ((vi >> 16) & 0xFF) as i32 - ((vo >> 16) & 0xFF) as i32;
                *列和基.add(单行上限 + x) +=
                    ((vi >> 8) & 0xFF) as i32 - ((vo >> 8) & 0xFF) as i32;
                *列和基.add(单行上限 * 2 + x) += (vi & 0xFF) as i32 - (vo & 0xFF) as i32;
                x += 1;
            }
        }
        let 槽 = r % 行环;
        let 目标行基 = 糊基.add(槽 * 单行上限);
        let mut x = 0usize;
        while x < w {
            let rr = (*列和基.add(x) / 采样数) as u32;
            let gg = (*列和基.add(单行上限 + x) / 采样数) as u32;
            let bb = (*列和基.add(单行上限 * 2 + x) / 采样数) as u32;
            *目标行基.add(x) = 0xFF00_0000 | (rr << 16) | (gg << 8) | bb;
            x += 1;
        }
        *糊标基.add(槽) = r as i32;
        *下一 = r + 1;
    }
    Some(())
}

/// 在 `盒` 内绘制一块公共参数的液态玻璃面板。`圆角` 为像素半径，`深色`
/// 为当前主题。调用方负责保证 `盒` 与 `盒` 外扩 [`液态玻璃外扩`] 像素的
/// 底图是本帧重新铺好的（没有上一帧玻璃残留）。
#[allow(unsafe_code)]
pub fn 画液态玻璃<C: 画布 + ?Sized>(目标: &mut C, 盒: 矩形, 圆角: u32, 深色: bool) {
    if 盒.空() {
        return;
    }
    let w = 盒.宽 as i32;
    let h = 盒.高 as i32;
    if w <= 0 || h <= 0 || w as usize > 单行上限 {
        液态回退(目标, 盒, 圆角, 深色);
        return;
    }
    let r = (圆角 as i32).min(w / 2).min(h / 2);
    let ww = w as usize;
    let hh = h as usize;
    let 玻璃外 = 矩形::新(
        盒.x - 液态玻璃外扩,
        盒.y - 液态玻璃外扩,
        盒.宽 + (液态玻璃外扩 as u32) * 2,
        盒.高 + (液态玻璃外扩 as u32) * 2,
    );
    let 屏幕 = 矩形::新(0, 0, 目标.宽(), 目标.高());
    let 范围 = match 玻璃外.相交(&屏幕) {
        Some(v) => v,
        None => return,
    };

    // 1. 流式可分离盒式模糊：按输出行顺序生成模糊行写入固定行环，
    //    不再按整块窗口面积分配静态缓冲；窗口最大化到任意分辨率都不再走回退。
    unsafe {
        let 横标基 = core::ptr::addr_of_mut!(横标) as *mut i32;
        let 糊标基 = core::ptr::addr_of_mut!(糊标) as *mut i32;
        let 列和基 = core::ptr::addr_of_mut!(列和) as *mut i32;
        let mut i = 0usize;
        while i < 行环 {
            *横标基.add(i) = -1;
            *糊标基.add(i) = -1;
            i += 1;
        }
        let mut j = 0usize;
        while j < 单行上限 * 3 {
            *列和基.add(j) = 0;
            j += 1;
        }
        *core::ptr::addr_of_mut!(下一糊行) = 0;
    }
    let 糊基 = core::ptr::addr_of_mut!(糊环) as *const u32;

    // 2. 逐像素合成。轮廓距离用 1/16 像素定点计算，弧线边界再做 8×8 颜色超采样。
    const 亚: i64 = 16;
    let 圆角定 = (r as i64) * 亚;
    let 宽定 = (w as i64) * 亚;
    let 高定 = (h as i64) * 亚;
    /* 小玻璃磁贴只留 4px 的紧致接触影，避免相邻图标卡的投影互相压暗。 */
    let 阴半径 = if w.min(h) <= 128 { 4 } else { 液态玻璃外扩 };
    let 影限 = (阴半径 as i64) * 亚;
    let 折射带 = 14 * 亚;
    let 折射位移 = 7 * 亚;
    let 外辉带 = 3 * 亚;
    let 影起 = 12 * 亚;
    let 影幅 = 16 * 亚;
    let mut y = 范围.y;
    while y < 范围.y + 范围.高 as i32 {
        let ly = y - 盒.y;
        let 需行 = (ly + 7).clamp(0, h - 1) as usize;
        if unsafe { 确保糊到(目标, 盒.x, 盒.y, ww, hh, 需行) }.is_none() {
            液态回退(目标, 盒, 圆角, 深色);
            return;
        }
        let y定 = ly as i64 * 亚 + 亚 / 2;
        let mut x = 范围.x;
        while x < 范围.x + 范围.宽 as i32 {
            let lx = x - 盒.x;
            let x定 = lx as i64 * 亚 + 亚 / 2;
            let cx = x定.clamp(圆角定, 宽定 - 圆角定);
            let cy = y定.clamp(圆角定, 高定 - 圆角定);
            let dx = x定 - cx;
            let dy = y定 - cy;
            let root = 液态整数根((dx * dx + dy * dy) as u64);
            let 外边 = root - 圆角定; // 正数在外，单位 1/16 像素
            let 边判 = 亚 * 3 / 4; // 中心点离轮廓≥0.75px 时整像素必定在同侧
            /* 直边与像素网格对齐：上下左右直边按中心内外直接判定，完全不需要超采样。
               只有四个圆角区域里的斜向轮廓才做 8×8 颜色超采样。 */
            let 在角区 = (lx < r || lx >= w - r) && (ly < r || ly >= h - r);
            let 类别: u8 = if !在角区 {
                if 外边 <= 0 { 0 } else { 1 }
            } else if 外边 < -边判 {
                0
            } else if 外边 > 边判 {
                1
            } else {
                2
            };
            if 类别 == 0 {
                // ---- 完全在玻璃内部 ----
                let ux = lx as usize;
                let 深 = -外边;
                let mut 采x = ux as i32;
                let mut 采y = ly;
                if root > 0 && 深 < 折射带 {
                    let 余 = 折射带 - 深;
                    let 偏 = 折射位移 * 余 * 余 / (折射带 * 折射带);
                    let spx = x定 + dx * 偏 / root;
                    let spy = y定 + dy * 偏 / root;
                    采x = (spx / 亚).clamp(0, (w - 1) as i64) as i32;
                    采y = (spy / 亚).clamp(0, (h - 1) as i64) as i32;
                }
                let v = unsafe {
                    *糊基.add((采y as usize % 行环) * 单行上限 + 采x as usize)
                };
                let c = 液态调色(
                    ((v >> 16) & 0xFF) as i32,
                    ((v >> 8) & 0xFF) as i32,
                    (v & 0xFF) as i32,
                    lx, ly, w, h, 深, 深色,
                );
                目标.填像素(x, y, 颜色::rgba(c.0 as u8, c.1 as u8, c.2 as u8, 255));
            } else if 类别 == 1 {
                // ---- 完全在外侧：柔影 + 贴边冷色外辉光 ----
                if 外边 <= 影限 {
                    let below = (y定 - (高定 - 影起)).clamp(0, 影幅) as i32;
                    let strength = 75 + below * 90 / 影幅 as i32;
                    let rem = 影限 - 外边;
                    let a = (strength as i64) * rem * rem * rem * rem
                        / (影限 * 影限 * 影限 * 影限);
                    let a = a.clamp(0, 215) as u8;
                    if a > 0 {
                        液态超采样像素(目标, x, y, 颜色::rgba(0, 0, 0, a));
                    }
                    if 外边 <= 外辉带 {
                        let n = 外辉带 - 外边;
                        let g = (n * n * 9 / (外辉带 * 外辉带)).min(9) as u8;
                        if g > 0 {
                            液态超采样像素(目标, x, y, 颜色::rgba(210, 230, 255, g));
                        }
                    }
                }
            } else {
                // ---- 压在弧线轮廓上的边界像素：8×8 颜色超采样 ----
                /* 「糊环」里是模糊底图；边界混色用的原始底色直接读当前帧
                   （此像素还没写入，仍是引擎刚铺好的真实背景）。 */
                let 原色 = 目标.读像素(x, y).map(|c| c.到ARGB() & 0x00FF_FFFF).unwrap_or(0);
                let (or, og, ob) = (
                    ((原色 >> 16) & 0xFF) as i32,
                    ((原色 >> 8) & 0xFF) as i32,
                    (原色 & 0xFF) as i32,
                );
                let 深 = -外边;
                let mut 采x = lx.clamp(0, w - 1);
                let mut 采y = ly.clamp(0, h - 1);
                if root > 0 && 深 > 0 && 深 < 折射带 {
                    let 余 = 折射带 - 深;
                    let 偏 = 折射位移 * 余 * 余 / (折射带 * 折射带);
                    let spx = x定 + dx * 偏 / root;
                    let spy = y定 + dy * 偏 / root;
                    采x = (spx / 亚).clamp(0, (w - 1) as i64) as i32;
                    采y = (spy / 亚).clamp(0, (h - 1) as i64) as i32;
                }
                let bv = unsafe {
                    *糊基.add((采y as usize % 行环) * 单行上限 + 采x as usize)
                };
                let br = ((bv >> 16) & 0xFF) as i32;
                let bg = ((bv >> 8) & 0xFF) as i32;
                let bb = (bv & 0xFF) as i32;
                let mut 累r = 0i64;
                let mut 累g = 0i64;
                let mut 累b = 0i64;
                let mut 入 = 0i32;
                let mut sy = 0i32;
                while sy < 8 {
                    let 子y = ly as i64 * 亚 + sy as i64 * 2 + 1;
                    let mut sx = 0i32;
                    while sx < 8 {
                        let 子x = lx as i64 * 亚 + sx as i64 * 2 + 1;
                        let 子cx = 子x.clamp(圆角定, 宽定 - 圆角定);
                        let 子cy = 子y.clamp(圆角定, 高定 - 圆角定);
                        let 子dx = 子x - 子cx;
                        let 子dy = 子y - 子cy;
                        let 子根 = 液态整数根((子dx * 子dx + 子dy * 子dy) as u64);
                        if 子根 < 圆角定 {
                            let c = 液态调色(
                                br, bg, bb, lx, ly, w, h,
                                (圆角定 - 子根).max(0), 深色,
                            );
                            累r += c.0 as i64;
                            累g += c.1 as i64;
                            累b += c.2 as i64;
                            入 += 1;
                        }
                        sx += 1;
                    }
                    sy += 1;
                }
                let (fr, fg, fb) = if 入 > 0 {
                    ((累r / 入 as i64) as i32, (累g / 入 as i64) as i32, (累b / 入 as i64) as i32)
                } else {
                    (or, og, ob)
                };
                // 没被玻璃盖住的背景部分同样按比例带阴影/外辉光。
                let mut 底r = or;
                let mut 底g = og;
                let mut 底b = ob;
                if 入 < 64 {
                    let 外分 = 64 - 入;
                    let 距 = 外边.max(0);
                    if 距 <= 影限 {
                        let below = (y定 - (高定 - 影起)).clamp(0, 影幅) as i32;
                        let strength = 75 + below * 90 / 影幅 as i32;
                        let rem = 影限 - 距;
                        let a_base = (strength as i64) * rem * rem * rem * rem
                            / (影限 * 影限 * 影限 * 影限);
                        let a = (a_base * 外分 as i64 / 64) as i32;
                        底r = 底r * (255 - a) / 255;
                        底g = 底g * (255 - a) / 255;
                        底b = 底b * (255 - a) / 255;
                        if 距 <= 外辉带 {
                            let n = 外辉带 - 距;
                            let g = ((n * n * 9 / (外辉带 * 外辉带)) * 外分 as i64 / 64) as i32;
                            底r = 液态混通道(底r, 210, g);
                            底g = 液态混通道(底g, 230, g);
                            底b = 液态混通道(底b, 255, g);
                        }
                    }
                }
                let cr = (fr * 入 + 底r * (64 - 入) + 32) / 64;
                let cg = (fg * 入 + 底g * (64 - 入) + 32) / 64;
                let cb = (fb * 入 + 底b * (64 - 入) + 32) / 64;
                目标.填像素(x, y, 颜色::rgba(cr as u8, cg as u8, cb as u8, 255));
            }
            x += 1;
        }
        y += 1;
    }
}
