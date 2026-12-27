/* 桌面会话只运行一个宿主。子进程退出后交还给 init 循环，避免嵌套桌面。 */
extern void kapi_exit(int) __attribute__((noreturn));
void exit_app(int code) { kapi_exit(code); }

extern int run_aura_app(const char *, int, char **);
extern const char *sys_get_home_dir(void);
extern int sys_open(const char *, int, int);
extern long sys_read(int, void *, unsigned long);
extern int sys_close(int);

#define DESKTOP "run/Aura图形引擎2.0/"
#define GLASS DESKTOP "Aura图形引擎2.0.aua"
#define MATERIAL DESKTOP "material.aua"

static int 选择材质桌面(void)
{
    const char *家 = sys_get_home_dir();
    const char 后缀[] = "/desktop-style.cfg";
    char 路径[256], 数据[2];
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
    return n == 1 && 数据[0] == 'M';
}

int main(void)
{
    /* 配置只允许选择两个已打包的固定入口，不接受可执行路径。 */
    if (选择材质桌面() && run_aura_app(MATERIAL, 0, 0) >= 0) return 0;
    return run_aura_app(GLASS, 0, 0);
}
