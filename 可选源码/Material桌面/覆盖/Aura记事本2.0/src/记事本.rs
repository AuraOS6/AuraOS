use aura_graphics_engine_2::图形样式::颜色;
use aura_graphics_engine_2::图形渲染::画布;
use aura_graphics_engine_2::图形结构::{点, 矩形};
use aura_graphics_engine_2::图形行为::{事件, 修饰键, 按键};
use aura_graphics_engine_2::文本;
use aura_runtime_2 as 运行时;

const 标签最多: usize = 4;
const 文本容量: usize = 4096;
const 顶部高: i32 = 52;
const 状态高: i32 = 34;
const 行高: i32 = 24;
const 行号宽: i32 = 46;
const 文字x: i32 = 66;
const 工具行y: [i32; 6] = [12, 56, 110, 154, 198, 252];
const 菜单项目: [&str; 6] = [
    "新建标签",
    "打开本地文件...",
    "保存",
    "另存为...（下载）",
    "关闭当前标签",
    "",
];

const 顶部底: 颜色 = 颜色::从ARGB(0xFFE1EFEC);
const 编辑底: 颜色 = 颜色::从ARGB(0xFFFFFFFF);
const 状态底: 颜色 = 颜色::从ARGB(0xFFF0F7F5);
const 当前行底: 颜色 = 颜色::从ARGB(0xFFEFF7F5);
const 标签底: 颜色 = 颜色::从ARGB(0xFFCCE8E4);
const 主文字: 颜色 = 颜色::rgba(22, 37, 35, 255);
const 次文字: 颜色 = 颜色::rgba(73, 94, 92, 255);
const 强调: 颜色 = 颜色::rgb(0, 106, 101);
const 菜单底: 颜色 = 颜色::从ARGB(0xFFF0F7F5);
const 菜单边: 颜色 = 颜色::从ARGB(0xFFB4CECA);

#[derive(Clone)]
struct 编辑标签 {
    内容: [u8; 文本容量],
    长: usize,
    光标: usize,
    名称: 文本<48>,
    路径: 文本<192>,
    已改: bool,
    滚动: usize,
}

impl 编辑标签 {
    fn 新建() -> Self {
        let mut 名称: 文本<48> = 文本::空();
        名称.设("未命名.txt");
        Self {
            内容: [0u8; 文本容量],
            长: 0,
            光标: 0,
            名称,
            路径: 文本::空(),
            已改: false,
            滚动: 0,
        }
    }

    fn 载入文本(&mut self, 内容: &str) -> bool {
        let b = 内容.as_bytes();
        if b.len() > 文本容量 {
            return false;
        }
        self.内容[..b.len()].copy_from_slice(b);
        self.长 = b.len();
        self.光标 = 0;
        self.滚动 = 0;
        self.已改 = false;
        true
    }

    fn 插入字符(&mut self, c: char) {
        let mut 临 = [0u8; 4];
        let s = c.encode_utf8(&mut 临).as_bytes();
        let n = s.len();
        if n == 0 || self.长 + n > 文本容量 {
            return;
        }
        self.内容.copy_within(self.光标..self.长, self.光标 + n);
        self.内容[self.光标..self.光标 + n].copy_from_slice(s);
        self.长 += n;
        self.光标 += n;
        self.已改 = true;
    }

    fn 前一字(&self, p: usize) -> usize {
        if p == 0 {
            return 0;
        }
        let mut q = p - 1;
        while q > 0 && (self.内容[q] & 0xC0) == 0x80 {
            q -= 1;
        }
        q
    }

    fn 后一字(&self, p: usize) -> usize {
        if p >= self.长 {
            return self.长;
        }
        let mut q = p + 1;
        while q < self.长 && (self.内容[q] & 0xC0) == 0x80 {
            q += 1;
        }
        q
    }

    fn 退格(&mut self) {
        if self.光标 == 0 {
            return;
        }
        let 前 = self.前一字(self.光标);
        self.内容.copy_within(self.光标..self.长, 前);
        self.长 -= self.光标 - 前;
        self.光标 = 前;
        self.已改 = true;
    }

    fn 删除(&mut self) {
        if self.光标 >= self.长 {
            return;
        }
        let 后 = self.后一字(self.光标);
        self.内容.copy_within(后..self.长, self.光标);
        self.长 -= 后 - self.光标;
        self.已改 = true;
    }

    fn 行首(&self, p: usize) -> usize {
        let mut q = p.min(self.长);
        while q > 0 && self.内容[q - 1] != b'\n' {
            q -= 1;
        }
        q
    }

    fn 行尾(&self, p: usize) -> usize {
        let mut q = p.min(self.长);
        while q < self.长 && self.内容[q] != b'\n' {
            q += 1;
        }
        q
    }

    fn 行号(&self) -> usize {
        let mut n = 0usize;
        let mut i = 0usize;
        while i < self.光标 {
            if self.内容[i] == b'\n' {
                n += 1;
            }
            i += 1;
        }
        n
    }

    fn 列号(&self, p: usize) -> usize {
        let 起 = self.行首(p);
        core::str::from_utf8(&self.内容[起..p])
            .map(|s| s.chars().count() + 1)
            .unwrap_or(1)
    }

    fn 行号数(&self) -> usize {
        let mut n = 1usize;
        let mut i = 0usize;
        while i < self.长 {
            if self.内容[i] == b'\n' {
                n += 1;
            }
            i += 1;
        }
        n
    }

    fn 行区间(&self, 目标: usize) -> (usize, usize) {
        let mut 行 = 0usize;
        let mut 起 = 0usize;
        let mut i = 0usize;
        while i <= self.长 {
            if i == self.长 || self.内容[i] == b'\n' {
                if 行 == 目标 {
                    return (起, i);
                }
                行 += 1;
                起 = i + 1;
            }
            i += 1;
        }
        (self.长, self.长)
    }

    fn 同列位置(&self, 起: usize, 止: usize, 列: usize) -> usize {
        let mut p = 起;
        let mut n = 0usize;
        while p < 止 && n < 列 {
            p = self.后一字(p).min(止);
            n += 1;
        }
        p
    }

    fn 上移(&mut self) {
        let 行 = self.行号();
        if 行 == 0 {
            self.光标 = 0;
            return;
        }
        let 列 = self.列号(self.光标) - 1;
        let (起, _) = self.行区间(行 - 1);
        let (_, 上止) = self.行区间(行 - 1);
        self.光标 = self.同列位置(起, 上止, 列);
    }

    fn 下移(&mut self) {
        let 行 = self.行号();
        if 行 + 1 >= self.行号数() {
            self.光标 = self.行尾(self.光标);
            return;
        }
        let 列 = self.列号(self.光标) - 1;
        let (起, 止) = self.行区间(行 + 1);
        self.光标 = self.同列位置(起, 止, 列);
    }

    fn 保持可见(&mut self, 高度: u32) {
        let 可用 = (高度 as i32 - 顶部高 - 状态高 - 16).max(24);
        let 可见 = (可用 / 行高).max(1) as usize;
        let 行 = self.行号();
        if 行 < self.滚动 {
            self.滚动 = 行;
        }
        if 行 >= self.滚动 + 可见 {
            self.滚动 = 行 + 1 - 可见;
        }
    }
}

pub struct 记事本 {
    标签: [编辑标签; 标签最多],
    当前: usize,
    标签数: usize,
    宽: u32,
    高: u32,
    脏: bool,
    菜单开: bool,
    选择器: aura_file_picker_2::文件选择器,
    消息: 文本<96>,
}

impl 记事本 {
    pub fn 新建() -> Self {
        Self {
            标签: core::array::from_fn(|_| 编辑标签::新建()),
            当前: 0,
            标签数: 1,
            宽: 0,
            高: 0,
            脏: true,
            菜单开: false,
            消息: 文本::空(),
            选择器: aura_file_picker_2::文件选择器::新建(),
        }
    }

    pub fn 调整(&mut self, 宽: u32, 高: u32) {
        if 宽 != self.宽 || 高 != self.高 {
            self.宽 = 宽;
            self.高 = 高;
            self.脏 = true;
            self.标签[self.当前].保持可见(高);
        }
    }

    pub fn 需要重绘(&self) -> bool {
        self.脏
    }

    fn 当前(&self) -> &编辑标签 {
        &self.标签[self.当前]
    }
    fn 当前可变(&mut self) -> &mut 编辑标签 {
        let i = self.当前;
        &mut self.标签[i]
    }

    fn 新标签(&mut self) {
        if self.标签数 >= 标签最多 {
            self.消息.设("最多4个标签");
            self.脏 = true;
            return;
        }
        let i = self.标签数;
        self.标签[i] = 编辑标签::新建();
        self.标签数 += 1;
        self.当前 = i;
        self.菜单开 = false;
        self.消息.设("");
        self.脏 = true;
        let h = self.高;
        self.标签[i].保持可见(h);
    }

    fn 关闭当前(&mut self) {
        self.菜单开 = false;
        if self.标签数 <= 1 {
            self.标签[0] = 编辑标签::新建();
            self.当前 = 0;
        } else {
            let 末 = self.标签数 - 1;
            self.标签[self.当前] = self.标签[末].clone();
            self.标签数 -= 1;
            if self.当前 >= self.标签数 {
                self.当前 = self.标签数 - 1;
            }
        }
        self.消息.设("");
        self.脏 = true;
    }

    fn 建nul(路径: &str, 出: &mut [u8; 256]) -> usize {
        let b = 路径.as_bytes();
        let n = b.len().min(出.len() - 1);
        出[..n].copy_from_slice(&b[..n]);
        出[n] = 0;
        n + 1
    }

    fn 家路径() -> 文本<192> {
        let mut 出: 文本<192> = 文本::空();
        unsafe {
            let p = 运行时::家目录();
            if !p.is_null() {
                let mut n = 0usize;
                while n < 150 && *p.add(n) != 0 {
                    let _ = 出.追加(*p.add(n) as char);
                    n += 1;
                }
            }
        }
        if 出.为空() {
            let _ = 出.追加_str("/usr/root");
        }
        出
    }

    fn 保存(&mut self, 另存: bool) {
        let 当前 = self.当前();
        let mut 新路径 = 当前.路径;
        if 另存 || 新路径.为空() {
            新路径 = Self::家路径();
            let _ = 新路径.追加_str("/下载/");
            let _ = 新路径.追加_str(当前.名称.取());
        }
        let mut 路 = [0u8; 256];
        let 路长 = Self::建nul(新路径.取(), &mut 路);
        let 内容 = &self.标签[self.当前].内容[..self.标签[self.当前].长];
        let 成 = 运行时::写文件(&路[..路长], 内容);
        if 成 {
            let 名 = 新路径.取().rsplit('/').next().unwrap_or("未命名.txt");
            let mut 名称: 文本<48> = 文本::空();
            名称.设(名);
            let 当前 = &mut self.标签[self.当前];
            当前.路径 = 新路径;
            当前.名称 = 名称;
            当前.已改 = false;
            self.消息.设("已保存");
        } else {
            self.消息.设("保存失败，请检查目录");
        }
        self.菜单开 = false;
        self.脏 = true;
    }

    fn 打开对话框(&mut self) {
        self.菜单开 = false;
        self.选择器.打开("", aura_file_picker_2::打开文件);
        self.脏 = true;
    }

    fn 处理选择(&mut self, 结果: aura_file_picker_2::选择) {
        match 结果 {
            aura_file_picker_2::选择::文件(路径) => self.打开路径(路径),
            aura_file_picker_2::选择::取消 => {
                self.消息.设("已取消");
            }
            aura_file_picker_2::选择::目录(_) => {}
            aura_file_picker_2::选择::无 => {}
        }
        self.脏 = true;
    }

    pub fn 从桌面打开(&mut self, 全: 文本<192>) {
        if let Some(i) = self.标签[..self.标签数]
            .iter()
            .position(|t| t.路径.取() == 全.取())
        {
            self.当前 = i;
            return;
        }
        let tab = &self.标签[self.当前];
        if tab.已改 || tab.长 != 0 || !tab.路径.取().is_empty() {
            if self.标签数 >= 标签最多 {
                self.消息.设("请先关闭一个标签");
                return;
            }
            self.新标签();
        }
        self.打开路径(全);
        self.脏 = true;
    }
    fn 打开路径(&mut self, 全: 文本<192>) {
        let mut 路 = [0u8; 256];
        let 长 = Self::建nul(全.取(), &mut 路);
        let 全长 = 运行时::文件长度(&路[..长]) as usize;
        if 全长 > 文本容量 {
            self.消息.设("无法打开：文件过大或不是UTF-8文本");
            return;
        }
        let mut 临 = [0u8; 文本容量];
        let 读 = 运行时::读文件(&路[..长], &mut 临);
        let s = match core::str::from_utf8(&临[..读]) {
            Ok(v) => v,
            Err(_) => {
                self.消息.设("无法打开：不是UTF-8文本");
                return;
            }
        };
        let 名 = 全.取().rsplit('/').next().unwrap_or("未命名.txt");
        let 当前 = &mut self.标签[self.当前];
        if !当前.载入文本(s) {
            self.消息.设("文件过大");
            return;
        }
        let mut 名称: 文本<48> = 文本::空();
        名称.设(名);
        当前.名称 = 名称;
        当前.路径 = 全;
        当前.已改 = false;
        self.消息.设("已打开");
        let h = self.高;
        self.标签[self.当前].保持可见(h);
    }

    pub fn 事件(&mut self, 输入: &事件) {
        match *输入 {
            事件::按下 {
                位置, 键: 按键::左,
            ..
            } => self.鼠标按下(位置),
            事件::键盘 {
                码,
                按下: true,
                修饰,
                ..
            } => self.键盘(码, 修饰),
            _ => {}
        }
    }

    fn 鼠标按下(&mut self, p: 点) {
        if self.选择器.已打开() {
            let 结果 = self.选择器.处理按下(p, self.宽, self.高);
            self.处理选择(结果);
            return;
        }
        if self.菜单开 {
            for i in 0..5usize {
                if 菜单行盒(self.宽, self.高, i).包含(p) {
                    self.菜单动作(i);
                    return;
                }
            }
            self.菜单开 = false;
            self.脏 = true;
            return;
        }
        if 汉堡盒(self.宽, self.高).包含(p) {
            self.菜单开 = true;
            self.脏 = true;
            return;
        }
        if 加号盒(self.宽).包含(p) {
            self.新标签();
            return;
        }
        if 搜索盒(self.宽).包含(p) {
            self.消息.设("搜索：本地文本搜索暂未启用");
            self.脏 = true;
            return;
        }
        if 更多盒(self.宽).包含(p) {
            self.菜单开 = true;
            self.脏 = true;
            return;
        }
        for i in 0..self.标签数 {
            let 区 = 标签盒(self.宽, i, self.标签[i].名称.取());
            if 区.包含(p) {
                self.当前 = i;
                self.消息.设("");
                self.脏 = true;
                let h = self.高;
                self.标签[i].保持可见(h);
                return;
            }
        }
        if p.y >= 顶部高 && p.y < self.高 as i32 - 状态高 {
            self.设置光标从点(p);
            self.脏 = true;
        }
    }

    fn 设置光标从点(&mut self, p: 点) {
        let 行高视 = (self.高 as i32 - 顶部高 - 状态高 - 16).max(24) / 行高;
        let 视行 = ((p.y - 顶部高 - 8) / 行高).max(0) as usize;
        let 行 = self.标签[self.当前].滚动 + 视行.min((行高视.max(1) - 1) as usize);
        let (起, 止) = self.标签[self.当前].行区间(行);
        let 目 = (p.x - 文字x).max(0) as u32;
        let mut q = 起;
        let mut x = 0u32;
        while q < 止 {
            let 下 = self.标签[self.当前].后一字(q).min(止);
            let 字宽 = core::str::from_utf8(&self.标签[self.当前].内容[q..下])
                .map(估算文本宽)
                .unwrap_or(8);
            if x + 字宽 / 2 > 目 {
                break;
            }
            x += 字宽;
            q = 下;
        }
        self.标签[self.当前].光标 = q;
        self.标签[self.当前].保持可见(self.高);
    }

    fn 菜单动作(&mut self, i: usize) {
        self.菜单开 = false;
        self.脏 = true;
        match i {
            0 => self.新标签(),
            1 => self.打开对话框(),
            2 => self.保存(false),
            3 => self.保存(true),
            4 => self.关闭当前(),
            _ => {}
        }
    }

    fn 键盘(&mut self, 码: u32, 修饰: 修饰键) {
        if self.选择器.已打开() {
            let 结果 = self.选择器.处理键盘(码);
            self.处理选择(结果);
            return;
        }
        let ctrl = 修饰.含(修饰键::CTRL);
        if ctrl {
            match 码 {
                83 | 115 | 19 => self.保存(false),
                80 | 112 | 16 => self.保存(true),
                87 | 119 | 23 => self.关闭当前(),
                78 | 110 | 14 => self.新标签(),
                79 | 111 | 15 => self.打开对话框(),
                _ => {}
            }
            return;
        }
        if self.菜单开 {
            if 码 == 27 {
                self.菜单开 = false;
                self.脏 = true;
            }
            return;
        }
        self.消息.设("");
        match 码 {
            8 => {
                self.当前可变().退格();
            }
            127 => {
                self.当前可变().删除();
            }
            9 => {
                for _ in 0..4 {
                    self.当前可变().插入字符(' ');
                }
            }
            10 | 13 => {
                self.当前可变().插入字符('\n');
            }
            1114149 => {
                let q = self.标签[self.当前].前一字(self.标签[self.当前].光标);
                self.标签[self.当前].光标 = q;
            }
            1114151 => {
                let q = self.标签[self.当前].后一字(self.标签[self.当前].光标);
                self.标签[self.当前].光标 = q;
            }
            1114150 => {
                self.标签[self.当前].上移();
            }
            1114152 => {
                self.标签[self.当前].下移();
            }
            1114148 => {
                let p = self.标签[self.当前].光标;
                self.标签[self.当前].光标 = self.标签[self.当前].行首(p);
            }
            1114147 => {
                let p = self.标签[self.当前].光标;
                self.标签[self.当前].光标 = self.标签[self.当前].行尾(p);
            }
            27 => return,
            _ => {
                if 码 >= 32 {
                    if let Some(c) = char::from_u32(码) {
                        self.当前可变().插入字符(c);
                    }
                }
            }
        }
        let h = self.高;
        self.标签[self.当前].保持可见(h);
        self.脏 = true;
    }

    pub fn 绘制(&mut self, 目标: &mut dyn 画布) {
        let 宽 = self.宽;
        let 高 = self.高;
        if 宽 == 0 || 高 == 0 {
            return;
        }
        let 全面 = 矩形::新(0, 0, 宽, 高);
        目标.设裁剪(全面);
        目标.填矩形(全面, 编辑底);
        目标.填矩形(矩形::新(0, 0, 宽, 顶部高 as u32), 顶部底);
        目标.填矩形(矩形::新(0, 顶部高 - 1, 宽, 1), 颜色::从ARGB(0x243B78A6));
        目标.填矩形(矩形::新(0, 高 as i32 - 状态高, 宽, 状态高 as u32), 状态底);
        self.画顶部图标(目标);
        self.画编辑区(目标);
        self.画状态栏(目标);
        if self.菜单开 {
            self.画菜单(目标);
        }
        if self.选择器.已打开() {
            self.选择器.绘制(目标, 宽, 高);
        }
        if !self.消息.为空() {
            let mut 宽字 = 估算文本宽(self.消息.取()) as i32;
            if 宽字 > 宽 as i32 - 24 {
                宽字 = 宽 as i32 - 24;
            }
            let x = 宽 as i32 - 14 - 宽字 - 16;
            let y = 高 as i32 - 状态高 - 34;
            运行时::填圆角矩形(
                目标,
                矩形::新(x, y, (宽字 + 24) as u32, 26),
                8,
                颜色::从ARGB(0xE0214562),
            );
            目标.文本(点::新(x + 12, y + 4), self.消息.取(), 主文字, 13);
        }
        self.脏 = false;
    }

    fn 画顶部图标(&self, 目标: &mut dyn 画布) {
        let 宽 = self.宽;
        // 汉堡菜单三横线。
        for k in 0..3 {
            目标.填矩形(矩形::新(23, 18 + k * 8, 19, 2), 主文字);
        }
        // 标签页。
        for i in 0..self.标签数 {
            let 区 = 标签盒(宽, i, self.标签[i].名称.取());
            if i == self.当前 {
                运行时::填圆角矩形(目标, 区, 8, 标签底);
                目标.填矩形(
                    矩形::新(区.x + 12, 区.y + 区.高 as i32 - 2, 区.宽 - 24, 2),
                    强调,
                );
            }
            let 文色 = if i == self.当前 {
                主文字
            } else {
                次文字
            };
            目标.文本(
                点::新(区.x + 14, 区.y + 13),
                self.标签[i].名称.取(),
                文色,
                14,
            );
            let x = 区.x + 区.宽 as i32 - 24;
            目标.填矩形(矩形::新(x, 区.y + 15, 10, 1), 次文字);
            目标.填矩形(矩形::新(x + 4, 区.y + 11, 2, 9), 次文字);
        }
        // 加号。
        let 加 = 加号盒(宽);
        目标.填矩形(矩形::新(加.x + 11, 加.y + 17, 16, 2), 主文字);
        目标.填矩形(矩形::新(加.x + 18, 加.y + 10, 2, 16), 主文字);
        // 搜索：圆环 + 手柄。
        let 搜 = 搜索盒(宽);
        let cx = 搜.x + 20;
        let cy = 搜.y + 16;
        let mut dy = -7i32;
        while dy <= 7 {
            let mut dx = -7i32;
            while dx <= 7 {
                let d = dx * dx + dy * dy;
                if d >= 31 && d <= 56 {
                    目标.填矩形(矩形::新(cx + dx, cy + dy, 1, 1), 主文字);
                }
                dx += 1;
            }
            dy += 1;
        }
        目标.填矩形(矩形::新(cx + 8, cy + 6, 6, 2), 主文字);
        // 更多：三个圆点。
        let 更 = 更多盒(宽);
        for k in 0..3 {
            目标.填矩形(矩形::新(更.x + 17, 更.y + 11 + k * 6, 3, 3), 主文字);
        }
        let _ = 汉堡盒(宽, self.高);
    }

    fn 画编辑区(&self, 目标: &mut dyn 画布) {
        let 宽 = self.宽;
        let 高 = self.高;
        let 编辑上 = 顶部高;
        let 编辑下 = 高 as i32 - 状态高;
        let 文本 = self.当前();
        let 行 = 文本.行号();
        let 可视行 = ((编辑下 - 编辑上 - 16) / 行高).max(1) as usize;
        let y0 = 编辑上 + 8 - 文本.滚动 as i32 * 行高 - 0;
        let _ = y0;
        // 当前行高亮。
        if 行 >= 文本.滚动 && 行 < 文本.滚动 + 可视行 {
            let y = 编辑上 + 8 + (行 - 文本.滚动) as i32 * 行高;
            目标.填矩形(
                矩形::新(行号宽, y, 宽.saturating_sub(行号宽 as u32 + 8), 行高 as u32),
                当前行底,
            );
        }
        let 裁剪 = 矩形::新(
            行号宽,
            编辑上,
            宽.saturating_sub(行号宽 as u32),
            (编辑下 - 编辑上) as u32,
        );
        目标.设裁剪(裁剪);
        let 起行 = 文本.滚动;
        let mut i = 0usize;
        let mut 行号 = 0usize;
        while i <= 文本.长 && 行号 < 起行 + 可视行 {
            let mut 止 = i;
            while 止 < 文本.长 && 文本.内容[止] != b'\n' {
                止 += 1;
            }
            if 行号 >= 起行 {
                let y = 编辑上 + 8 + (行号 - 起行) as i32 * 行高;
                let mut 号: 文本<16> = 文本::空();
                追加数(&mut 号, (行号 + 1) as u32);
                let nw = 估算文本宽(号.取()) as i32;
                目标.文本(点::新(行号宽 - 18 - nw, y + 2), 号.取(), 次文字, 14);
                if let Ok(s) = core::str::from_utf8(&文本.内容[i..止]) {
                    if !s.is_empty() {
                        目标.文本(点::新(文字x, y + 2), s, 主文字, 15);
                    }
                }
            }
            if 止 >= 文本.长 {
                break;
            }
            i = 止 + 1;
            行号 += 1;
        }
        if 行 >= 起行 && 行 < 起行 + 可视行 {
            let y = 编辑上 + 8 + (行 - 起行) as i32 * 行高;
            let 起 = 文本.行首(文本.光标);
            let s = core::str::from_utf8(&文本.内容[起..文本.光标]).unwrap_or("");
            目标.填矩形(矩形::新(文字x + 估算文本宽(s) as i32, y + 3, 2, 18), 主文字);
        }
        // 细滚动条。
        if 文本.行号数() > 可视行 {
            let 轨道x = 宽 as i32 - 7;
            let 轨道h = (编辑下 - 编辑上 - 12).max(1);
            目标.填矩形(
                矩形::新(轨道x, 编辑上 + 6, 3, 轨道h as u32),
                颜色::从ARGB(0x402F648A),
            );
            let 滑 = ((可视行 as i64 * 轨道h as i64) / 文本.行号数() as i64).max(18) as i32;
            let 最大滚 = (文本.行号数().saturating_sub(可视行)).max(1) as i64;
            let 顶 = 编辑上 + 6 + ((文本.滚动 as i64 * (轨道h - 滑) as i64) / 最大滚) as i32;
            目标.填矩形(矩形::新(轨道x, 顶, 3, 滑 as u32), 颜色::从ARGB(0xB08FC3E8));
        }
        目标.设裁剪(矩形::新(0, 0, 宽, 高));
    }

    fn 画状态栏(&self, 目标: &mut dyn 画布) {
        let t = self.当前();
        let mut 文: 文本<192> = 文本::空();
        let _ = 文.追加_str("行 ");
        追加数(&mut 文, t.行号() as u32 + 1);
        let _ = 文.追加_str(", 列 ");
        追加数(&mut 文, t.列号(t.光标) as u32);
        let _ = 文.追加_str("   字符 ");
        追加数(
            &mut 文,
            core::str::from_utf8(&t.内容[..t.长])
                .map(|s| s.chars().count())
                .unwrap_or(t.长) as u32,
        );
        let _ = 文.追加_str("      纯文本   |   UTF-8   |   LF   |   Tab: 4");
        if self.宽 >= 720 {
            let _ = 文.追加_str("      100%");
        }
        目标.文本(点::新(24, self.高 as i32 - 状态高 + 9), 文.取(), 次文字, 13);
    }

    fn 画菜单(&self, 目标: &mut dyn 画布) {
        let 盒 = 菜单盒(self.宽, self.高);
        运行时::填圆角矩形(
            目标,
            矩形::新(盒.x + 2, 盒.y + 4, 盒.宽, 盒.高),
            12,
            颜色::rgba(0, 8, 20, 80),
        );
        运行时::填圆角矩形(目标, 盒, 12, 菜单边);
        运行时::填圆角矩形(
            目标,
            矩形::新(盒.x + 1, 盒.y + 1, 盒.宽 - 2, 盒.高 - 2),
            11,
            菜单底,
        );
        let 快捷 = ["+", "", "Ctrl+S", "Ctrl+P", "Ctrl+W", ""];
        for i in 0..5usize {
            let 行 = 菜单行盒(self.宽, self.高, i);
            if !(i == 2 || i == 3) {
                if i == 4 || i == 2 {}
            }
            目标.文本(点::新(行.x + 15, 行.y + 10), 菜单项目[i], 主文字, 15);
            if !快捷[i].is_empty() {
                let k = 快捷[i];
                let kw = 估算文本宽(k) as i32;
                目标.文本(
                    点::新(行.x + 行.宽 as i32 - 15 - kw, 行.y + 10),
                    k,
                    次文字,
                    13,
                );
            }
        }
        for y in [盒.y + 51, 盒.y + 145, 盒.y + 242] {
            目标.填矩形(
                矩形::新(盒.x + 14, y, 盒.宽 - 28, 1),
                颜色::从ARGB(0x50305A79),
            );
        }
    }
}

fn 汉堡盒(宽: u32, 高: u32) -> 矩形 {
    let _ = (宽, 高);
    矩形::新(10, 8, 40, 36)
}
fn 加号盒(宽: u32) -> 矩形 {
    矩形::新(宽 as i32 - 166, 8, 36, 36)
}
fn 搜索盒(宽: u32) -> 矩形 {
    矩形::新(宽 as i32 - 113, 8, 38, 36)
}
fn 更多盒(宽: u32) -> 矩形 {
    矩形::新(宽 as i32 - 59, 8, 38, 36)
}

fn 标签盒(宽: u32, 序: usize, 名: &str) -> 矩形 {
    let 可用 = (宽 as i32 - 64 - 174).max(100);
    let mut x = 58i32;
    let mut i = 0usize;
    while i < 序 {
        let w0 = (估算文本宽("").max(0) + 64) as i32;
        let _ = w0;
        i += 1;
    }
    // 固定等宽标签槽让点击/绘制共用简单坐标，长文件名在内部被截断。
    let w = (可用 / 4).clamp(96, 196);
    x += 序 as i32 * (w + 2);
    let _ = 名;
    矩形::新(x, 6, w as u32, 40)
}

fn 菜单盒(宽: u32, 高: u32) -> 矩形 {
    let h = 308.min(高 as i32 - 顶部高 - 8).max(150);
    矩形::新(14, 顶部高 + 2, 310.min(宽.saturating_sub(28)), h as u32)
}

fn 菜单行盒(宽: u32, 高: u32, 序: usize) -> 矩形 {
    let 盒 = 菜单盒(宽, 高);
    矩形::新(盒.x + 4, 盒.y + 工具行y[序], 盒.宽.saturating_sub(8), 40)
}

fn 估算文本宽(内容: &str) -> u32 {
    let mut w = 0u32;
    for c in 内容.chars() {
        w += 运行时::排版宽(c, 15);
    }
    w
}

fn 追加数<const N: usize>(出: &mut 文本<N>, mut 值: u32) {
    if 值 == 0 {
        let _ = 出.追加('0');
        return;
    }
    let mut 位 = [0u8; 12];
    let mut n = 0usize;
    while 值 > 0 && n < 位.len() {
        位[n] = (值 % 10) as u8;
        值 /= 10;
        n += 1;
    }
    while n > 0 {
        n -= 1;
        let _ = 出.追加((b'0' + 位[n]) as char);
    }
}
