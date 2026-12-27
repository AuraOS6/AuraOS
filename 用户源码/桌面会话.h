#ifndef AURA_DESKTOP_SESSION_H
#define AURA_DESKTOP_SESSION_H

/* 终端和引导菜单共用同一张映射。只有“上次使用的桌面”允许按偏好选首个包。 */
#define AURA_SESSION_PATH "run/Aura桌面2.0/session.aua"

static const char *桌面包路径(int 桌面号)
{
    return 桌面号 == 2 ? "run/Material桌面/Material桌面.aua"
                       : "run/Aura桌面2.0/Aura桌面2.0.aua";
}

/* 高字节为切换序号，低字节为 G 或 M。兼容已有单字节偏好文件。 */
static unsigned 读取桌面偏好(void)
{
    const char *家 = sys_get_home_dir();
    const char 后缀[] = "/desktop-style.cfg";
    char 路径[256];
    unsigned char 数据[3];
    unsigned i = 0;
    if (!家 || !家[0]) return 0;
    while (i + sizeof(后缀) < sizeof(路径) && 家[i]) {
        路径[i] = 家[i];
        ++i;
    }
    if (家[i]) return 0;
    for (unsigned j = 0; j < sizeof(后缀); ++j) 路径[i+j] = 后缀[j];
    int fd = sys_open(路径, 0, 0);
    if (fd < 0) return 0;
    long n = sys_read(fd, 数据, sizeof(数据));
    sys_close(fd);
    if ((n != 1 && n != 2) || (数据[0] != 'G' && 数据[0] != 'M')) return 0;
    return 数据[0] | (n == 2 ? ((unsigned)数据[1] << 8) : 0);
}

/* 先返回并回收上一个桌面，再加载下一个。普通注销回到调用方。 */
static int 运行桌面会话(int 模式)
{
    unsigned 上次 = 读取桌面偏好();
    int 桌面号 = 模式 == 0 ? ((上次 & 255) == 'M' ? 2 : 1) : 模式;
    for (;;) {
        int 结果 = run_aura_app(桌面包路径(桌面号), 0, (char **)0);
        if (结果 < 0) {
            if (桌面号 != 2) return 结果;
            桌面号 = 1;
            continue;
        }
        /* 只响应本轮运行中由设置新写入的选择。旧偏好不会覆盖显式命令。 */
        unsigned 本次 = 读取桌面偏好();
        if (!本次 || 本次 == 上次) return 结果;
        int 目标 = (本次 & 255) == 'M' ? 2 : 1;
        if (目标 == 桌面号) return 结果;
        上次 = 本次;
        桌面号 = 目标;
    }
}
#endif
