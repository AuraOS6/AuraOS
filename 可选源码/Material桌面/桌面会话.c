/* 上一个桌面退出并回收后再装载下一个，普通退出则返回调用方。 */
extern void kapi_exit(int) __attribute__((noreturn));
void exit_app(int code) { kapi_exit(code); }

extern int run_aura_app(const char *, int, char **);
extern const char *sys_get_home_dir(void);
extern int sys_open(const char *, int, int);
extern long sys_read(int, void *, unsigned long);
extern int sys_close(int);

#include "../../用户源码/桌面会话.h"

#if !defined(DESKTOP_MODE) || DESKTOP_MODE < 0 || DESKTOP_MODE > 2
#error "DESKTOP_MODE must be 0 (resume), 1 (Aura) or 2 (Material)"
#endif

int main(void)
{
    return 运行桌面会话(DESKTOP_MODE);
}
