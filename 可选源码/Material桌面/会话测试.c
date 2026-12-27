/* 宿主单元测试，使用内存偏好和模拟加载器验证首个程序及切换顺序。 */
#include <assert.h>
#include <string.h>

static unsigned char 偏好[3];
static int 长度, 次数, 切换, 加载失败;
static char 记录[4];

static const char *sys_get_home_dir(void) { return "/usr/root"; }
static int sys_open(const char *路径, int 标志, int 权限)
{
    (void)标志;
    (void)权限;
    assert(strcmp(路径, "/usr/root/desktop-style.cfg") == 0);
    return 长度 ? 1 : -1;
}
static long sys_read(int fd, void *数据, unsigned long 上限)
{
    assert(fd == 1 && 上限 >= (unsigned)长度);
    memcpy(数据, 偏好, 长度);
    return 长度;
}
static int sys_close(int fd) { return fd == 1 ? 0 : -1; }
static int run_aura_app(const char *路径, int argc, char **argv)
{
    assert(argc == 0 && !argv && 次数 < 3);
    if (!strcmp(路径, "run/Aura桌面2.0/Aura桌面2.0.aua")) 记录[次数++] = 'G';
    else {
        assert(!strcmp(路径, "run/Material桌面/Material桌面.aua"));
        记录[次数++] = 'M';
        if (加载失败) return -1;
    }
    if (次数 == 1 && 切换) {
        偏好[0] = 记录[0] == 'G' ? 'M' : 'G';
        偏好[1]++;
        长度 = 2;
    }
    return 0;
}

#include "../../用户源码/桌面会话.h"

static void 检查(int 模式, const char *预期)
{
    次数 = 0;
    memset(记录, 0, sizeof(记录));
    assert(运行桌面会话(模式) == 0);
    assert(strcmp(记录, 预期) == 0);
}

int main(void)
{
    检查(0, "G");
    偏好[0] = 'M';
    长度 = 1;
    检查(1, "G");
    检查(0, "M");
    长度 = 2;
    偏好[1] = 255;
    检查(1, "G");
    切换 = 1;
    检查(1, "GM"); /* 偏好仍为 M，只有序号发生了变化。 */
    检查(2, "MG");
    切换 = 0;
    检查(2, "M");
    检查(0, "G");
    长度 = 3;
    偏好[0] = 'M';
    检查(0, "G");
    长度 = 2;
    加载失败 = 1;
    检查(0, "MG");
    return 0;
}
