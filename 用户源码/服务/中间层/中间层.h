/* ============================================================================
 * 服务/中间层/中间层.h — AuraOS 用户态通用中间层（用户态 ↔ 内核）
 * ----------------------------------------------------------------------------
 * 【定位】
 *   运行在用户态的通用 OS 支撑层：所有用户态程序（.aua 应用 / 服务 /
 *   Wine 兼容层 / 后续移植的第三方程序）都只依赖本头文件提供的语义，
 *   由本层统一落到 Aura 的内核边界上。它不依赖内核私有接口，也不往内核
 *   增加任何硬编码；内核只提供通用 syscall / 通用导出原语。
 *
 * 【边界原则（参考 POSIX/Unix 的"窄腰"经验，代码全部自写）】
 *   1. 系统调用边界是唯一通道：文件/目录/内存/时间/进程/随机 全部经
 *      aura_syscall6（syscall 指令 + Linux 兼容号表）下发；
 *      目录枚举等 syscall 面尚不完整的通用原语走契约头声明的通用内核
 *      导出符号（Aura内核接口.h 的 sys_listdir），不碰内核内部状态。
 *   2. 窗口不是内核概念：桌面窗口由用户态共享区（<家目录>/.win_share +
 *      kmalloc 共享内存）协议约定，本层只按该协议读写槽位，不修改内核。
 *   3. 统一返回值：0/非负 = 成功，负值 = 错误（尽力保持 -errno 语义）。
 *
 * 【文件组织】
 *   中间层.c      —— 内核边界（文件/目录/路径/内存/时间/进程/同步/注册）
 *   中间层窗口.c  —— 共享窗口桥（认领桌面预建窗口槽 / 提交帧 / 读事件）
 * ==========================================================================*/
#ifndef AURA_MIDDLEWARE_H
#define AURA_MIDDLEWARE_H

#include <stdint.h>
#include <stddef.h>

#define MID_VERSION "1.0.0"

/* ==================== 错误码（负值形式，与 Linux errno 同值） ==================== */
#define MID_EPERM       1
#define MID_ENOENT      2
#define MID_ESRCH       3
#define MID_EINTR       4
#define MID_EIO         5
#define MID_EBADF       9
#define MID_EAGAIN      11
#define MID_ENOMEM      12
#define MID_EACCES      13
#define MID_EFAULT      14
#define MID_EBUSY       16
#define MID_EEXIST      17
#define MID_ENOTDIR     20
#define MID_EISDIR      21
#define MID_EINVAL      22
#define MID_ENFILE      23
#define MID_EMFILE      24
#define MID_EFBIG       27
#define MID_ENOSPC      28
#define MID_EPIPE       32
#define MID_ERANGE      34
#define MID_ENOSYS      38
#define MID_ENOTEMPTY   39
#define MID_EOPNOTSUPP  95

/* ==================== open 标志 / lseek 起始 ==================== */
#define MID_O_RDONLY    0
#define MID_O_WRONLY    1
#define MID_O_RDWR      2
#define MID_O_CREAT     0100
#define MID_O_EXCL      0200
#define MID_O_TRUNC     01000
#define MID_O_APPEND    02000
#define MID_O_DIRECTORY 040000

#define MID_SEEK_SET    0
#define MID_SEEK_CUR    1
#define MID_SEEK_END    2

/* ==================== 内存映射保护/标志 ==================== */
#define MID_PROT_NONE   0
#define MID_PROT_READ   1
#define MID_PROT_WRITE  2
#define MID_PROT_EXEC   4
#define MID_MAP_SHARED    0x01
#define MID_MAP_PRIVATE   0x02
#define MID_MAP_FIXED     0x10
#define MID_MAP_ANONYMOUS 0x20

/* ============================================================================
 * 1. 文件与目录（syscall 边界）
 * ==========================================================================*/
long mid_open(const char *path, int flags, int mode);
long mid_read(int fd, void *buf, size_t n);
long mid_write(int fd, const void *buf, size_t n);
long mid_close(int fd);
long mid_lseek(int fd, int64_t off, int whence);
long mid_unlink(const char *path);
long mid_mkdir(const char *path, int mode);
long mid_rmdir(const char *path);
long mid_rename(const char *oldpath, const char *newpath);
long mid_chdir(const char *path);
long mid_getcwd(char *buf, size_t cap);
long mid_access(const char *path, int mode);
long mid_chmod(const char *path, uint32_t mode);
long mid_symlink(const char *target, const char *linkpath);
long mid_readlink(const char *path, char *buf, size_t cap);
long mid_fsync(int fd);

/* 文件状态（内核 stat 只填长度/通用模式，目录判定由本层用通用列举确认） */
typedef struct mid_stat {
    uint64_t size;
    uint32_t mode;
    uint32_t is_dir;
} mid_stat_t;

int  mid_stat(const char *path, mid_stat_t *out);
int  mid_is_dir(const char *path);              /* 1=目录 0=不是/不存在 */
int  mid_exists(const char *path);              /* 1=存在 */

/* 整文件辅助：读满/写满/追加；mid_read_file 返回读到的字节数（<=cap）或负值 */
long mid_read_file(const char *path, void *buf, size_t cap);
long mid_write_file(const char *path, const void *data, size_t len, int append);
long mid_mkdir_p(const char *path);             /* 逐级建目录，已存在视为成功 */

/* 目录枚举：内核 sys_listdir 回调式收集到动态数组（无条目数硬上限） */
#define MID_NAME_MAX 128
typedef struct mid_dirent {
    char     name[MID_NAME_MAX];
    uint32_t is_dir;
    uint32_t type;
} mid_dirent_t;

typedef struct mid_dir {
    mid_dirent_t *items;
    int count;
    int cap;
    int index;
} mid_dir_t;

int  mid_dir_open(mid_dir_t *d, const char *path);   /* 0 成功 / 负值错误 */
int  mid_dir_next(mid_dir_t *d, mid_dirent_t *out);  /* 1 有下一条 / 0 结束 */
void mid_dir_close(mid_dir_t *d);

/* 路径工具（纯字符串，不触碰内核） */
int  mid_path_join(char *out, size_t cap, const char *a, const char *b);
int  mid_path_dirname(char *out, size_t cap, const char *path);
int  mid_path_basename(char *out, size_t cap, const char *path);
int  mid_path_normalize(char *out, size_t cap, const char *path);
int  mid_path_abs(char *out, size_t cap, const char *path);
const char *mid_home(void);                          /* 家目录（内核会话路径） */
int  mid_home_path(char *out, size_t cap, const char *rel); /* 家目录 + 相对路径 */
int  mid_name_eq_ci(const char *a, const char *b);   /* 忽略大小写比较，1=相同 */

/* ============================================================================
 * 2. 内存 / 时间 / 进程 / 同步 / 随机 / 注册
 * ==========================================================================*/
void *mid_mmap(void *addr, size_t len, int prot, int flags, int fd, int64_t off);
long  mid_munmap(void *addr, size_t len);
long  mid_mprotect(void *addr, size_t len, int prot);
void *mid_brk(void *addr);
void *mid_alloc(size_t size);                        /* 用户侧堆（kmalloc 转发） */
void  mid_free(void *p);

uint64_t mid_now_ms(void);                           /* 系统时间 ms（Aura 原生时钟） */
uint64_t mid_monotonic_us(void);                     /* 高精度单调微秒 */
void     mid_sleep_ms(uint32_t ms);
long     mid_sleep_ns(uint64_t ns);
void     mid_yield(void);
long     mid_getpid(void);
long     mid_gettid(void);
long     mid_getppid(void);
long     mid_getuid(void);
long     mid_random(void *buf, size_t len);
void     mid_exit(int code) __attribute__((noreturn));

/* 阻塞同步：内核提供句柄式互斥量/条件量（通用用户态同步原语） */
typedef struct mid_mutex {
    uint32_t handle;
    int      inited;
} mid_mutex_t;

int  mid_mutex_init(mid_mutex_t *m);
int  mid_mutex_lock(mid_mutex_t *m);
int  mid_mutex_unlock(mid_mutex_t *m);
void mid_mutex_destroy(mid_mutex_t *m);

/* 服务注册（通用注册表原语，任何用户态服务都可用它发布/查找能力） */
int   mid_service_register(const char *name, void *fn);
int   mid_service_unregister(const char *name);
void *mid_service_lookup(const char *name);

/* 调试输出（走 kapi_puts/putn，不依赖 printf 格式化） */
void mid_log(const char *s);

/* ============================================================================
 * 2.5 桌面统一外观（与 Rust 侧 运行时::外观 同一套语义）
 * ----------------------------------------------------------------------------
 * 桌面是唯一外观来源：应用不硬编码主题配色，统一从这里取"桌面现在给的皮肤"。
 * theme: 0=浅色 1=深色 2=液态玻璃；玻璃主题下 bg 为透明（0），
 * 应用把窗口底色在透明处留空即可让桌面合成器的液态玻璃底板透出。
 * ==========================================================================*/
#define MID_THEME_LIGHT  0
#define MID_THEME_DARK   1
#define MID_THEME_GLASS  2

typedef struct mid_palette {
    int      theme;
    int      glass;
    uint32_t bg;        /* 窗口底色（玻璃主题 = 0 透明，交给桌面底板） */
    uint32_t panel;     /* 侧栏/工具栏/标题条 */
    uint32_t card;      /* 卡片/列表行/面板 */
    uint32_t hover;     /* 悬停/次级底 */
    uint32_t selected;  /* 选中行 */
    uint32_t text;
    uint32_t dim;
    uint32_t line;
    uint32_t accent;
    uint32_t success;
    uint32_t danger;
} mid_palette_t;

/* 读取桌面当前主题号（0/1/2；读不到文件返回 0） */
int  mid_theme(void);
/* 取桌面当前语义配色（返回 0 成功） */
int  mid_palette(mid_palette_t *out);

/* ============================================================================
 * 3. 共享窗口桥（用户态桌面窗口协议，无内核窗口代码）
 * ----------------------------------------------------------------------------
 * 桌面在启动一个外部 .aua 应用前，会先在共享区建好一个未认领的窗口槽；
 * 应用任务启动后调 mid_win_claim() 认领它，往像素缓冲画 ARGB(0xAARRGGBB)，
 * 再调 mid_win_present() 提交布局尺寸并置脏位，合成器随后把像素合到屏幕。
 * 输入事件（鼠标/键盘/滚轮）由桌面投递到槽内事件环，mid_win_poll() 读取。
 * ==========================================================================*/
#define MID_WIN_MAX          8
#define MID_WIN_EVENT_MAX    32
#define MID_WIN_TITLE_MAX    64
#define MID_WIN_NO_ID        0xFFFFFFFFu

/* 窗口状态（与共享区协议一致） */
#define MID_WIN_STATE_NORMAL    0
#define MID_WIN_STATE_MINIMIZED 1
#define MID_WIN_STATE_CLOSE_REQ 2

/* 事件类型（与桌面投递端一致） */
#define MID_EV_MOVE   1
#define MID_EV_DOWN   2
#define MID_EV_UP     3
#define MID_EV_WHEEL  4
#define MID_EV_KEY    5
#define MID_EV_LEAVE  6

typedef struct mid_event {
    uint32_t type;
    int32_t  x;
    int32_t  y;
    uint32_t data;
} mid_event_t;

typedef struct mid_window {
    int        open;
    uint32_t   id;        /* 共享区窗口号 */
    int32_t    x, y;      /* 窗口在桌面上的位置（桌面向） */
    uint32_t   w, h;      /* 客户区尺寸（像素缓冲布局尺寸） */
    uint32_t  *pixels;    /* 客户区像素（0xAARRGGBB，宽×高，行主序） */
    void      *region;    /* 共享区基址（不透明，供内部使用） */
} mid_window_t;

/* 取共享区并发布/校验会合地址；成功返回 1 */
int mid_win_region_open(void **region_out);

/* 认领桌面为本应用预建的窗口槽（1=成功 0=无可用槽） */
int mid_win_claim(mid_window_t *win);

/* 重新同步槽几何/像素（桌面拖动缩放后调用；1=尺寸有变，0=未变，<0=失效） */
int mid_win_refresh(mid_window_t *win);

/* 提交一帧：更新内容布局尺寸并置脏位（返回 1 成功） */
int mid_win_present(mid_window_t *win, uint32_t layout_w, uint32_t layout_h);

/* 读取一个输入事件（1=有事件 0=无） */
int mid_win_poll(mid_window_t *win, mid_event_t *ev);

/* 读取窗口状态（正常/最小化/请求关闭） */
uint32_t mid_win_state(const mid_window_t *win);

/* 主动请求关闭（置状态=请求关闭，合成器下一帧回收槽；1 成功） */
int mid_win_close(mid_window_t *win);

#endif /* AURA_MIDDLEWARE_H */
