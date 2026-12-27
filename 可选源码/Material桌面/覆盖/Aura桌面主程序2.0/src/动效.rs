// 从 linux-desktop-shell/main.py 的 easing / slide_shelf / zoom_dock 移植。
// 所有时钟均使用宿主的单调毫秒，鼠标轮询和垂直位置本身不能产生触底事件。
#[derive(Clone, Copy, PartialEq)]
enum 过渡种类 {
    打开,
    最小,
    恢复,
    关闭,
    调整,
    弹出,
    收回,
}
#[derive(Clone, Copy)]
enum 曲线 {
    进入,
    离开,
    标准,
    强调,
}
fn 贝塞尔(t: f32, x1: f32, y1: f32, x2: f32, y2: f32) -> f32 {
    if t <= 0. || t >= 1. {
        return t.clamp(0., 1.);
    }
    let f =
        |u: f32, a: f32, b: f32| u * (3. * (1. - u) * (1. - u) * a + 3. * (1. - u) * u * b + u * u);
    let (mut lo, mut hi) = (0., 1.);
    for _ in 0..16 {
        let u = (lo + hi) * 0.5;
        if f(u, x1, x2) < t {
            lo = u
        } else {
            hi = u
        }
    }
    f((lo + hi) * 0.5, y1, y2)
}
fn 缓动(t: f32, c: 曲线) -> f32 {
    match c {
        曲线::进入 => 贝塞尔(t, 0.05, 0.7, 0.1, 1.),
        曲线::离开 => 贝塞尔(t, 0.3, 0., 0.8, 0.15),
        曲线::标准 => 贝塞尔(t, 0.2, 0., 0., 1.),
        曲线::强调 => {
            if t < 1. / 6. {
                0.4 * 缓动(t * 6., 曲线::离开)
            } else {
                0.4 + 0.6 * 缓动((6. * t - 1.) / 5., 曲线::进入)
            }
        }
    }
}
fn 插值(a: i32, b: i32, t: f32) -> i32 {
    let v = (b - a) as f32 * t;
    a + (v + if v < 0. { -0.5 } else { 0.5 }) as i32
}
fn 变换(a: 矩形, b: 矩形, t: f32) -> 矩形 {
    矩形::新(
        插值(a.x, b.x, t),
        插值(a.y, b.y, t),
        插值(a.宽 as i32, b.宽 as i32, t).max(1) as u32,
        插值(a.高 as i32, b.高 as i32, t).max(1) as u32,
    )
}
fn 缩进(r: 矩形, k: u32, dy: i32) -> 矩形 {
    let (w, h) = (r.宽 * k / 100, r.高 * k / 100);
    矩形::新(
        r.x + ((r.宽 - w) / 2) as i32,
        r.y + ((r.高 - h) / 2) as i32 + dy,
        w,
        h,
    )
}
#[derive(Clone, Copy)]
struct 动画 {
    码: u8,
    种: 过渡种类,
    源: 矩形,
    始: 矩形,
    终: 矩形,
    现: 矩形,
    起: Option<u32>,
    用时: u32,
    透明度: u32,
}
impl 动画 {
    fn 推进(&mut self, now: u32) -> bool {
        use 过渡种类::*;
        let (ms, c) = match self.种 {
            打开 | 恢复 => (350, 曲线::进入),
            关闭 => (200, 曲线::离开),
            最小 => (300, 曲线::标准),
            调整 => (500, 曲线::强调),
            弹出 => (300, 曲线::进入),
            收回 => (150, 曲线::离开),
        };
        // 软件后端可能一帧就耗尽全程。正常帧按实时时钟，极慢帧保留必要的中间状态。
        self.用时 += self
            .起
            .replace(now)
            .map(|last| now.wrapping_sub(last).min(ms / 4))
            .unwrap_or(0);
        let dt = self.用时;
        let k = 缓动(dt as f32 / ms as f32, c);
        self.现 = 变换(self.始, self.终, k);
        self.透明度 = match self.种 {
            关闭 | 最小 | 收回 => ((1. - k) * 409.6) as u32,
            调整 => 256,
            _ => (k * 422.4) as u32,
        }
        .min(256);
        dt < ms
    }
}
struct 材质状态 {
    最大: bool,
    合并: bool,
    展开: bool,
    离开: Option<u32>,
    位移: i32,
    起移: i32,
    终移: i32,
    起时: u32,
    滑行: u32,
    鱼眼已用: u32,
    按压: Option<usize>,
    按压时: u32,
    缩量: i32,
    放大: [i32; 栏容量],
    初值: [f32; 栏容量],
    目标: [f32; 栏容量],
    尺寸: [f32; 栏容量],
    鱼眼起: u32,
    鱼眼时长: u32,
    动画: Option<动画>,
    纹理: Option<aura_runtime_2::动效纹理>,
    尝试: bool,
    贴边: [bool; 10],
    吸附: Option<矩形>,
    弹层: Option<动画>,
    弹层开: bool,
    已缓存: bool,
    悬停: Option<usize>,
    停时: u32,
    提示: bool,
}
impl 材质状态 {
    const fn 新() -> Self {
        Self {
            最大: false,
            合并: false,
            展开: false,
            离开: None,
            位移: 0,
            起移: 0,
            终移: 0,
            起时: 0,
            滑行: 0,
            鱼眼已用: 0,
            按压: None,
            按压时: 0,
            缩量: 0,
            放大: [0; 栏容量],
            初值: [0.; 栏容量],
            目标: [0.; 栏容量],
            尺寸: [0.; 栏容量],
            鱼眼起: 0,
            鱼眼时长: 0,
            动画: None,
            纹理: None,
            尝试: false,
            贴边: [false; 10],
            吸附: None,
            弹层: None,
            弹层开: false,
            已缓存: false,
            悬停: None,
            停时: 0,
            提示: false,
        }
    }
    fn 下沉(&mut self, now: u32, 最大: bool, 触底: bool, 留住: bool) -> bool {
        let changed = self.最大 != 最大;
        if changed {
            self.最大 = 最大;
            self.合并 = false;
            self.展开 = false;
            self.离开 = None;
        }
        if 最大 && !changed {
            if 触底 {
                self.展开 = true;
                self.合并 = true;
            }
            if !self.展开 || 留住 || 触底 {
                self.离开 = None;
            } else if now.wrapping_sub(*self.离开.get_or_insert(now)) >= 450 {
                self.展开 = false;
                self.离开 = None;
            }
        }
        let end = if 最大 && !self.展开 { 128 } else { 0 };
        if end != self.终移 {
            self.起移 = self.位移;
            self.终移 = end;
            self.起时 = now;
            self.滑行 = 0;
        }
        let ms = (if end == 0 { 300 } else { 200 }) * (end - self.起移).abs() as u32 / 128;
        // 慢帧按实际绘制进度限步，避免整段滑动跳过屏幕可见部分。
        self.滑行 = (self.滑行 + now.wrapping_sub(self.起时).min(32)).min(ms);
        self.起时 = now;
        let k = 缓动(
            self.滑行 as f32 / ms.max(1) as f32,
            if end == 0 {
                曲线::进入
            } else {
                曲线::离开
            },
        );
        let prev = self.位移;
        self.位移 = 插值(self.起移, end, k);
        if 最大 && self.位移 == 128 {
            self.合并 = true;
        }
        changed || prev != self.位移 || 触底
    }
    fn 鱼眼(&mut self, now: u32, x: Option<i32>, n: i32, unit: i32, room: i32) -> bool {
        let mut next = [0f32; 栏容量];
        let pitch = (unit + 4) as f32;
        if let Some(px) = x {
            for i in 0..n as usize {
                let center = (i as f32 - (n - 1) as f32 * 0.5) * pitch;
                let d = ((px as f32 - center).abs() / (2. * pitch)).min(1.);
                // no_std 上以八阶多项式计算 cos²，区间为 0..π/2。
                let z = d * core::f32::consts::FRAC_PI_2;
                let z = z * z;
                let cos = 1. - z * (0.5 - z * (1. / 24. - z * (1. / 720. - z / 40320.)));
                next[i] = if d >= 1. {
                    0.
                } else {
                    unit as f32 * 0.5 * cos * cos
                };
            }
            let scale = (room.max(0) as f32 / next.iter().sum::<f32>().max(1.)).min(1.);
            for a in &mut next {
                *a *= scale;
            }
        }
        let mut dirty = false;
        if self.鱼眼时长 > 0 {
            let dt = self.鱼眼已用 + now.wrapping_sub(self.鱼眼起).min(32);
            self.鱼眼起 = now;
            self.鱼眼已用 = dt;
            let t = 缓动(dt as f32 / self.鱼眼时长 as f32, 曲线::标准);
            for i in 0..栏容量 {
                self.尺寸[i] = self.初值[i] + (self.目标[i] - self.初值[i]) * t;
                let new = (self.尺寸[i] + 0.5) as i32;
                dirty |= new != self.放大[i];
                self.放大[i] = new;
            }
            if dt >= self.鱼眼时长 {
                self.鱼眼时长 = 0;
            }
        }
        if next != self.目标 {
            self.初值 = self.尺寸;
            self.目标 = next;
            self.鱼眼起 = now;
            self.鱼眼已用 = 0;
            self.鱼眼时长 = if x.is_some() { 150 } else { 200 };
        }
        dirty
    }
}
impl 桌面 {
    pub fn 捕获指针(&self) -> bool {
        self.状态.拖拽.is_some()
            || self.内置拖动 != 0
            || self.框选.is_some()
            || self.状态.控制中心拖动.is_some()
    }
    fn 栏参数(&self) -> (i32, i32, i32, i32, i32) {
        let s = self.状态.屏幕;
        let w = s.宽 as i32;
        let n = (self.任务栏项目数() + self.状态.运行窗口数).clamp(1, 栏容量) as i32;
        let left = if w < 980 { 68 } else { 160 };
        let right = 布局::托盘区宽 + 布局::码头内边 * 2;
        let span = (w - 36 - left - right - 16).max(32);
        let unit = if s.高 >= 660 { 52 } else { 44 };
        let u = unit.min(((span - 12) / n - 4).max(10));
        let width = span.min((u + 4) * n + 12 + (u * 115 + 50) / 100);
        (n, u, left, right, width)
    }
    fn 栏边界(&self, s: 尺寸) -> 矩形 {
        let mut b = 布局::码头(s, 0, 0);
        if self.材质.合并 {
            let (_, _, l, r, width) = self.栏参数();
            b.宽 = (l + r + width + 16).min(s.宽 as i32) as u32;
            b.x = (s.宽 - b.宽) as i32 / 2;
            b.y = s.高 as i32 - 8 - b.高 as i32;
        }
        b.y += self.材质.位移;
        b
    }
    fn 栏中心(&self) -> i32 {
        let s = self.状态.屏幕;
        let b = self.坞(s);
        let (_, _, l, r, w) = self.栏参数();
        if self.材质.合并 {
            b.x + 8 + l + w / 2
        } else {
            (s.宽 as i32 / 2)
                .max(b.x + l + 8 + w / 2)
                .min(b.右() as i32 - r - 8 - (w + 1) / 2)
        }
    }
    fn 栏格(&self) -> 矩形 {
        let (n, u, _, _, _) = self.栏参数();
        let w = n * (u + 4) + 12 + self.材质.放大[..n as usize].iter().sum::<i32>();
        let b = self.坞(self.状态.屏幕);
        矩形::新(self.栏中心() - w / 2, b.y, w as u32, b.高)
    }
    fn 栏图标(&self, i: usize) -> 矩形 {
        let (n, u, _, _, _) = self.栏参数();
        if i >= n as usize {
            return 矩形::零();
        }
        let r = self.栏格();
        let x = r.x + 8 + (u + 4) * i as i32 + self.材质.放大[..i].iter().sum::<i32>();
        let size = u + self.材质.放大[i];
        矩形::新(
            x,
            r.y + (r.高 as i32 + u) / 2 - size,
            size as u32,
            size as u32,
        )
    }
    fn 胶囊(&self) -> [矩形; 3] {
        let b = self.坞(self.状态.屏幕);
        let (_, _, l, r, _) = self.栏参数();
        [
            矩形::新(b.x, b.y, l as u32, b.高),
            self.栏格(),
            矩形::新(b.右() as i32 - r, b.y, r as u32, b.高),
        ]
    }
    pub fn 底栏过渡中(&self) -> bool {
        self.材质.鱼眼时长 > 0 || self.材质.位移 != self.材质.终移 || self.材质.按压.is_some()
    }
    fn 栏索引(&self, p: 点) -> Option<usize> {
        let band = self.栏格();
        // 图标在鱼眼中移动；用最近可见图标接住四像素间隙和图标下方留白。
        (0..self.栏参数().0 as usize).find(|&i| {
            let r = self.栏图标(i);
            p.x >= r.x - 2
                && p.x < r.右() as i32 + 2
                && p.y >= r.y.min(band.y)
                && p.y < band.下() as i32
        })
    }
    fn 中栏命中(&self, p: 点) -> bool {
        self.栏格().包含(p) || (0..self.栏参数().0 as usize).any(|i| self.栏图标(i).包含(p))
    }
    pub fn 底栏命中(&self, p: 点) -> bool {
        if self.材质.位移 >= 100 || (self.材质.最大 && !self.材质.展开) {
            return false;
        }
        self.中栏命中(p)
            || if self.材质.合并 {
                self.坞(self.状态.屏幕).包含(p)
            } else {
                self.胶囊().iter().any(|b| b.包含(p))
            }
    }
    pub fn 材质帧(&mut self, now: u32, p: 点, 外部: bool, 有移动: bool, 有按键: bool) {
        self.指针更新(p, now);
        let 最大 =
            外部 || (0..10).any(|i| self.内置存在[i] && !self.内置最小化[i] && self.内置最大化[i]);
        let s = self.状态.屏幕;
        let b = self.坞(s);
        let 持有 = self.有面板() || self.内置菜单.is_some() || self.壁纸选择器.已打开();
        let 边界 = p.y == s.高 as i32 - 1 && p.x >= 0 && p.x < s.宽 as i32;
        let 唤起 = 边界 && 有移动 && !有按键 && !持有 && !self.捕获指针() && !self.材质.展开;
        let 留住 =
            持有 || 边界 || self.中栏命中(p) || (p.x >= b.x && p.x < b.右() as i32 && p.y >= b.y);
        let slide = self.材质.下沉(now, 最大, 唤起, 留住);
        let mut dirty = false;
        if let Some(_) = self.材质.按压 {
            let m = &mut self.材质;
            let dt = now.wrapping_sub(m.按压时);
            let old = m.缩量;
            m.缩量 = if dt < 80 {
                插值(0, 4, 缓动(dt as f32 / 80., 曲线::标准))
            } else if dt < 300 {
                插值(4, 0, 缓动((dt - 80) as f32 / 220., 曲线::进入))
            } else {
                m.按压 = None;
                0
            };
            dirty |= old != m.缩量;
        }
        let (n, u, _, _, w) = self.栏参数();
        let zoom = self.材质.位移 == 0
            && (!最大 || self.材质.展开)
            && !持有
            && !self.捕获指针()
            && self.中栏命中(p);
        let x = if zoom {
            Some(p.x - self.栏中心())
        } else {
            None
        };
        dirty |= self.材质.鱼眼(now, x, n, u, w - 12 - (u + 4) * n);
        let hover = if zoom { self.栏索引(p) } else { None };
        if self.材质.悬停 != hover {
            self.材质.悬停 = hover;
            self.材质.停时 = now;
            dirty = true;
        }
        let hint = hover.is_some() && now.wrapping_sub(self.材质.停时) >= 550;
        dirty |= hint != self.材质.提示;
        self.材质.提示 = hint;
        if slide || dirty {
            self.状态.标立即区域脏();
            if slide {
                self.引擎.标记脏(self.栏区域());
            } else {
                // 包含变化前后的整条图标带、提示和阴影，不重画两侧面板和屏幕底部整行。
                let x = self.栏中心() - w / 2 - 56;
                self.引擎.标记脏(矩形::新(
                    x,
                    s.高.saturating_sub(164) as i32,
                    w as u32 + 112,
                    164,
                ));
            }
        }
        self.推进动效(now);
    }

    fn 动效中(&self, id: u8) -> bool {
        self.材质.动画.is_some_and(|a| a.码 == id)
    }
    fn 结束动效(&mut self) {
        if let Some(a) = self.材质.动画.take() {
            self.内置区域脏(a.现);
            self.内置区域脏(a.终);
            if a.码 < 10 {
                self.内置区域脏(self.内置框[a.码 as usize]);
            }
        }
    }
    fn 缩向栏(&self, k: usize, r: 矩形) -> 矩形 {
        let i = (0..self.栏应用数()).find(|&i| self.栏应用(i) == k);
        let b = if let Some(i) = i {
            self.栏图标(i)
        } else {
            矩形::新(
                self.状态.屏幕.宽 as i32 / 2 - 20,
                self.状态.屏幕.高 as i32 - 64,
                40,
                40,
            )
        };
        let w = r.宽 * b.宽 / r.宽.max(r.高).max(1);
        let h = r.高 * b.宽 / r.宽.max(r.高).max(1);
        矩形::新(
            b.x + (b.宽 - w) as i32 / 2,
            b.y + (b.高 - h) as i32 / 2,
            w.max(1),
            h.max(1),
        )
    }
    fn 取纹理(&mut self) -> Option<aura_runtime_2::动效纹理> {
        if !self.材质.尝试 {
            self.材质.尝试 = true;
            let s = self.状态.屏幕;
            self.材质.纹理 = aura_runtime_2::动效纹理::新(s.宽, s.高);
        }
        self.材质.纹理.take()
    }
    fn 启动动效(&mut self, id: u8, kind: 过渡种类, old: 矩形) {
        use 过渡种类::*;
        self.结束动效();
        let k = id as usize;
        let r = self.内置框[k];
        self.内置区域脏(old);
        self.内置区域脏(r);
        let s = self.状态.屏幕;
        if r.空() || r.宽 > s.宽 || r.高 > s.高 {
            return;
        }
        let (start, end) = match kind {
            打开 => (缩进(r, 89, 28), r),
            关闭 => (r, 缩进(r, 94, 16)),
            最小 => (r, self.缩向栏(k, r)),
            恢复 => (self.缩向栏(k, r), r),
            调整 => (old, r),
            _ => return,
        };
        if start == end {
            return;
        }
        let Some(mut tex) = self.取纹理() else {
            return;
        };
        // 只在状态改变时按最终客户区尺寸排版。中间帧不修改应用逻辑坐标。
        let clip = self.即时脏区;
        let src = 矩形::新(0, 0, r.宽, r.高);
        self.即时脏区 = src;
        self.内置框[k] = src;
        tex.目标().设裁剪(src);
        tex.目标().填矩形(src, self.状态.主题.菜单底());
        self.画内置(tex.目标(), id);
        self.内置框[k] = r;
        self.即时脏区 = clip;
        self.材质.纹理 = Some(tex);
        self.材质.已缓存 = false;
        清内置快照(id);
        self.材质.动画 = Some(动画 {
            码: id,
            种: kind,
            源: src,
            始: start,
            终: end,
            现: start,
            起: None,
            用时: 0,
            透明度: 0,
        });
    }
    fn 推进动效(&mut self, now: u32) {
        if let Some(mut a) = self.材质.动画 {
            let old = a.现;
            if a.推进(now) {
                self.材质.动画 = Some(a);
                self.内置区域脏(old);
                self.内置区域脏(a.现);
            } else {
                self.结束动效();
            }
        }
        let open = self.状态.开始菜单;
        if open != self.材质.弹层开 {
            self.材质.弹层开 = open;
            if open {
                self.材质.已缓存 = false;
            }
            let r = self.启动面(self.状态.屏幕);
            let (kind, start, end) = if open {
                (过渡种类::弹出, 缩进(r, 94, 20), r)
            } else {
                (过渡种类::收回, r, 缩进(r, 96, 6))
            };
            self.材质.弹层 = if self.材质.动画.is_none() {
                Some(动画 {
                    码: 255,
                    种: kind,
                    源: r,
                    始: start,
                    终: end,
                    现: start,
                    起: None,
                    用时: 0,
                    透明度: 0,
                })
            } else {
                None
            };
        }
        if let Some(mut a) = self.材质.弹层 {
            let cancel = self.材质.动画.is_some()
                || self.状态.电源菜单开
                || self.状态.磁贴悬停.is_some()
                || !self.状态.搜索词.为空();
            self.内置区域脏(外扩(a.源, 24));
            self.材质.弹层 = if !cancel && a.推进(now) {
                Some(a)
            } else {
                None
            };
        }
    }
    fn 准备弹层(&mut self) -> bool {
        use aura_graphics_engine_2::图形渲染::{光栅化区域, 底图};
        let Some(a) = self.材质.弹层 else {
            return false;
        };
        let open = self.状态.开始菜单;
        if open && !self.材质.已缓存 {
            let Some(mut tex) = self.取纹理() else {
                self.材质.弹层 = None;
                return false;
            };
            let r = a.源;
            tex.目标().设裁剪(r);
            let e = &mut self.引擎;
            光栅化区域(
                tex.目标(),
                &e.绘制,
                &e.树,
                &mut e.光栅,
                r,
                底图::纯色(self.状态.主题.菜单底()),
            );
            tex.目标().设裁剪(r);
            let old = self.即时脏区;
            self.即时脏区 = r;
            self.画应用图标(tex.目标());
            self.画启动搜索(tex.目标());
            self.即时脏区 = old;
            self.材质.纹理 = Some(tex);
            self.材质.已缓存 = true;
        }
        if !self.材质.已缓存 {
            self.材质.弹层 = None;
            return false;
        }
        if open {
            self.状态.开始菜单 = false;
            self.显示开始菜单(false);
            self.引擎.构建绘制列表();
        }
        open
    }
    fn 合成动效(&self, c: &mut dyn 画布) {
        let Some(a) = self.材质.动画 else {
            return;
        };
        let Some(tex) = &self.材质.纹理 else {
            return;
        };
        let (pixels, stride) = tex.数据();
        投射(
            c,
            pixels,
            stride,
            a,
            self.即时脏区,
            if a.种 == 过渡种类::调整 {
                10
            } else {
                18
            },
        );
    }
    fn 更新吸附(&mut self, p: 点) {
        let s = self.状态.屏幕;
        let (w, h) = (s.宽, s.高.saturating_sub(88));
        let snap = if p.y <= 5 {
            Some(矩形::新(0, 0, w, s.高))
        } else if w >= 960 && p.x <= 7 {
            Some(矩形::新(6, 6, w / 2 - 9, h.saturating_sub(12)))
        } else if w >= 960 && p.x >= w as i32 - 7 {
            Some(矩形::新(
                (w / 2) as i32 + 3,
                6,
                w - w / 2 - 9,
                h.saturating_sub(12),
            ))
        } else {
            None
        };
        if self.材质.吸附 != snap {
            if let Some(r) = self.材质.吸附 {
                self.内置区域脏(r);
            }
            self.材质.吸附 = snap;
            if let Some(r) = snap {
                self.内置区域脏(r);
            }
        }
    }
    fn 绘制吸附(&self, c: &mut dyn 画布) {
        if let Some(r) = self.材质.吸附 {
            let box_ = 内缩(r, 5);
            填圆角盒(c, box_, 22, 颜色::从ARGB(0x4691ECDD));
            描圆角盒(c, box_, 22, 颜色::从ARGB(0xFF008778), 3);
        }
    }
    fn 拖拽位置(&self, d: 拖拽态, p: 点) -> 点 {
        let r = self.状态.格(d.源);
        let s = self.状态.屏幕;
        点::新(
            (r.x + p.x - d.起点.x).clamp(0, s.宽.saturating_sub(r.宽) as i32),
            (r.y + p.y - d.起点.y).clamp(0, s.高.saturating_sub(r.高 + 88) as i32),
        )
    }
    fn 拖图盒(&self, d: 拖拽态, p: 点) -> 矩形 {
        let pos = self.拖拽位置(d, p);
        let n = self.状态.图标尺寸;
        矩形::新(
            pos.x + (self.状态.格(d.源).宽 - n) as i32 / 2,
            pos.y + 8,
            n,
            n,
        )
    }
    fn 放置文件(&mut self, d: 拖拽态, p: 点) {
        let s = &self.状态;
        let r = s.格(d.源);
        let want = self.拖拽位置(d, p);
        let xmax = s.屏幕.宽.saturating_sub(r.宽) as i32;
        let ymax = s.屏幕.高.saturating_sub(88 + r.高) as i32;
        let mut best = (i64::MAX, r.x, r.y);
        let mut consider = |x: i32, y: i32| {
            let x = x.clamp(0, xmax);
            let y = y.clamp(0, ymax);
            let dist = (x - want.x) as i64 * (x - want.x) as i64
                + (y - want.y) as i64 * (y - want.y) as i64;
            if (dist, x, y) >= best {
                return;
            }
            let rect = 矩形::新(x, y, r.宽, r.高);
            if !(0..s.图标数).any(|j| j != d.源 && s.格(j).相交(&rect).is_some()) {
                best = (dist, x, y);
            }
        };
        consider(want.x, want.y);
        for i in 0..s.图标数 {
            if i == d.源 {
                continue;
            }
            let q = s.格(i);
            consider(q.x - r.宽 as i32, want.y);
            consider(q.右() as i32, want.y);
            consider(want.x, q.y - r.高 as i32);
            consider(want.x, q.下() as i32);
        }
        for dx in (0..=xmax).step_by(r.宽 as usize) {
            for y in (0..=ymax).step_by(r.高 as usize) {
                consider(xmax - dx, y);
            }
        }
        self.状态.自定位置[d.源] = Some(点::新(best.1, best.2));
        self.状态.标脏();
    }
}
fn 投射(c: &mut dyn 画布, pixels: &[u32], stride: usize, a: 动画, clip: 矩形, radius: i32) {
    let d = a.现;
    let s = a.源;
    let Some(r) = d.相交(&clip) else {
        return;
    };
    if a.透明度 == 0
        || s.空()
        || d.空()
        || s.x < 0
        || s.y < 0
        || s.右() as usize > stride
        || s.下() as usize * stride > pixels.len()
    {
        return;
    }
    let rad = (radius * d.宽 as i32 / s.宽 as i32)
        .min(d.高 as i32 / 2)
        .min(d.宽 as i32 / 2);
    let mut row = [0u32; 512];
    let step = ((s.宽 as u64) << 16) / d.宽 as u64;
    for y in r.y..r.下() as i32 {
        let mut l = r.x;
        let mut end = r.右() as i32;
        if y < d.y + rad || y >= d.下() as i32 - rad {
            while l < end && !圆角内点(l, y, d, rad) {
                l += 1;
            }
            while l < end && !圆角内点(end - 1, y, d, rad) {
                end -= 1;
            }
        }
        let sy = s.y as usize + (y - d.y) as usize * s.高 as usize / d.高 as usize;
        let src = &pixels[sy * stride + s.x as usize..][..s.宽 as usize];
        if d.宽 == s.宽 && l < end {
            c.合成行(
                l,
                y,
                &src[(l - d.x) as usize..(end - d.x) as usize],
                a.透明度,
            );
            continue;
        }
        let mut u = (l - d.x) as u64 * step;
        while l < end {
            let len = ((end - l) as usize).min(row.len());
            for pixel in &mut row[..len] {
                *pixel = src[(u >> 16) as usize];
                u += step;
            }
            c.合成行(l, y, &row[..len], a.透明度);
            l += len as i32;
        }
    }
}
