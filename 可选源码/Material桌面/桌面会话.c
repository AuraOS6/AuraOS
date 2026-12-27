/* 上一个桌面退出并回收后再装载下一个，普通退出则返回调用方。 */
extern void kapi_exit(int) __attribute__((noreturn));
void exit_app(int code) { kapi_exit(code); }

extern int run_aura_app(const char *, int, char **);
extern const char *sys_get_home_dir(void);
extern int sys_open(const char *, int, int);
extern long sys_read(int, void *, unsigned long);
extern int sys_close(int);

#define GLASS "run/Aura桌面2.0/glass.aua"
#define MATERIAL "run/Material桌面/material.aua"

/* 与终端 gui -1 / gui -2 对齐，0 为按上次偏好启动。 */
#ifndef DESKTOP_MODE
#define DESKTOP_MODE 0
#endif

/* 高字节为切换序号，低字节为 G 或 M。兼容已有单字节偏好文件。 */
static unsigned 读取偏好(void)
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

int main(void)
{
    unsigned 上次 = 读取偏好();
    int 材质 = DESKTOP_MODE ? DESKTOP_MODE == 2 : (上次 & 255) == 'M';
    for (;;) {
        int 结果 = run_aura_app(材质 ? MATERIAL : GLASS, 0, 0);
        if (结果 < 0) {
            if (!材质) return 结果;
            材质 = 0;
            continue;
        }
        /* 仅在设置主动写入新偏好后切换，普通退出不能误跳到旧偏好。 */
        unsigned 本次 = 读取偏好();
        if (!本次 || 本次 == 上次 || ((本次 & 255) == 'M') == 材质) return 结果;
        上次 = 本次;
        材质 = !材质;
    }
}
