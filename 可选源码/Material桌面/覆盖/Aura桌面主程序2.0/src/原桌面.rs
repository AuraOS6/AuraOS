include!("原版参数.rs");
const 原图库: &[u8] = include_bytes!("原版图标.bin");
fn 图源(k: usize, w: u32) -> (&'static [u8], u32) {
    let mut base = 0;
    for n in [24u32, 26, 48, 52, 78, 96] {
        let stride = (n * n * 4) as usize;
        if w == n || n == 96 {
            let pos = base + k * stride;
            return (&原图库[pos..pos + stride], n);
        }
        base += 21 * stride;
    }
    unreachable!()
}
fn 原图(c: &mut dyn 画布, r: 矩形, k: usize, day: u32) {
    let (src, n) = 图源(k, r.宽);
    c.图标(r, src, n, n);
    if k == 6 && day > 0 && r.宽 >= 24 {
        let mut d = 文本::<8>::空();
        追加数(&mut d, day);
        let n = if r.宽 < 42 {
            13
        } else if r.宽 > 60 {
            22
        } else {
            16
        };
        let w = c.文本度量(d.取(), n);
        c.文本加粗(
            点::新(
                r.x + (r.宽 as i32 - w as i32) / 2,
                r.y + (r.高 * 28 / 48) as i32 - if n == 22 { 12 } else { 8 },
            ),
            d.取(),
            颜色::从ARGB(0xffb93628),
            n,
        );
    }
}
fn 符号(c: &mut dyn 画布, r: 矩形, k: usize, col: 颜色) {
    let (src, _) = 图源(k, 24);
    let mut buf = [0u8; 24 * 24 * 4];
    let rgb = col.到ARGB().to_le_bytes();
    for y in 0..24 {
        for x in 0..24 {
            let n = 4 * (y * 24 + x);
            buf[n..n + 3].copy_from_slice(&rgb[..3]);
            buf[n + 3] = src[n + 3];
        }
    }
    c.图标(
        矩形::新(
            r.x + (r.宽 as i32 - 24) / 2,
            r.y + (r.高 as i32 - 24) / 2,
            24,
            24,
        ),
        &buf,
        24,
        24,
    );
}
fn 入口路径(name: &str) -> Option<&'static str> {
    match name {
        "主文件夹" => Some("/usr/root"),
        "下载" => Some("/usr/root/xz"),
        "回收站" => Some(文件回收路径),
        _ => None,
    }
}
fn 窗钮(b: 矩形, i: usize) -> 矩形 {
    矩形::新(b.右() as i32 - 124 + i as i32 * 40, b.y + 4, 36, 36)
}
fn 原格(b: 矩形, i: usize) -> 矩形 {
    let w = (b.宽 - 32) / 5;
    let h = b.高.saturating_sub(250) / 2;
    矩形::新(
        b.x + 16 + (i % 5) as i32 * w as i32,
        b.y + 98 + (i / 5) as i32 * h as i32,
        w,
        h,
    )
}
fn 区钮(b: 矩形, i: usize) -> 矩形 {
    矩形::新(b.x + 90 + i as i32 * 48, b.下() as i32 - 53, 42, 34)
}
fn 居中(c: &mut dyn 画布, r: 矩形, s: &str, col: 颜色, n: u16) {
    let w = c.文本度量(s, n) as i32;
    let h = if n >= 28 {
        34
    } else if n >= 20 {
        24
    } else {
        16
    };
    c.文本(
        点::新(r.x + (r.宽 as i32 - w) / 2, r.y + (r.高 as i32 - h) / 2),
        s,
        col,
        n,
    );
}
fn 画钮(c: &mut dyn 画布, r: 矩形, s: &str, on: bool, t: crate::状态::主题) {
    填圆角盒抗锯齿(c, r, r.高 / 2, if on { 强调色() } else { t.按钮() });
    居中(
        c,
        r,
        s,
        if on {
            颜色::从ARGB(0xffffffff)
        } else {
            t.文字()
        },
        15,
    );
}
const 颜料: [u32; 7] = [
    0xff173639, 0xff00796b, 0xff3869df, 0xff8e50bb, 0xffe54461, 0xffffad26, 0xffffffff,
];
struct 原版状态 {
    概览: bool,
    缩略: Option<aura_runtime_2::动效纹理>,
    大图: Option<aura_runtime_2::动效纹理>,
    已解码: Option<usize>,
    原尺寸: (u32, u32),
    待文件: 文本<192>,
    中文: bool,
    音: 文本<32>,
    页: usize,
    鼠: 点,
    固定: [bool; 10],
    区: [usize; 10],
    当前: usize,
    收起: [bool; 10],
    待开: Option<&'static str>,
    待目录: 文本<192>,
    路径: 文本<192>,
    命令: 文本<144>,
    输出: [文本<176>; 18],
    上次: 文本<144>,
    年: u32,
    月: u32,
    日: u32,
    日程: [(u32, 文本<96>); 32],
    现在: u32,
    起表: Option<u32>,
    累积: u32,
    倒计时: bool,
    时长: u32,
    色: usize,
    画数: usize,
    落笔: bool,
    笔迹: [(u16, u16, u8); 2048],
    图片: Option<usize>,
}
impl 原版状态 {
    fn 新() -> Self {
        let mut 固定 = [false; 10];
        for k in 原版固定 {
            固定[k] = true;
        }
        Self {
            概览: false,
            缩略: None,
            大图: None,
            已解码: None,
            原尺寸: (0, 0),
            待文件: 文本::空(),
            中文: false,
            音: 文本::空(),
            页: 0,
            鼠: 点::新(0, 0),
            固定,
            区: [0; 10],
            当前: 0,
            收起: [false; 10],
            待开: None,
            待目录: 文本::空(),
            路径: 文本::空(),
            命令: 文本::空(),
            输出: [文本::空(); 18],
            上次: 文本::空(),
            年: 0,
            月: 0,
            日: 0,
            日程: [(0, 文本::空()); 32],
            现在: 0,
            起表: None,
            累积: 0,
            倒计时: true,
            时长: 1500000,
            色: 0,
            画数: 0,
            落笔: false,
            笔迹: [(0, 0, 0); 2048],
            图片: None,
        }
    }
    fn 计时(&self) -> u32 {
        self.累积
            .saturating_add(self.起表.map_or(0, |n| self.现在.wrapping_sub(n)))
    }
    fn 日期(&self) -> u32 {
        self.年 * 10000 + self.月 * 100 + self.日
    }
    fn 日程位(&self) -> Option<usize> {
        self.日程
            .iter()
            .position(|a| a.0 == self.日期())
            .or_else(|| self.日程.iter().position(|a| a.1.取().is_empty()))
    }
    fn 输出行(&mut self, line: &str) {
        self.输出.rotate_left(1);
        self.输出[17] = 文本::空();
        for ch in line.chars().take(88) {
            self.输出[17].追加(ch);
        }
    }
}
impl 桌面 {
    fn 原栏(&self) -> impl Iterator<Item = usize> + '_ {
        原版固定
            .into_iter()
            .chain([7, 9, 0])
            .filter(|&k| self.原.固定[k])
            .chain(
                原版顺序
                    .into_iter()
                    .filter(|&k| !self.原.固定[k] && self.内置存在[k]),
            )
    }
    fn 栏应用数(&self) -> usize {
        self.原栏().count()
    }
    fn 栏应用(&self, i: usize) -> usize {
        self.原栏().nth(i).unwrap_or(1)
    }
    fn 筛选应用(&self, i: usize) -> Option<usize> {
        let q = self.状态.搜索词.取().trim();
        原版顺序
            .into_iter()
            .filter(|&k| {
                let alias = [
                    "xtjs", "wj", "sz", "jsq", "jsb", "zd", "rl", "sz", "tp", "hb",
                ][k];
                q.is_empty()
                    || 原版名[k].contains(q)
                    || alias.starts_with(q)
                    || 原版搜索[k]
                        .as_bytes()
                        .windows(q.len())
                        .any(|a| a.eq_ignore_ascii_case(q.as_bytes()))
            })
            .nth(i)
    }
    fn 原启动器(&self, c: &mut dyn 画布) {
        let b = self.启动面(self.状态.屏幕);
        let t = self.状态.主题;
        填圆角盒抗锯齿(c, b, 28, t.菜单底().不透明(255));
        let r = 布局::搜索框(b);
        填圆角盒抗锯齿(c, r, 24, t.按钮());
        符号(c, 矩形::新(r.x + 6, r.y, 40, 48), 20, t.次要文字());
        let q = self.状态.搜索词.取();
        let mut shown = 文本::<128>::空();
        for ch in q.chars().take(((r.宽 - 62) / 16) as usize) {
            shown.追加(ch);
        }
        c.文本(
            点::新(r.x + 50, r.y + 16),
            if q.is_empty() {
                "搜索应用或输入算式"
            } else {
                shown.取()
            },
            if q.is_empty() {
                t.次要文字()
            } else {
                t.文字()
            },
            16,
        );
        if self.状态.搜索中 {
            c.填矩形(
                矩形::新(
                    r.x + 48 + c.文本度量(shown.取(), 16) as i32,
                    r.y + 14,
                    2,
                    20,
                ),
                强调色(),
            );
        }
        c.文本加粗(
            点::新(b.x + 28, b.y + 78),
            if q.is_empty() {
                "所有应用"
            } else {
                "搜索结果"
            },
            t.文字(),
            15,
        );
        for i in 0..10 {
            let Some(k) = self.筛选应用(i) else {
                if i == 0 && aura_calculator_2::计算器::试算(q).is_none() {
                    居中(c, b, "未找到应用", t.次要文字(), 16);
                }
                break;
            };
            let r = 原格(b, i);
            let n = 52.min(r.高.saturating_sub(32));
            if r.包含(self.原.鼠) {
                填圆角盒抗锯齿(c, 内缩(r, 3), 18, t.悬停());
            }
            let top = r.y + (r.高 as i32 - n as i32 - 24) / 2;
            原图(
                c,
                矩形::新(r.x + (r.宽 as i32 - n as i32) / 2, top, n, n),
                k,
                self.状态.时刻.日 as u32,
            );
            居中(
                c,
                矩形::新(r.x, top + n as i32 + 6, r.宽, 20),
                原版名[k],
                t.文字(),
                15,
            );
        }
        let res = aura_calculator_2::计算器::试算(q);
        c.文本加粗(
            点::新(b.x + 28, b.下() as i32 - 152),
            if res.is_some() {
                "计算结果"
            } else {
                "常用位置"
            },
            t.文字(),
            15,
        );
        for i in 0..3 {
            let r = 快捷格(b, i);
            if let Some(v) = res {
                if i == 0 {
                    画钮(c, r, v.取(), true, t);
                }
                continue;
            }
            填圆角盒抗锯齿(c, r, 14, t.按钮());
            原图(c, 矩形::新(r.x + 12, r.y + 11, 24, 24), [15, 14, 11][i], 0);
            c.文本(
                点::新(r.x + 48, r.y + 15),
                ["桌面", "文档", "下载"][i],
                t.文字(),
                15,
            );
        }
        画钮(c, 总览钮(b), "窗口概览", false, t);
        c.文本(
            点::新(b.x + 28, b.下() as i32 - 44),
            "工作区",
            t.次要文字(),
            15,
        );
        for i in 0..3 {
            画钮(c, 区钮(b, i), ["1", "2", "3"][i], self.原.当前 == i, t);
        }
        画钮(
            c,
            输入钮(b),
            if self.原.中文 {
                "中文拼音"
            } else {
                "英文输入"
            },
            self.原.中文,
            t,
        );
        let power = 布局::电源按钮(b);
        画钮(c, power, "电源", false, t);
        if self.状态.电源菜单开 {
            let r = 布局::电源菜单(b);
            填圆角盒抗锯齿(c, r, 18, t.菜单底().不透明(255));
            for i in 0..布局::电源项数 {
                居中(c, 布局::电源项(b, i), 电源项名[i], t.文字(), 15);
            }
        }
    }
    fn 切区(&mut self, d: usize) {
        if self.原.当前 == d {
            return;
        }
        self.结束动效();
        self.内置 = None;
        for &code in &self.内置栈[..self.内置数] {
            let k = code as usize;
            if self.原.区[k] == self.原.当前 {
                self.原.收起[k] = self.内置最小化[k];
            }
            self.内置最小化[k] = self.原.区[k] != d || self.原.收起[k];
            if !self.内置最小化[k] {
                self.内置 = Some(code);
            }
        }
        self.原.当前 = d;
        self.状态.标脏();
    }
    fn 弹操作(&mut self, p: 点, 类: u8, k: usize) {
        self.内置菜单 = Some(内置菜单 {
            x: p.x,
            y: p.y,
            类,
            目标: k,
        });
        self.状态.标脏();
    }
    fn 转目录(&mut self, host: &mut dyn 宿主) {
        let mut path = self.原.待目录;
        self.原.待目录 = 文本::空();
        if let Some(p) = self.原.待开.take() {
            path.设(p);
        }
        if path.取().is_empty() {
            path.设("/usr/root");
        }
        self.内置路径 = path;
        self.内置搜索中 = false;
        self.内置搜索词 = 文本::空();
        self.内置选中 = None;
        self.内置文件滚动 = 0;
        self.刷新内置文件(host);
        self.内置重绘(1);
    }
    fn 排列窗口(&mut self, k: usize, mode: usize) {
        let b = self.内置框[k];
        let s = self.状态.屏幕;
        let rest = self.内置最大化[k] || self.材质.贴边[k];
        if !rest {
            self.内置还原框[k] = b;
        }
        self.内置最大化[k] = mode == 1 && !rest;
        self.材质.贴边[k] = mode >= 2;
        self.内置框[k] = if mode >= 2 {
            矩形::新(
                if mode == 2 { 0 } else { (s.宽 / 2) as i32 },
                0,
                s.宽 / 2,
                s.高.saturating_sub(90),
            )
        } else if rest {
            self.内置还原框[k]
        } else {
            矩形::新(0, 0, s.宽, s.高)
        };
        self.内置拖动 = 0;
        self.启动动效(k as u8, 过渡种类::调整, b);
        self.内置重绘(k as u8);
    }
    fn 指针更新(&mut self, p: 点, now: u32) {
        let old = self.原.鼠;
        self.原.鼠 = p;
        let last = self.原.现在;
        self.原.现在 = now;
        if last / 1000 != now / 1000 {
            if self.原.倒计时 && self.原.起表.is_some() && self.原.计时() >= self.原.时长
            {
                self.原.起表 = None;
                self.原.累积 = self.原.时长;
                self.推通知("倒计时结束");
            }
            if self.内置存在[7] && !self.内置最小化[7] {
                self.内置重绘(7);
            }
        }
        if old == p {
            return;
        }
        if self.状态.开始菜单 {
            let b = self.启动面(self.状态.屏幕);
            for i in 0..10 {
                let r = 原格(b, i);
                if r.包含(old) != r.包含(p) {
                    self.内置区域脏(r);
                }
            }
        } else if let Some(k) = self.内置 {
            let b = self.内置框[k as usize];
            for i in 0..3 {
                let r = 窗钮(b, i);
                if r.包含(old) != r.包含(p) {
                    self.内置区域脏(r);
                }
            }
        }
    }
    fn 今天(&mut self) {
        let t = self.状态.时刻;
        self.原.年 = (t.年 as u32).max(1);
        self.原.月 = (t.月 as u32).clamp(1, 12);
        self.原.日 = (t.日 as u32).max(1);
    }
    fn 扩展键(&mut self, h: &mut dyn 宿主, k: u8, key: u32) -> bool {
        if key == 27 && k != 8 {
            return false;
        }
        match k {
            5 => match key {
                8 => {
                    self.原.命令.退格();
                }
                10 | 13 => self.执行命令(h),
                9 => self.原.命令 = self.原.上次,
                _ => {
                    if let Some(ch) = char::from_u32(key) {
                        if !ch.is_control() {
                            self.原.命令.追加(ch);
                        }
                    }
                }
            },
            6 => {
                if let Some(i) = self.原.日程位() {
                    self.原.日程[i].0 = self.原.日期();
                    if key == 8 {
                        self.原.日程[i].1.退格();
                    } else if let Some(ch) = char::from_u32(key) {
                        if !ch.is_control() {
                            self.原.日程[i].1.追加(ch);
                        }
                    }
                }
            }
            7 if key == 32 => self.切表(),
            8 if key == 27 => self.原.图片 = None,
            9 if key == 8 || key == 26 => self.撤笔(),
            _ => return false,
        }
        self.内置重绘(k);
        true
    }
    fn 执行命令(&mut self, h: &mut dyn 宿主) {
        let a = &mut self.原;
        let input = a.命令;
        a.命令 = 文本::空();
        a.上次 = input;
        let line = input.取().trim();
        if line.is_empty() {
            return;
        }
        let mut echo = 文本::<176>::空();
        echo.设("$ ");
        echo.追加_str(line);
        a.输出行(echo.取());
        let (cmd, arg) = line.split_once(' ').unwrap_or((line, ""));
        let arg = arg.trim();
        let mut p = a.路径;
        if arg.starts_with('/') {
            p.设("/");
        }
        for part in arg.split('/') {
            match part {
                "" | "." => {}
                ".." => {
                    let parent = p;
                    let up = parent.取().rsplit_once('/').map_or("", |v| v.0);
                    p.设(if up.is_empty() { "/" } else { up });
                }
                "~" => {
                    p.设("/usr/root");
                }
                _ => {
                    if p.取() != "/" {
                        p.追加('/');
                    }
                    if !p.追加_str(part) {
                        a.输出行("路径太长");
                        return;
                    }
                }
            }
        }
        match cmd {
            "help" => {
                a.输出行("pwd   ls   cd   cat   mkdir   touch   echo   date   clear");
                a.输出行("Tab 调出上条命令");
            }
            "pwd" => {
                let d = a.路径;
                a.输出行(d.取());
            }
            "ls" => h.枚举目录(p.取(), &mut |name, isdir| {
                let mut n = 文本::<176>::空();
                n.设(name);
                if isdir {
                    n.追加('/');
                }
                a.输出行(n.取());
            }),
            "cd" => {
                if arg.is_empty() {
                    p.设("/usr/root");
                }
                let (dir, item) = p.取().rsplit_once('/').unwrap_or(("/", ""));
                let mut ok = p.取() == "/";
                h.枚举目录(
                    if dir.is_empty() { "/" } else { dir },
                    &mut |name, isdir| {
                        if isdir && name == item {
                            ok = true;
                        }
                    },
                );
                if ok {
                    a.路径 = p;
                } else {
                    a.输出行("目录不存在");
                }
            }
            "cat" => {
                let mut b = [0u8; 1500];
                let n = h.读文件范围(p.取(), 0, &mut b).min(b.len());
                if n == 0 {
                    a.输出行("没有可读取的内容");
                } else if let Ok(s) = core::str::from_utf8(&b[..n]) {
                    for l in s.lines() {
                        a.输出行(l);
                    }
                } else {
                    a.输出行("仅支持 UTF-8 文本");
                }
            }
            "mkdir" | "touch" if !arg.is_empty() => {
                let ok = if cmd == "mkdir" {
                    h.建目录(p.取())
                } else {
                    h.新建文件(p.取())
                };
                if !ok {
                    a.输出行("创建失败");
                }
            }
            "date" => {
                let t = self.状态.时刻;
                a.输出行(日期文本(&t).取());
                a.输出行(时分文本(&t).取());
            }
            "echo" => a.输出行(arg),
            "clear" => a.输出 = [文本::空(); 18],
            _ => a.输出行("输入 help 查看 AuraOS 内置命令"),
        }
    }
    fn 切表(&mut self) {
        let a = &mut self.原;
        if a.起表.is_some() {
            a.累积 = a.计时();
            a.起表 = None;
        } else {
            if a.倒计时 && a.累积 >= a.时长 {
                a.累积 = 0;
            }
            a.起表 = Some(a.现在);
        }
    }
    fn 撤笔(&mut self) {
        let a = &mut self.原;
        while a.画数 > 0 {
            a.画数 -= 1;
            if a.笔迹[a.画数].2 & 128 != 0 {
                break;
            }
        }
    }
    fn 画一笔(&mut self, p: 点, first: bool) {
        let r = 纸(self.内置框[9]);
        let a = &mut self.原;
        if !r.包含(p) || a.画数 >= a.笔迹.len() {
            a.落笔 = false;
            return;
        }
        a.落笔 = true;
        let x = ((p.x - r.x) as u32 * 65535 / r.宽.max(1)) as u16;
        let y = ((p.y - r.y) as u32 * 65535 / r.高.max(1)) as u16;
        a.笔迹[a.画数] = (x, y, a.色 as u8 | if first { 128 } else { 0 });
        a.画数 += 1;
        self.内置重绘(9);
    }
    fn 扩展按下(&mut self, h: &mut dyn 宿主, k: usize, b: 矩形, p: 点) {
        let a = &mut self.原;
        match k {
            6 => {
                for i in 0..3 {
                    if 月钮(b, i).包含(p) {
                        if i == 1 {
                            self.今天();
                            return;
                        }
                        let n = (a.年 * 12 + a.月 - 1 + if i == 0 { 0 } else { 2 })
                            .saturating_sub(1)
                            .clamp(12, 119999);
                        a.年 = n / 12;
                        a.月 = n % 12 + 1;
                        a.日 = a.日.min(月历(a.年, a.月).1);
                        return;
                    }
                }
                let (off, n) = 月历(a.年, a.月);
                for d in 1..=n {
                    if 日格(b, d - 1 + off + 7).包含(p) {
                        a.日 = d;
                    }
                }
            }
            7 => {
                for i in 0..6 {
                    if 表钮(b, i).包含(p) {
                        match i {
                            0 | 1 => {
                                a.倒计时 = i == 1;
                                a.起表 = None;
                                a.累积 = 0;
                            }
                            2 => self.切表(),
                            3 => {
                                a.起表 = None;
                                a.累积 = 0;
                            }
                            4 if a.倒计时 => a.时长 = a.时长.saturating_sub(60000).max(60000),
                            5 if a.倒计时 => a.时长 = (a.时长 + 60000).min(359940000),
                            _ => {}
                        }
                        return;
                    }
                }
            }
            8 => {
                if let Some(i) = a.图片 {
                    if 相钮(b, 0).包含(p) {
                        a.图片 = None;
                    }
                    if 相钮(b, 1).包含(p) {
                        self.应用内置壁纸(h, i);
                    }
                } else {
                    for i in 0..self.壁纸路径数.min(6) {
                        if 图格(b, i).包含(p) {
                            a.图片 = Some(i);
                            self.读取原图(i);
                            return;
                        }
                    }
                }
            }
            9 => {
                for i in 0..9 {
                    if 色钮(b, i).包含(p) {
                        match i {
                            7 => self.撤笔(),
                            8 => a.画数 = 0,
                            _ => a.色 = i,
                        }
                        return;
                    }
                }
                self.画一笔(p, true);
            }
            _ => {}
        }
    }
    fn 扩展绘制(&self, c: &mut dyn 画布, k: usize, b: 矩形) {
        let a = &self.原;
        let t = self.状态.主题;
        let fg = t.文字();
        let sub = t.次要文字();
        let bottom = b.下() as i32;
        match k {
            5 => {
                let r = 矩形::新(b.x + 12, b.y + 48, b.宽 - 24, b.高 - 62);
                填圆角盒抗锯齿(c, r, 18, 颜色::从ARGB(0xff14252a));
                let x = r.x + 16;
                let mint = 颜色::从ARGB(0xff90f3cd);
                let light = 颜色::从ARGB(0xffedf8f6);
                let n = ((r.高 - 74) / 20).min(18) as usize;
                c.文本(
                    点::新(x, r.y + 14),
                    "AuraOS     输入 help 查看命令",
                    mint,
                    15,
                );
                for (i, row) in a.输出[18 - n..].iter().enumerate() {
                    行文(
                        c,
                        x,
                        bottom - 56 - ((n - i) as i32) * 20,
                        r.宽 - 32,
                        row.取(),
                        light,
                    );
                }
                let mut text = 文本::<352>::空();
                text.设(a.路径.取());
                text.追加_str(" $ ");
                text.追加_str(a.命令.取());
                let mut q = text.取();
                while c.文本度量(q, 15) > r.宽 - 42 {
                    q = &q[q.chars().next().unwrap().len_utf8()..];
                }
                c.文本(点::新(x, bottom - 48), q, mint, 15);
                c.填矩形(
                    矩形::新(x + c.文本度量(q, 15) as i32 + 2, bottom - 49, 2, 18),
                    mint,
                );
            }
            6 => {
                let mut title = 文本::<32>::空();
                追加数(&mut title, a.年);
                title.追加_str(" 年 ");
                追加数(&mut title, a.月);
                title.追加_str(" 月");
                c.文本加粗(点::新(b.x + 22, b.y + 57), title.取(), fg, 22);
                for i in 0..3 {
                    画钮(c, 月钮(b, i), ["‹", "今天", "›"][i], false, t);
                }
                for i in 0..7 {
                    居中(
                        c,
                        日格(b, i),
                        ["一", "二", "三", "四", "五", "六", "日"][i as usize],
                        sub,
                        15,
                    );
                }
                let (off, n) = 月历(a.年, a.月);
                for d in 1..=n {
                    let r = 日格(b, d - 1 + off + 7);
                    let mut num = 文本::<8>::空();
                    追加数(&mut num, d);
                    if a.日 == d {
                        填圆角盒抗锯齿(c, 内缩(r, 1), r.高 / 2, 强调色());
                    }
                    居中(
                        c,
                        r,
                        num.取(),
                        if d == a.日 {
                            颜色::从ARGB(0xffffffff)
                        } else {
                            fg
                        },
                        15,
                    );
                    if a.日程
                        .iter()
                        .any(|(id, v)| *id == a.年 * 10000 + a.月 * 100 + d && !v.取().is_empty())
                    {
                        c.填矩形(
                            矩形::新(r.x + r.宽 as i32 / 2 - 2, r.下() as i32 - 6, 4, 3),
                            if d == a.日 {
                                颜色::从ARGB(0xffffffff)
                            } else {
                                强调色()
                            },
                        );
                    }
                }
                let r = 矩形::新(b.x + 20, bottom - 58, b.宽 - 40, 40);
                填圆角盒抗锯齿(c, r, 16, t.按钮());
                let text = a.日程位().map_or("日程已满", |i| a.日程[i].1.取());
                行文(
                    c,
                    r.x + 16,
                    r.y + 12,
                    r.宽 - 32,
                    if text.is_empty() {
                        "输入当天的日程"
                    } else {
                        text
                    },
                    if text.is_empty() { sub } else { fg },
                );
            }
            7 => {
                let ticks = if a.倒计时 {
                    a.时长.saturating_sub(a.计时())
                } else {
                    a.计时()
                };
                let sec = if a.倒计时 {
                    ticks.saturating_add(999) / 1000
                } else {
                    ticks / 1000
                };
                let mut buf = 文本::<32>::空();
                for (i, n) in [sec / 3600, sec / 60 % 60, sec % 60]
                    .into_iter()
                    .enumerate()
                {
                    if i != 0 {
                        buf.追加(':');
                    }
                    if n < 10 {
                        buf.追加('0');
                    }
                    追加数(&mut buf, n);
                }
                let mid = b.y + b.高 as i32 / 2 - 10;
                let radius = (b.高.saturating_sub(232) / 2).min((b.宽 - 44) / 2);
                if radius >= 80 {
                    let r = 矩形::新(
                        b.x + (b.宽 / 2 - radius) as i32,
                        mid - radius as i32,
                        radius * 2,
                        radius * 2,
                    );
                    描圆角盒(c, r, radius, 强调色(), 6);
                }
                居中(c, 矩形::新(b.x, mid - 30, b.宽, 46), buf.取(), fg, 32);
                if !a.倒计时 {
                    居中(
                        c,
                        矩形::新(b.x, mid + 24, b.宽, 24),
                        时分文本(&self.状态.时刻).取(),
                        sub,
                        16,
                    );
                }
                for i in 0..if a.倒计时 { 6 } else { 4 } {
                    画钮(
                        c,
                        表钮(b, i),
                        [
                            "秒表",
                            "倒计时",
                            if a.起表.is_some() {
                                "暂停"
                            } else {
                                "开始"
                            },
                            "重置",
                            "−1 分钟",
                            "+1 分钟",
                        ][i],
                        i == a.倒计时 as usize || i == 2,
                        t,
                    );
                }
            }
            8 => {
                if a.图片.is_some() {
                    画钮(c, 相钮(b, 0), "返回", false, t);
                    画钮(c, 相钮(b, 1), "设为壁纸", true, t);
                } else {
                    c.文本加粗(点::新(b.x + 24, b.y + 58), "图片库", fg, 16);
                }
                for i in 0..self.壁纸路径数.min(6) {
                    if a.图片.is_some_and(|j| j != i) {
                        continue;
                    }
                    let r = if a.图片.is_some() {
                        let w = (b.宽 - 48).min((b.高 - 118) * 16 / 9);
                        矩形::新(b.x + ((b.宽 - w) / 2) as i32, b.y + 94, w, w * 9 / 16)
                    } else {
                        图格(b, i)
                    };
                    if a.图片.is_none() {
                        居中(
                            c,
                            矩形::新(r.x, r.下() as i32 + 3, r.宽, 20),
                            壁纸名[i],
                            fg,
                            15,
                        );
                    }
                    if a.图片 == Some(i) && a.已解码 == Some(i) {
                        if let Some(tex) = &a.大图 {
                            let (pixels, stride) = tex.数据();
                            self.绘制原图(c, r, pixels, stride);
                            continue;
                        }
                    }
                    if let Some(data) = crate::壁纸缩略缓存::取字节(i) {
                        c.图标(r, data, crate::壁纸缩略缓存::宽, crate::壁纸缩略缓存::高);
                    } else {
                        填圆角盒(c, r, 10, t.按钮());
                    }
                }
            }
            9 => {
                for i in 0..9 {
                    let r = 色钮(b, i);
                    if i < 7 {
                        填圆角盒抗锯齿(c, r, r.宽 / 2, 颜色::从ARGB(颜料[i]));
                        if i == a.色 {
                            描圆角盒(c, 外扩(r, 3), r.宽 / 2 + 3, fg, 2);
                        }
                    } else {
                        画钮(c, r, if i == 7 { "撤销" } else { "清空" }, false, t);
                    }
                }
                let r = 纸(b);
                填圆角盒(c, 外扩(r, 5), 8, 颜色::从ARGB(0xffffffff));
                let (mut x0, mut y0) = (0, 0);
                for &(fx, fy, v) in &a.笔迹[..a.画数] {
                    let x = r.x + (fx as u32 * r.宽 / 65535) as i32;
                    let y = r.y + (fy as u32 * r.高 / 65535) as i32;
                    if v & 128 != 0 {
                        x0 = x;
                        y0 = y;
                    }
                    let n = (x - x0).abs().max((y - y0).abs()).max(1);
                    let col = 颜色::从ARGB(颜料[(v & 127) as usize]);
                    let w = if v & 127 == 6 { 10 } else { 4 };
                    for j in 0..=n {
                        c.填矩形(
                            矩形::新(
                                x0 + (x - x0) * j / n - w / 2,
                                y0 + (y - y0) * j / n - w / 2,
                                w as u32,
                                w as u32,
                            ),
                            col,
                        );
                    }
                    x0 = x;
                    y0 = y;
                }
            }
            _ => {}
        }
    }
}
fn 月钮(b: 矩形, i: usize) -> 矩形 {
    矩形::新(b.右() as i32 - 176 + 54 * i as i32, b.y + 52, 48, 34)
}
fn 日格(b: 矩形, i: u32) -> 矩形 {
    let w = (b.宽 - 36) / 7;
    let h = (b.高 - 158) / 7;
    矩形::新(
        b.x + 18 + (i % 7 * w) as i32,
        b.y + 92 + (i / 7 * h) as i32,
        w,
        h,
    )
}
fn 表钮(b: 矩形, i: usize) -> 矩形 {
    矩形::新(
        b.x + b.宽 as i32 / 2 - 114 + (i % 2) as i32 * 118,
        match i / 2 {
            0 => b.y + 54,
            1 => b.下() as i32 - 66,
            _ => b.下() as i32 - 112,
        },
        108,
        38,
    )
}
fn 图格(b: 矩形, i: usize) -> 矩形 {
    let w = (b.宽 - 40) / 3;
    let h = ((b.高 - 108) / 2).min(w * 9 / 16 + 34);
    矩形::新(
        b.x + 24 + (i % 3) as i32 * w as i32,
        b.y + 94 + (i / 3) as i32 * h as i32,
        w - 10,
        h - 32,
    )
}
fn 相钮(b: 矩形, i: usize) -> 矩形 {
    矩形::新(
        if i == 0 {
            b.x + 18
        } else {
            b.右() as i32 - 126
        },
        b.y + 48,
        108,
        36,
    )
}
fn 纸(b: 矩形) -> 矩形 {
    矩形::新(b.x + 22, b.y + 104, b.宽 - 44, b.高 - 126)
}
fn 色钮(b: 矩形, i: usize) -> 矩形 {
    let w = ((b.宽 - 154) / 7).min(44);
    if i < 7 {
        矩形::新(b.x + 22 + (i as u32 * w) as i32, b.y + 56, w - 8, w - 8)
    } else {
        矩形::新(b.右() as i32 - 136 + (i as i32 - 7) * 60, b.y + 54, 56, 36)
    }
}
fn 行文(c: &mut dyn 画布, x: i32, y: i32, w: u32, s: &str, col: 颜色) {
    let mut used = 0;
    let mut n = 0;
    for ch in s.chars() {
        used += c.字符宽(ch, 15);
        if used > w {
            break;
        }
        n += ch.len_utf8();
    }
    c.文本(点::新(x, y), &s[..n], col, 15);
}

include!("拼音.rs");
const 壁纸名: [&str; 6] = ["晴岚", "星河", "花信", "远山", "潮汐", "流沙"];
fn 输入钮(b: 矩形) -> 矩形 {
    矩形::新(b.右() as i32 - 180, b.下() as i32 - 53, 96, 34)
}
fn 可编辑(s: &str) -> bool {
    [
        ".txt", ".md", ".log", ".json", ".csv", ".rs", ".py", ".c", ".h", ".toml", ".ini", ".cfg",
    ]
    .iter()
    .any(|ext| s.ends_with(ext))
}
fn 候选串(q: &str) -> &'static str {
    拼音词表
        .binary_search_by_key(&q, |v| v.0)
        .ok()
        .map_or("", |i| 拼音词表[i].1)
}
impl 桌面 {
    fn 编辑待开(&mut self) {
        if !self.原.待文件.取().is_empty() {
            self.记事本组件.从桌面打开(self.原.待文件);
            self.原.待文件 = 文本::空();
            self.内置重绘(4);
        }
    }
    fn 拼音处理(&mut self, h: &mut dyn 宿主, key: u32) -> bool {
        let a = &mut self.原;
        if !a.中文
            || !(self.状态.搜索中
                || self.状态.重命名.is_some()
                || self.内置搜索中
                || self.内置改名中
                || matches!(self.内置, Some(4 | 6)))
        {
            return false;
        }
        let q = a.音;
        let opts = 候选串(q.取());
        match key {
            97..=122 => {
                a.音.追加(key as u8 as char);
                a.页 = 0;
            }
            _ if q.取().is_empty() => return false,
            8 => {
                a.音.退格();
                a.页 = 0;
            }
            27 => {
                a.音 = 文本::空();
            }
            45 => a.页 = a.页.saturating_sub(1),
            61 => {
                if opts.split_whitespace().count() > (a.页 + 1) * 5 {
                    a.页 += 1;
                }
            }
            32 | 49..=53 | 10 | 13 => {
                let n = a.页 * 5 + if key >= 49 { (key - 49) as usize } else { 0 };
                let v = if key == 13 || key == 10 {
                    q.取()
                } else {
                    opts.split_whitespace().nth(n).unwrap_or("")
                };
                if v.is_empty() {
                    return true;
                }
                a.音 = 文本::空();
                a.页 = 0;
                for ch in v.chars() {
                    self.直接键(h, ch as u32);
                }
            }
            _ => return false,
        }
        self.状态.标脏();
        true
    }
    fn 画候选(&self, c: &mut dyn 画布) {
        let q = self.原.音.取();
        if q.is_empty() {
            return;
        }
        let s = self.状态.屏幕;
        let t = self.状态.主题;
        let r = 矩形::新(s.宽 as i32 / 2 - 226, s.高 as i32 - 202, 452, 84);
        填圆角盒抗锯齿(c, r, 22, t.菜单底().不透明(255));
        描圆角盒(c, r, 22, t.线(), 1);
        c.文本(点::新(r.x + 20, r.y + 14), q, t.文字(), 15);
        c.文本(点::新(r.x + 320, r.y + 14), "- / = 翻页", t.次要文字(), 13);
        for (i, v) in 候选串(q)
            .split_whitespace()
            .skip(self.原.页 * 5)
            .take(5)
            .enumerate()
        {
            let mut label = 文本::<48>::空();
            追加数(&mut label, (i + 1) as u32);
            label.追加(' ');
            label.追加_str(v);
            居中(
                c,
                矩形::新(r.x + 6 + i as i32 * 88, r.y + 38, 88, 34),
                label.取(),
                t.文字(),
                15,
            );
        }
    }
}
fn 快捷格(b: 矩形, i: usize) -> 矩形 {
    let w = (b.宽 - 32) / 3;
    矩形::新(
        b.x + 20 + (i as u32 * w) as i32,
        b.下() as i32 - 128,
        w - 8,
        46,
    )
}
fn 总览钮(b: 矩形) -> 矩形 {
    矩形::新(b.x + 246, b.下() as i32 - 53, 98, 34)
}
fn 概览区(b: 矩形, i: usize) -> 矩形 {
    矩形::新(b.x + 24 + i as i32 * 128, b.y + 64, 118, 36)
}
fn 概览项(b: 矩形, i: usize, count: usize) -> 矩形 {
    let cols = count.clamp(1, 3);
    let rows = count.div_ceil(cols).max(1);
    let w = (b.宽 - 40) / cols as u32;
    let h = (b.高 - 128) / rows as u32;
    矩形::新(
        b.x + 24 + (i % cols) as i32 * w as i32,
        b.y + 116 + (i / cols) as i32 * h as i32,
        w - 10,
        h - 10,
    )
}
fn 显桌钮(b: 矩形) -> 矩形 {
    矩形::新(b.右() as i32 - 192, b.y + 14, 112, 36)
}
fn 关概览(b: 矩形) -> 矩形 {
    矩形::新(b.右() as i32 - 60, b.y + 14, 36, 36)
}
fn 关闭项(r: 矩形) -> 矩形 {
    矩形::新(r.右() as i32 - 40, r.y + 4, 32, 32)
}
fn 等比(r: 矩形, src: 矩形) -> 矩形 {
    let w = (r.宽 - 16).min(r.高.saturating_sub(50) * src.宽 / src.高.max(1));
    let h = w * src.高 / src.宽.max(1);
    矩形::新(
        r.x + ((r.宽 - w) / 2) as i32,
        r.y + 40 + (r.高.saturating_sub(40 + h) / 2) as i32,
        w,
        h,
    )
}
impl 桌面 {
    fn 概览面(&self) -> 矩形 {
        let s = self.状态.屏幕;
        let w = s.宽.saturating_sub(72).min(984);
        let h = s.高.saturating_sub(76).min(624);
        矩形::新(((s.宽 - w) / 2) as i32, ((s.高 - h) / 2) as i32, w, h)
    }
    fn 本区窗(&self) -> impl Iterator<Item = u8> + '_ {
        self.内置栈[..self.内置数]
            .iter()
            .rev()
            .copied()
            .filter(|&k| self.原.区[k as usize] == self.原.当前)
    }
    fn 生成概览(&mut self) {
        self.结束动效();
        self.材质.弹层 = None;
        self.材质.已缓存 = false;
        self.原.概览 = true;
        self.状态.标脏();
        let b = self.概览面();
        if self.原.缩略.is_none() {
            self.原.缩略 = aura_runtime_2::动效纹理::新(984, 624);
        }
        let Some(mut tex) = self.取纹理() else {
            return;
        };
        let saved = self.即时脏区;
        let count = self.本区窗().count();
        for i in 0..count {
            let code = self.本区窗().nth(i).unwrap();
            let k = code as usize;
            let old = self.内置框[k];
            let min = self.内置最小化[k];
            let src = 矩形::新(0, 0, old.宽, old.高);
            self.即时脏区 = src;
            self.内置框[k] = src;
            self.内置最小化[k] = false;
            tex.目标().设裁剪(src);
            tex.目标().填矩形(src, self.状态.主题.菜单底());
            self.画内置(tex.目标(), code);
            self.内置框[k] = old;
            self.内置最小化[k] = min;
            let r = 等比(概览项(b, i, count), src);
            let (pix, stride) = tex.数据();
            if let Some(sheet) = &mut self.原.缩略 {
                let mut row = [0u32; 984];
                for y in 0..r.高 {
                    let sy = (y * src.高 / r.高) as usize;
                    for x in 0..r.宽 {
                        row[x as usize] = pix[sy * stride + (x * src.宽 / r.宽) as usize];
                    }
                    sheet.目标().合成行(
                        r.x - b.x,
                        r.y - b.y + y as i32,
                        &row[..r.宽 as usize],
                        256,
                    );
                }
            }
        }
        self.即时脏区 = saved;
        self.材质.纹理 = Some(tex);
    }
    fn 画概览(&self, c: &mut dyn 画布) {
        let b = self.概览面();
        let t = self.状态.主题;
        let s = self.状态.屏幕;
        c.填矩形(矩形::新(0, 0, s.宽, s.高), 颜色::从ARGB(0x51001b1a));
        填圆角盒抗锯齿(c, b, 28, t.菜单底().不透明(255));
        c.文本加粗(点::新(b.x + 26, b.y + 20), "窗口概览", t.文字(), 22);
        画钮(c, 显桌钮(b), "显示桌面", false, t);
        符号(c, 关概览(b), 18, t.文字());
        for i in 0..3 {
            let mut label = 文本::<48>::空();
            label.设("桌面 ");
            追加数(&mut label, i as u32 + 1);
            label.追加_str(" · ");
            let n = self.内置栈[..self.内置数]
                .iter()
                .filter(|&&k| self.原.区[k as usize] == i)
                .count();
            追加数(&mut label, n as u32);
            画钮(c, 概览区(b, i), label.取(), self.原.当前 == i, t);
        }
        let n = self.本区窗().count();
        if n == 0 {
            居中(c, b, "这个桌面还没有窗口", t.次要文字(), 16);
            画钮(
                c,
                矩形::新(
                    b.x + b.宽 as i32 / 2 - 56,
                    b.y + b.高 as i32 / 2 + 32,
                    112,
                    40,
                ),
                "打开应用",
                true,
                t,
            );
        }
        for (i, code) in self.本区窗().enumerate() {
            let k = code as usize;
            let r = 概览项(b, i, n);
            填圆角盒抗锯齿(c, r, 18, t.按钮());
            原图(
                c,
                矩形::新(r.x + 12, r.y + 8, 24, 24),
                k,
                self.状态.时刻.日 as u32,
            );
            c.文本(点::新(r.x + 46, r.y + 12), 原版名[k], t.文字(), 15);
            符号(c, 关闭项(r), 18, t.文字());
            let dest = 等比(r, self.内置框[k]);
            if let Some(sheet) = &self.原.缩略 {
                let (pix, stride) = sheet.数据();
                for y in 0..dest.高 as i32 {
                    let j = ((dest.y - b.y + y) as usize) * stride + (dest.x - b.x) as usize;
                    c.合成行(dest.x, dest.y + y, &pix[j..j + dest.宽 as usize], 256);
                }
            }
        }
    }
    fn 概览点击(&mut self, h: &mut dyn 宿主, p: 点) {
        let b = self.概览面();
        self.状态.标脏();
        if !b.包含(p) || 关概览(b).包含(p) {
            self.原.概览 = false;
            return;
        }
        if 显桌钮(b).包含(p) {
            for k in 0..10 {
                if self.内置存在[k] && self.原.区[k] == self.原.当前 {
                    self.内置最小化[k] = true;
                }
            }
            self.内置 = None;
            self.原.概览 = false;
            return;
        }
        for i in 0..3 {
            if 概览区(b, i).包含(p) {
                self.切区(i);
                self.生成概览();
                return;
            }
        }
        let n = self.本区窗().count();
        if n == 0
            && 矩形::新(
                b.x + b.宽 as i32 / 2 - 56,
                b.y + b.高 as i32 / 2 + 32,
                112,
                40,
            )
            .包含(p)
        {
            self.原.概览 = false;
            self.设开始菜单(true);
            return;
        }
        for i in 0..n {
            let r = 概览项(b, i, n);
            if !r.包含(p) {
                continue;
            }
            let code = self.本区窗().nth(i).unwrap();
            if 关闭项(r).包含(p) {
                self.关内置(code);
                self.生成概览();
            } else {
                self.原.概览 = false;
                self.打开内置(h, code);
            }
            return;
        }
    }
    fn 快捷启动(&mut self, h: &mut dyn 宿主, i: usize) {
        let q = self.状态.搜索词;
        self.设开始菜单(false);
        if let Some(ans) = aura_calculator_2::计算器::试算(q.取()) {
            self.打开内置(h, 3);
            self.计算器组件.置结果(ans);
            self.内置重绘(3);
            return;
        }
        self.原.待开 = Some(文件导航[[1, 2, 5][i]].1);
        self.打开内置(h, 1);
    }
}

impl 桌面 {
    // 同时只保留当前这张解码图。媒体临时区在下一张原图解码时会被复用。
    fn 读取原图(&mut self, i: usize) {
        if self.原.已解码 == Some(i) {
            return;
        }
        if self.原.大图.is_none() {
            self.原.大图 = aura_runtime_2::动效纹理::新(1920, 1080);
        }
        if let Some((pixels, w, h)) = self.解码内置壁纸(i) {
            if let Some(tex) = &mut self.原.大图 {
                if w <= 1920 && h <= 1080 && w > 0 && h > 0 && pixels.len() >= (w * h) as usize {
                    for (y, row) in pixels.chunks_exact(w as usize).take(h as usize).enumerate() {
                        tex.目标().合成行(0, y as i32, row, 256);
                    }
                    self.原.已解码 = Some(i);
                    self.原.原尺寸 = (w, h);
                }
            }
        }
        aura_runtime_2::媒体内存重置();
    }
    fn 绘制原图(&self, c: &mut dyn 画布, r: 矩形, pix: &[u32], stride: usize) {
        let Some(clip) = r.相交(&self.即时脏区) else {
            return;
        };
        let (w, h) = self.原.原尺寸;
        let mut row = [0u32; 512];
        let mix = |a: u32, b: u32, t: u32| {
            let rb = (((a & 0xff00ff) * (256 - t) + (b & 0xff00ff) * t) >> 8) & 0xff00ff;
            let g = (((a & 0xff00) * (256 - t) + (b & 0xff00) * t) >> 8) & 0xff00;
            0xff000000 | rb | g
        };
        let map = |p: i32, src: u32, dst: u32| {
            (((2 * p + 1) as u32 * src * 128 / dst).saturating_sub(128)).min((src - 1) * 256)
        };
        for y in clip.y..clip.下() as i32 {
            let v = map(y - r.y, h, r.高);
            let sy = (v >> 8) as usize;
            let top = sy * stride;
            let bot = (sy + 1).min(h as usize - 1) * stride;
            let mut x = clip.x;
            while x < clip.右() as i32 {
                let n = ((clip.右() as i32 - x) as usize).min(row.len());
                for (i, dst) in row[..n].iter_mut().enumerate() {
                    let u = map(x + i as i32 - r.x, w, r.宽);
                    let l = (u >> 8) as usize;
                    let z = (l + 1).min(w as usize - 1);
                    *dst = mix(
                        mix(pix[top + l], pix[top + z], u & 255),
                        mix(pix[bot + l], pix[bot + z], u & 255),
                        v & 255,
                    );
                }
                c.合成行(x, y, &row[..n], 256);
                x += n as i32;
            }
        }
    }
}
