const 原版名: [&str; 10] = [
    "系统监视",
    "文件",
    "设置",
    "计算器",
    "记事本",
    "终端",
    "日历",
    "时钟",
    "图片",
    "画板",
];
const 原版尺寸: [(u32, u32, u32, u32); 10] = [
    (680, 516, 416, 346),
    (804, 552, 468, 328),
    (796, 588, 468, 356),
    (352, 520, 292, 376),
    (696, 504, 400, 272),
    (732, 472, 380, 244),
    (738, 504, 392, 352),
    (484, 482, 352, 320),
    (736, 530, 396, 290),
    (772, 540, 396, 290),
];
const 原版顺序: [usize; 10] = [1, 4, 5, 3, 6, 7, 8, 9, 0, 2];
const 原版固定: [usize; 7] = [1, 5, 4, 6, 3, 8, 2];
const 原版搜索: [&str; 10] = [
    "monitor xitongjianshi cpu 内存 进程 硬盘 存储 性能 任务管理器",
    "files wenjian folder home 文件管理器 目录 资源管理器 下载",
    "settings shezhi preferences 主题 外观 个性化 壁纸 桌面 系统 关于 快捷键",
    "calc jisuanqi calculator 数学 计算",
    "editor jishiben text notes 文本 笔记 编辑器",
    "terminal zhongduan console bash shell 命令行",
    "calendar rili agenda 日程 待办 计划",
    "clock shizhong time timer 秒表 倒计时 专注",
    "photos tupian gallery 相册 照片 看图 壁纸",
    "paint huaban draw 绘画 涂鸦",
];
