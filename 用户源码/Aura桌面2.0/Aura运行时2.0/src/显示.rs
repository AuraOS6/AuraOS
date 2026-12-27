/// 屏幕后备缓冲的预分配上限（覆盖分辨率档表最大档 2560×1600）。
///
/// ring3 的 kfree 是空实现：改分辨率时如果按新尺寸重新 kmalloc，旧块永久泄漏；
/// 再叠加 40MB 媒体缓冲会耗尽 64MB 堆窗，后备缓冲退化为 null → 直写 LFB。
/// 没有整帧提交边界后，悬停预选框/窗口内容的局部重绘会直接改可见缓冲而闪烁。
/// 因此启动时按档表上限一次分配，此后任何分辨率都复用同一块缓冲（只清当前字节）。
const 后备缓冲上限: usize = 2560 * 1600 * 4;

extern "C" {
    /// 运行期改分辨率（Bochs VBE / VMware SVGA）；返回 0 成功、负值为内核错误码。
    fn fbcon_set_resolution(w: i32, h: i32) -> i32;
    fn fbcon_res_count() -> i32;
    fn fbcon_res_get(index: i32, w: *mut i32, h: *mut i32) -> i32;
    fn fbcon_zoom_count() -> i32;
    fn fbcon_zoom_get(index: i32, pct: *mut i32) -> i32;
}

/// 帧缓冲物理像素尺寸（桌面布局用的 `FB宽/高` 是除以界面缩放后的逻辑尺寸）。
static mut 物理宽: u32 = 0;
static mut 物理高: u32 = 0;
/// 分辨率每成功切换一次 +1，桌面入口据此刷新屏幕画布与偏置。
static mut 屏幕代数计: u32 = 0;
/// 桌面界面缩放百分比：逻辑尺寸 = 物理尺寸 × 100 / 界面缩放。
static mut 界面缩放值: u32 = 100;
/// 屏幕后备缓冲容量（字节）；ring3 的 kfree 是空实现，只能按容量复用避免反复泄漏。
static mut 后备缓冲容量: usize = 0;
/// 界面缩放时桌面离屏逻辑画布的后备内存（同样按容量复用）。
static mut 逻辑缓冲指针: *mut u32 = core::ptr::null_mut();
static mut 逻辑缓冲容量: usize = 0;

/// 取得帧缓冲并挂起内核控制台输出。返回 `None` = 没有可用帧缓冲。
pub fn 打开屏幕() -> Option<屏幕画布> {
    let mut 宽 = 0u32;
    let mut 高 = 0u32;
    let mut 跨距 = 0u32;
    let mut 基址: *mut u32 = core::ptr::null_mut();
    unsafe {
        if fbcon_get_fb_info(&mut 宽, &mut 高, &mut 跨距, &mut 基址) != 0
            || 基址.is_null()
            || 宽 == 0
            || 高 == 0
        {
            return None;
        }
        FB宽 = (宽 * 100 / 界面缩放值.max(1)).max(1);
        FB高 = (高 * 100 / 界面缩放值.max(1)).max(1);
        FB跨距 = 跨距;
        FB基址 = 基址;
        物理宽 = 宽;
        物理高 = 高;
        // 接管屏幕：先拿到 LFB，再挂起控制台，避免日志与界面抢像素。
        fbcon_suspend();
    }
    let 输出跨距像素 = 跨距 / 4;
    // Chromium/Android 的合成器不会把半成品直接光栅到扫描输出：先画到后备缓冲，
    // 一整帧（场景 + 即时层 + 窗口 + 光标）结束后再按损坏瓦片提交。这样帧内
    // “先铺背景再画菜单/先撤光标再盖章”的中间状态永远不可见。
    // 按档表最大分辨率一次分配，避免改分辨率时重新 kmalloc（ring3 不能释放旧块）。
    // 极端分辨率或堆不足时后备缓冲为 null，继续用直接 LFB 画（功能不丢，退回旧模式）。
    let 影子字节 = match (宽 as usize)
        .checked_mul(高 as usize)
        .and_then(|n| n.checked_mul(4))
    {
        Some(字节) if 字节 != 0 => 字节,
        _ => 0usize,
    };
    let 初始容量 = 影子字节.max(后备缓冲上限);
    let mut 后备缓冲 = core::ptr::null_mut::<u32>();
    let mut 后备容量 = 0usize;
    if 影子字节 != 0 {
        // 先按上限申请；老 32MB 桌面包放不下时退回按当前尺寸申请。
        unsafe {
            let p = kmalloc(初始容量, 1) as *mut u32;
            if !p.is_null() {
                core::ptr::write_bytes(p as *mut u8, 0, 影子字节);
                后备缓冲 = p;
                后备容量 = 初始容量;
            } else {
                let q = kmalloc(影子字节, 1) as *mut u32;
                if !q.is_null() {
                    core::ptr::write_bytes(q as *mut u8, 0, 影子字节);
                    后备缓冲 = q;
                    后备容量 = 影子字节;
                }
            }
        }
    }
    let 双缓冲 = !后备缓冲.is_null();
    unsafe {
        后备缓冲容量 = 后备容量;
    }
    if 双缓冲 {
        日志(
            b"[GFX] screen shadow buffer ready: draw offscreen, present by damage\n\0".as_ptr(),
            &[],
        );
    } else {
        日志(
            b"[GFX] screen shadow buffer unavailable: fallback to direct LFB\n\0".as_ptr(),
            &[],
        );
    }
    Some(屏幕画布 {
        宽,
        高,
        跨距像素: if 双缓冲 { 宽 } else { 输出跨距像素 },
        基址: if 双缓冲 { 后备缓冲 } else { 基址 },
        输出基址: 基址,
        输出跨距像素,
        后备缓冲,
        双缓冲,
        待呈位图: [0u64; 待呈字数],
        待呈全: false,
        待呈有: false,
        裁剪x0: 0,
        裁剪y0: 0,
        裁剪x1: 宽 as i32,
        裁剪y1: 高 as i32,
        绘制计数: 0,
        不排空: false,
        容器: false,
    })
}

/// 当前帧缓冲物理尺寸（不打开屏幕也可查询）。
pub fn 当前物理尺寸() -> (u32, u32) {
    let mut 宽 = 0u32;
    let mut 高 = 0u32;
    let mut 跨距 = 0u32;
    let mut 基址: *mut u32 = core::ptr::null_mut();
    unsafe {
        if fbcon_get_fb_info(&mut 宽, &mut 高, &mut 跨距, &mut 基址) != 0 {
            return (物理宽, 物理高);
        }
    }
    (宽, 高)
}

pub fn 物理屏宽() -> u32 {
    unsafe { 物理宽 }
}

pub fn 物理屏高() -> u32 {
    unsafe { 物理高 }
}

pub fn 界面缩放() -> u32 {
    unsafe { 界面缩放值.max(1) }
}

pub fn 屏幕代数() -> u32 {
    unsafe { 屏幕代数计 }
}

/// 缩放预设档位总数（来自内核显示驱动单一真值源）。
pub fn 缩放档数() -> u32 {
    unsafe { fbcon_zoom_count().max(1) as u32 }
}

/// 第 `i` 档缩放百分比（0 起）。
pub fn 缩放档(i: u32) -> Option<u32> {
    let mut pct = 0i32;
    unsafe {
        if fbcon_zoom_get(i as i32 + 1, &mut pct) == 1 && pct >= 50 && pct <= 400 {
            Some(pct as u32)
        } else {
            None
        }
    }
}

/// 分辨率预设档位总数（来自内核显示驱动单一真值源）。
pub fn 分辨率档数() -> u32 {
    unsafe { fbcon_res_count().max(1) as u32 }
}

/// 第 `i` 档分辨率（0 起）。
pub fn 分辨率档(i: u32) -> Option<(u32, u32)> {
    let mut w = 0i32;
    let mut h = 0i32;
    unsafe {
        if fbcon_res_get(i as i32 + 1, &mut w, &mut h) == 1 && w > 0 && h > 0 {
            Some((w as u32, h as u32))
        } else {
            None
        }
    }
}

/// 设置界面缩放百分比（50..400）。只改逻辑尺寸，不碰内核控制台缩放；
/// 桌面入口每帧据此重建逻辑画布并把画面等比放大到物理帧缓冲。
pub fn 设界面缩放(pct: u32) -> i32 {
    if !(50..=400).contains(&pct) {
        return -2;
    }
    unsafe {
        界面缩放值 = pct;
        if 物理宽 > 0 && 物理高 > 0 {
            FB宽 = (物理宽 * 100 / pct).max(1);
            FB高 = (物理高 * 100 / pct).max(1);
        }
    }
    0
}

/// 立即切换物理分辨率。成功返回 0，之后桌面入口会在下一帧刷新屏幕画布几何。
pub fn 设分辨率(w: u32, h: u32) -> i32 {
    if w == 0 || h == 0 {
        return -2;
    }
    let rc = unsafe { fbcon_set_resolution(w as i32, h as i32) };
    if rc != 0 {
        return rc;
    }
    // 改分辨率会唤醒控制台重绘；立刻再次挂起，避免内核日志盖住桌面。
    unsafe {
        fbcon_suspend();
    }
    let (nw, nh) = 当前物理尺寸();
    unsafe {
        if nw > 0 && nh > 0 {
            物理宽 = nw;
            物理高 = nh;
        }
        let pct = 界面缩放值.max(1);
        FB宽 = (物理宽 * 100 / pct).max(1);
        FB高 = (物理高 * 100 / pct).max(1);
        屏幕代数计 = 屏幕代数计.wrapping_add(1);
    }
    0
}

/// 分辨率切换后刷新物理屏幕画布（尺寸 / 跨距 / 输出基址 / 后备缓冲 / 裁剪）。
pub fn 刷新物理画布(画布: &mut 屏幕画布) -> bool {
    let mut 宽 = 0u32;
    let mut 高 = 0u32;
    let mut 跨距 = 0u32;
    let mut 基址: *mut u32 = core::ptr::null_mut();
    unsafe {
        if fbcon_get_fb_info(&mut 宽, &mut 高, &mut 跨距, &mut 基址) != 0
            || 基址.is_null()
            || 宽 == 0
            || 高 == 0
            || 跨距 == 0
        {
            return false;
        }
        物理宽 = 宽;
        物理高 = 高;
        let pct = 界面缩放值.max(1);
        FB宽 = (宽 * 100 / pct).max(1);
        FB高 = (高 * 100 / pct).max(1);
        FB跨距 = 跨距;
        FB基址 = 基址;
        let 输出跨距像素 = 跨距 / 4;
        let 影子字节 = match (宽 as usize)
            .checked_mul(高 as usize)
            .and_then(|n| n.checked_mul(4))
        {
            Some(字节) if 字节 != 0 => 字节,
            _ => 0usize,
        };
        let mut 后备 = 画布.后备缓冲;
        if 影子字节 == 0 {
            后备 = core::ptr::null_mut();
            后备缓冲容量 = 0;
        } else if 后备.is_null() || 后备缓冲容量 < 影子字节 {
            // 正常启动已按 后备缓冲上限 一次分配，档表内任何分辨率都走复用分支；
            // 只有超过档表上限（或启动时堆紧张退回过按尺寸申请）才会重新申请。
            // ring3 无法归还旧块，申请失败就如实退回直写 LFB（写诊断日志）。
            let 申请量 = 影子字节.max(后备缓冲上限);
            let mut p = kmalloc(申请量, 1) as *mut u32;
            let mut 新容量 = 申请量;
            if p.is_null() && 申请量 != 影子字节 {
                p = kmalloc(影子字节, 1) as *mut u32;
                新容量 = 影子字节;
            }
            if p.is_null() {
                后备 = core::ptr::null_mut();
                后备缓冲容量 = 0;
            } else {
                core::ptr::write_bytes(p as *mut u8, 0, 影子字节);
                后备 = p;
                后备缓冲容量 = 新容量;
            }
        } else {
            core::ptr::write_bytes(后备 as *mut u8, 0, 影子字节);
        }
        if 后备.is_null() {
            日志(
                b"[GFX] resize: shadow buffer unavailable, fallback to direct LFB\n\0".as_ptr(),
                &[],
            );
        }
        let 双缓冲 = !后备.is_null();
        画布.宽 = 宽;
        画布.高 = 高;
        画布.跨距像素 = if 双缓冲 { 宽 } else { 输出跨距像素 };
        画布.基址 = if 双缓冲 { 后备 } else { 基址 };
        画布.输出基址 = 基址;
        画布.输出跨距像素 = 输出跨距像素;
        画布.后备缓冲 = 后备;
        画布.双缓冲 = 双缓冲;
        画布.待呈位图 = [0u64; 待呈字数];
        画布.待呈全 = 双缓冲;
        画布.待呈有 = 双缓冲;
        画布.裁剪x0 = 0;
        画布.裁剪y0 = 0;
        画布.裁剪x1 = 宽 as i32;
        画布.裁剪y1 = 高 as i32;
        画布.绘制计数 = 0;
    }
    true
}

/// 界面缩放 != 100 时的逻辑画布（桌面按缩小后的逻辑尺寸布局并绘制）。
/// 缓冲按最大需求复用，避免反复切换缩放把 ring3 堆吃光。
pub fn 准备逻辑画布(宽: u32, 高: u32) -> Option<屏幕画布> {
    if 宽 == 0 || 高 == 0 {
        return None;
    }
    let 像素 = (宽 as usize).checked_mul(高 as usize)?;
    if 像素 == 0 {
        return None;
    }
    let 字节 = 像素.checked_mul(4)?;
    unsafe {
        if 逻辑缓冲指针.is_null() || 逻辑缓冲容量 < 字节 {
            // 按档位上限复用，避免连续调低缩放时逐档遗留整张逻辑画布。
            let mut 容量 = 字节.max(后备缓冲上限);
            let mut p = kmalloc(容量, 1) as *mut u32;
            // 加载器可能因地址空间不足缩小堆窗，先保住当前档位。
            if p.is_null() && 字节 < 容量 {
                容量 = 字节;
                p = kmalloc(容量, 1) as *mut u32;
            }
            if p.is_null() {
                return None;
            }
            逻辑缓冲指针 = p;
            逻辑缓冲容量 = 容量;
        }
        core::ptr::write_bytes(逻辑缓冲指针 as *mut u8, 0, 字节);
        Some(屏幕画布 {
            宽,
            高,
            跨距像素: 宽,
            基址: 逻辑缓冲指针,
            输出基址: 逻辑缓冲指针,
            输出跨距像素: 宽,
            后备缓冲: core::ptr::null_mut(),
            双缓冲: false,
            待呈位图: [0u64; 待呈字数],
            待呈全: false,
            待呈有: false,
            裁剪x0: 0,
            裁剪y0: 0,
            裁剪x1: 宽 as i32,
            裁剪y1: 高 as i32,
            绘制计数: 0,
            不排空: false,
            容器: false,
        })
    }
}

/// 把逻辑画布上的一块源区域等比放大（最近邻）写入物理画布并标记目标脏瓦片。
/// 垂直方向相邻物理行常映射到同一逻辑行，直接复用上一行结果减少计算。
fn 缩放区域(
    源: &屏幕画布, 目: &mut 屏幕画布, sx0: usize, sy0: usize, sx1: usize, sy1: usize
) {
    let 源宽 = 源.宽 as usize;
    let 源高 = 源.高 as usize;
    let 目宽 = 目.宽 as usize;
    let 目高 = 目.高 as usize;
    if 源宽 == 0 || 源高 == 0 || 目宽 == 0 || 目高 == 0 {
        return;
    }
    let sx0 = sx0.min(源宽);
    let sx1 = sx1.min(源宽);
    let sy0 = sy0.min(源高);
    let sy1 = sy1.min(源高);
    if sx1 <= sx0 || sy1 <= sy0 {
        return;
    }
    // 目标区间保守向两侧取整，保证源区域对应的目标像素全覆盖。
    let dx0 = ((sx0 * 目宽) / 源宽).min(目宽);
    let dx1 = (((sx1 * 目宽) + 源宽 - 1) / 源宽).min(目宽);
    let dy0 = ((sy0 * 目高) / 源高).min(目高);
    let dy1 = (((sy1 * 目高) + 源高 - 1) / 源高).min(目高);
    if dx1 <= dx0 || dy1 <= dy0 {
        return;
    }
    let 目跨距 = 目.跨距像素 as usize;
    let 源跨距 = 源.跨距像素 as usize;
    let mut 上sy = usize::MAX;
    let mut py = dy0;
    unsafe {
        while py < dy1 {
            let mut sy = (py * 源高) / 目高;
            if sy >= 源高 {
                sy = 源高 - 1;
            }
            let 目行 = 目.基址.add(py * 目跨距);
            if sy == 上sy && py > dy0 {
                let 上行 = 目.基址.add((py - 1) * 目跨距);
                core::ptr::copy_nonoverlapping(上行.add(dx0), 目行.add(dx0), dx1 - dx0);
            } else {
                上sy = sy;
                let 源行 = 源.基址.add(sy * 源跨距);
                let mut px = dx0;
                while px < dx1 {
                    let mut sx = (px * 源宽) / 目宽;
                    if sx >= 源宽 {
                        sx = 源宽 - 1;
                    }
                    *目行.add(px) = *源行.add(sx);
                    px += 1;
                }
            }
            py += 1;
        }
    }
    目.标待呈(dx0 as i32, dy0 as i32, dx1 as i32, dy1 as i32);
}

/// 把逻辑画布自上次呈现以来写过的脏瓦片等比放大到物理画布并标记提交。
/// 缩放 != 100 时桌面只在有绘制/光标移动时提交（空闲帧是 O(1) no-op）。
pub fn 缩放呈现(源: &mut 屏幕画布, 目: &mut 屏幕画布) {
    if 源.基址.is_null()
        || 目.基址.is_null()
        || 源.宽 == 0
        || 源.高 == 0
        || 目.宽 == 0
        || 目.高 == 0
    {
        源.待呈全 = false;
        源.待呈有 = false;
        源.待呈位图 = [0u64; 待呈字数];
        return;
    }
    if !源.待呈有 && !源.待呈全 {
        return;
    }
    let 网格 = 源.待呈网格();
    if 源.待呈全 || 网格.is_none() {
        缩放区域(源, 目, 0, 0, 源.宽 as usize, 源.高 as usize);
    } else if let Some((列数, 行数)) = 网格 {
        let 瓦 = 待呈瓦边 as usize;
        let 源宽 = 源.宽 as usize;
        let 源高 = 源.高 as usize;
        let mut 行 = 0usize;
        while 行 < 行数 {
            let mut 列 = 0usize;
            while 列 < 列数 {
                let idx = 行 * 列数 + 列;
                if (源.待呈位图[idx >> 6] >> (idx & 63)) & 1 == 0 {
                    列 += 1;
                    continue;
                }
                let 起列 = 列;
                while 列 < 列数 {
                    let j = 行 * 列数 + 列;
                    if (源.待呈位图[j >> 6] >> (j & 63)) & 1 == 0 {
                        break;
                    }
                    列 += 1;
                }
                let sx0 = 起列 * 瓦;
                let sx1 = (列 * 瓦).min(源宽);
                let sy0 = 行 * 瓦;
                let sy1 = ((行 + 1) * 瓦).min(源高);
                缩放区域(源, 目, sx0, sy0, sx1, sy1);
            }
            行 += 1;
        }
    }
    源.待呈位图 = [0u64; 待呈字数];
    源.待呈全 = false;
    源.待呈有 = false;
}

// 家目录下的 display.cfg 是物理宽、高、百分比，独立设置应用和两套桌面共用。
fn 解析显示配置(文: &[u8]) -> (Option<(u32, u32)>, u32) {
    let mut 数 = [0u32; 3];
    let mut 数数 = 0usize;
    let mut 当前 = 0u32;
    let mut 有 = false;
    for &c in 文 {
        if c.is_ascii_digit() {
            当前 = 当前.saturating_mul(10).saturating_add((c - b'0') as u32);
            有 = true;
        } else if 有 {
            if 数数 < 3 {
                数[数数] = 当前;
                数数 += 1;
            }
            当前 = 0;
            有 = false;
        }
    }
    if 有 && 数数 < 3 {
        数[数数] = 当前;
        数数 += 1;
    }
    let 分辨率 = if 数数 >= 2 && (640..=3840).contains(&数[0]) && (480..=2160).contains(&数[1])
    {
        Some((数[0], 数[1]))
    } else {
        None
    };
    let 缩放 = if 数数 >= 3 && (50..=400).contains(&数[2]) {
        数[2]
    } else {
        100
    };
    (分辨率, 缩放)
}

pub fn 读显示配置() -> (Option<(u32, u32)>, u32) {
    let mut 路 = [0u8; 512];
    let 长 = 家路径(&mut 路, b"/display.cfg");
    if !路[..长].ends_with(b"/display.cfg") {
        return (None, 100);
    }
    let mut 文 = [0u8; 64];
    let n = 读文件(&路[..=长], &mut 文);
    if n == 0 {
        return (None, 100);
    }
    解析显示配置(&文[..n])
}

pub fn 写显示配置(宽: u32, 高: u32, 缩放: u32) -> bool {
    let mut 路 = [0u8; 512];
    let 长 = 家路径(&mut 路, b"/display.cfg");
    if !路[..长].ends_with(b"/display.cfg") {
        return false;
    }
    let mut 出 = [0u8; 36];
    let mut i = 0;
    for mut n in [宽, 高, 缩放] {
        let 起 = i;
        loop {
            出[i] = b'0' + (n % 10) as u8;
            n /= 10;
            i += 1;
            if n == 0 {
                break;
            }
        }
        出[起..i].reverse();
        出[i] = b' ';
        i += 1;
    }
    出[i - 1] = b'\n';
    写文件(&路[..=长], &出[..i])
}

pub fn 合适缩放(宽: u32, 高: u32, 百分比: u32) -> u32 {
    if 宽 * 100 >= 640 * 百分比 && 高 * 100 >= 480 * 百分比 {
        百分比
    } else {
        100
    }
}

/// 最后一行只对应物理底边，避免相邻两行被缩放取整到同一个触发点。
pub fn 映射坐标轴(v: i32, 物理: u32, 逻辑: u32) -> i32 {
    let 末 = 逻辑.saturating_sub(1) as i32;
    if v >= 物理.saturating_sub(1) as i32 {
        return 末;
    }
    ((v.max(0) as i64 * 逻辑 as i64 / 物理.max(1) as i64) as i32).min((末 - 1).max(0))
}

#[cfg(test)]
mod 显示回归 {
    use super::*;

    #[test]
    fn 只在物理底边触底() {
        for h in [600, 720, 768, 900, 1080, 1440, 1600] {
            for pct in [100, 125, 150, 175, 200, 225, 250] {
                let 逻辑 = h * 100 / pct;
                for y in 0..h {
                    assert_eq!(映射坐标轴(y as i32, h, 逻辑) as u32 == 逻辑 - 1, y == h - 1);
                }
            }
        }
    }

    #[test]
    fn 损坏配置不越界() {
        assert_eq!(解析显示配置(b"0 9000 0"), (None, 100));
        assert_eq!(解析显示配置(b"1280 720 125\n"), (Some((1280, 720)), 125));
        assert_eq!(合适缩放(800, 600, 150), 100);
        assert_eq!(合适缩放(800, 600, 125), 125);
    }
}
