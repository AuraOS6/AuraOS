include!("动效.rs");
// AuraOS Material 版。底栏的绘制与命中复用同一帧的几何，所有尺寸以客户区像素计。
const 栏容量: usize = 布局::任务栏图标最多 + 运行窗口最多;
impl 桌面 {
    fn 栏区域(&self) -> 矩形 {
        let s = self.状态.屏幕;
        矩形::新(0, s.高.saturating_sub(168) as i32, s.宽, 168)
    }
    pub fn 有面板(&self) -> bool {
        let s = &self.状态;
        self.原.概览
            || s.开始菜单
            || s.日历开
            || s.通知开
            || s.控制中心开
            || s.音量菜单开
            || s.wifi菜单开
            || self.托盘收纳开
            || s.右键菜单.is_some()
    }
    fn 画胶囊(&self, c: &mut dyn 画布) {
        let t = self.状态.主题;
        let b = self.坞(self.状态.屏幕);
        for r in if self.材质.合并 {
            [b, 矩形::零(), 矩形::零()]
        } else {
            self.胶囊()
        } {
            if r.宽 == 0 || !self.脏区触及(外扩(r, 5)) {
                continue;
            }
            let mut shadow = 外扩(r, 2);
            shadow.y += 2;
            填圆角盒抗锯齿(c, shadow, 36, 颜色::从ARGB(0x23002625));
            填圆角盒抗锯齿(c, r, 34, t.任务栏());
        }
        let a = 布局::开始按钮(b);
        填圆角盒抗锯齿(
            c,
            a,
            27,
            颜色::从ARGB(if self.悬停开始按钮 || self.状态.开始菜单 {
                0xFF004F4A
            } else {
                0xFF006A65
            }),
        );
        原图(c, 内缩(a, 9), 13, 0);
        if b.宽 < 800 {
            return;
        }
        let s = 布局::搜索按钮(b);
        if self.悬停搜索按钮 {
            填圆角盒抗锯齿(c, s, 24, t.悬停());
        }
        let x = s.x + 12;
        let y = s.y + 15;
        描圆角盒(c, 矩形::新(x, y, 13, 13), 6, t.文字(), 2);
        for i in 0..7 {
            c.填矩形(矩形::新(x + 10 + i, y + 10 + i, 3, 3), t.文字());
        }
        c.文本(点::新(x + 28, y + 1), "搜索", t.文字(), 16);
    }
    fn 画应用栏(&self, c: &mut dyn 画布) {
        let num = self.任务栏项目数();
        let t = self.状态.主题;
        let b = self.坞(self.状态.屏幕);
        for i in 0..num + self.状态.运行窗口数 {
            let r = self.栏图标(i);
            if !self.脏区触及(外扩(r, 8)) {
                continue;
            }
            let code = if i < self.栏应用数() {
                Some(self.栏应用(i))
            } else {
                None
            };
            let name = if i >= num {
                self.状态.运行窗口[i - num].标题.取()
            } else if let Some(k) = code {
                原版名[k]
            } else {
                self.任务栏附加[i - self.栏应用数()].取()
            };
            if self.材质.提示 && self.材质.悬停 == Some(i) {
                let title = name.strip_prefix("Aura").unwrap_or(name);
                let width = c.文本度量(title, 16) + 24;
                let tip = 矩形::新(r.x + (r.宽 as i32 - width as i32) / 2, r.y - 40, width, 32);
                填圆角盒抗锯齿(c, tip, 12, t.文字());
                c.文本(点::新(tip.x + 12, tip.y + 8), title, t.菜单底(), 16);
            }
            let open = if i >= num {
                true
            } else {
                code.is_some_and(|k| self.内置存在[k])
            };
            let active = if i >= num {
                self.状态.运行窗口[i - num].聚焦
            } else {
                code.is_some_and(|k| self.内置 == Some(k as u8) && !self.内置最小化[k])
            };
            let icon = if self.材质.按压 == Some(i) {
                内缩(r, self.材质.缩量.min(r.宽 as i32 / 4) as _)
            } else {
                r
            };
            原图(c, icon, code.unwrap_or(14), self.状态.时刻.日 as u32);
            if open {
                let w = if active { 18 } else { 6 };
                填圆角盒抗锯齿(
                    c,
                    矩形::新(r.x + (r.宽 as i32 - w) / 2, b.y + 61, w as u32, 4),
                    2,
                    if active { 强调色() } else { t.次要文字() },
                );
            }
        }
    }
    fn 画时计(&self, c: &mut dyn 画布) {
        if !self.脏区触及(矩形::新(22, 22, 352, 188)) {
            return;
        }
        const 刻度: [(i32, i32); 60] = [
            (0, -1000),
            (105, -995),
            (208, -978),
            (309, -951),
            (407, -914),
            (500, -866),
            (588, -809),
            (669, -743),
            (743, -669),
            (809, -588),
            (866, -500),
            (914, -407),
            (951, -309),
            (978, -208),
            (995, -105),
            (1000, 0),
            (995, 105),
            (978, 208),
            (951, 309),
            (914, 407),
            (866, 500),
            (809, 588),
            (743, 669),
            (669, 743),
            (588, 809),
            (500, 866),
            (407, 914),
            (309, 951),
            (208, 978),
            (105, 995),
            (0, 1000),
            (-105, 995),
            (-208, 978),
            (-309, 951),
            (-407, 914),
            (-500, 866),
            (-588, 809),
            (-669, 743),
            (-743, 669),
            (-809, 588),
            (-866, 500),
            (-914, 407),
            (-951, 309),
            (-978, 208),
            (-995, 105),
            (-1000, 0),
            (-995, -105),
            (-978, -208),
            (-951, -309),
            (-914, -407),
            (-866, -500),
            (-809, -588),
            (-743, -669),
            (-669, -743),
            (-588, -809),
            (-500, -866),
            (-407, -914),
            (-309, -951),
            (-208, -978),
            (-105, -995),
        ];
        let t = self.状态.时刻;
        let 墨 = 颜色::从ARGB(0xFF005D59);
        let 面 = 颜色::从ARGB(0xFFFFFAE9);
        let dot = |c: &mut dyn 画布, x: i32, y: i32, r: i32, col: 颜色| {
            填圆角盒抗锯齿(
                c,
                矩形::新(x - r, y - r, (r * 2) as u32, (r * 2) as u32),
                r as u32,
                col,
            )
        };
        let (x, y) = (124, 116);
        dot(c, x, y, 76, 面);
        for i in (0..60).step_by(5) {
            let (dx, dy) = 刻度[i];
            dot(c, x + dx * 57 / 1000, y + dy * 57 / 1000, 24, 面);
        }
        for i in (0..60).step_by(5) {
            let (dx, dy) = 刻度[i];
            dot(
                c,
                x + dx * 64 / 1000,
                y + dy * 64 / 1000,
                if i % 15 == 0 { 3 } else { 2 },
                墨,
            );
        }
        for (idx, len, r) in [
            ((t.时 as usize % 12) * 5 + t.分 as usize / 12, 36, 7),
            (t.分 as usize % 60, 55, 4),
        ] {
            let (dx, dy) = 刻度[idx];
            for j in 0..=len {
                dot(c, x + dx * j / 1000, y + dy * j / 1000, r, 墨);
            }
        }
        dot(c, x, y, 4, 颜色::从ARGB(0xFFFFAB6D));
        let (dx, dy) = 刻度[t.秒 as usize % 60];
        dot(
            c,
            x + dx * 63 / 1000,
            y + dy * 63 / 1000,
            5,
            颜色::从ARGB(0xFFEE6036),
        );
        if t.月 > 0 && t.年 > 0 {
            let (first, _) = 月历(t.年 as u32, t.月 as u32);
            let 星期 = [
                "星期一",
                "星期二",
                "星期三",
                "星期四",
                "星期五",
                "星期六",
                "星期日",
            ];
            let week = 星期[((first + t.日 as u32 + 6) % 7) as usize];
            let date = 日期文本(&t);
            let mut label: 文本<24> = 文本::空();
            if let Some(s) = date.取().get(5..10) {
                label.设(&s[..2]);
                let _ = label.追加_str("月");
                let _ = label.追加_str(&s[3..]);
                let _ = label.追加_str("日");
            }
            let color = 颜色::从ARGB(if self.壁纸当前路径.取().ends_with("#2") {
                0xfff8f9ff
            } else {
                0xFF113A39
            });
            c.文本加粗(点::新(226, 78), label.取(), color, 32);
            c.文本(点::新(226, 124), week, color, 16);
        }
    }
}
