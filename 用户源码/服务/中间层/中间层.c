/* ============================================================================
 * 服务/中间层/中间层.c — AuraOS 用户态通用中间层（内核边界实现）
 * ----------------------------------------------------------------------------
 * 本文件不修改内核，只做两件事：
 *   ① 把 Aura 的 Linux 兼容 syscall 号（AuraABI.h / ulinux.h 的单一权威号表）
 *      封装成稳定的 mid_* 语义；
 *   ② 对 syscall 面尚不完整的通用原语（目录枚举），使用契约头
 *      Aura内核接口.h 已声明的通用导出符号 sys_listdir，不触碰内核内部状态。
 *
 * 编译环境约束（见 用户源码/Makefile）：freestanding、禁浮点/SSE、-mcmodel=large、
 *   不能用标准库头以外的东西。字符串/内存函数由 libc/ulib.c 提供，kmalloc/kfree
 *   由 libc/usys.c 提供（用户侧堆，经 kapi_kmalloc 转发）。
 * ==========================================================================*/
#include "中间层.h"
#include "../../libc/ulib.h"
#include "../../libc/ulinux.h"

/* 无浮点的纳秒时间结构（与内核对 timespec 的读取布局一致：两个 64 位整数） */
struct mid_timespec {
    int64_t tv_sec;
    int64_t tv_nsec;
};

/* 内核 stat64 的本地镜像（布局见 内核源码/Aura内核/aura加载器.c:linux_stat64） */
struct mid_kstat64 {
    uint64_t st_dev;
    uint64_t st_ino;
    uint64_t st_nlink;
    uint32_t st_mode;
    uint32_t st_uid;
    uint32_t st_gid;
    uint32_t __pad0;
    uint64_t st_rdev;
    int64_t  st_size;
    int64_t  st_blksize;
    int64_t  st_blocks;
    int64_t  st_atime;
    int64_t  st_atime_nsec;
    int64_t  st_mtime;
    int64_t  st_mtime_nsec;
    int64_t  st_ctime;
    int64_t  st_ctime_nsec;
    int64_t  __unused[3];
};

/* 高精度单调时钟（内核导出表登记的平台原语，通用导出符号） */
extern uint64_t platform_get_time_us(void);
/* 只读服务查找（内核导出表登记的通用原语；注册走 kapi_svc_register） */
extern void *svc_lookup(const char *name);

/* ==================== 输出 ==================== */
void mid_log(const char *s) {
    if (s) kapi_puts(s);
}

/* ==================== 文件 ==================== */
long mid_open(const char *path, int flags, int mode) {
    if (!path) return -(long)MID_EINVAL;
    return lx_raw3(LX_open, (long)path, (long)flags, (long)mode);
}
long mid_read(int fd, void *buf, size_t n) {
    if (!buf && n) return -(long)MID_EFAULT;
    return lx_raw3(LX_read, (long)fd, (long)buf, (long)n);
}
long mid_write(int fd, const void *buf, size_t n) {
    if (!buf && n) return -(long)MID_EFAULT;
    return lx_raw3(LX_write, (long)fd, (long)buf, (long)n);
}
long mid_close(int fd) {
    return lx_raw1(LX_close, (long)fd);
}
long mid_lseek(int fd, int64_t off, int whence) {
    return lx_raw3(LX_lseek, (long)fd, (long)off, (long)whence);
}
long mid_unlink(const char *path) {
    if (!path) return -(long)MID_EINVAL;
    return lx_raw3(LX_unlink, (long)path, 0, 0);
}
long mid_mkdir(const char *path, int mode) {
    if (!path) return -(long)MID_EINVAL;
    return lx_raw3(LX_mkdir, (long)path, (long)mode, 0);
}
long mid_rmdir(const char *path) {
    if (!path) return -(long)MID_EINVAL;
    return lx_raw3(LX_rmdir, (long)path, 0, 0);
}
long mid_rename(const char *oldpath, const char *newpath) {
    if (!oldpath || !newpath) return -(long)MID_EINVAL;
    return lx_raw3(LX_rename, (long)oldpath, (long)newpath, 0);
}
long mid_chdir(const char *path) {
    if (!path) return -(long)MID_EINVAL;
    return lx_raw3(LX_chdir, (long)path, 0, 0);
}
long mid_getcwd(char *buf, size_t cap) {
    if (!buf || cap == 0) return -(long)MID_EINVAL;
    return lx_raw3(LX_getcwd, (long)buf, (long)cap, 0);
}
long mid_access(const char *path, int mode) {
    if (!path) return -(long)MID_EINVAL;
    return lx_raw3(LX_access, (long)path, (long)mode, 0);
}
long mid_chmod(const char *path, uint32_t mode) {
    if (!path) return -(long)MID_EINVAL;
    return lx_raw3(LX_chmod, (long)path, (long)mode, 0);
}
long mid_symlink(const char *target, const char *linkpath) {
    if (!target || !linkpath) return -(long)MID_EINVAL;
    return lx_raw3(LX_symlink, (long)target, (long)linkpath, 0);
}
long mid_readlink(const char *path, char *buf, size_t cap) {
    if (!path || !buf || cap == 0) return -(long)MID_EINVAL;
    return lx_raw3(LX_readlink, (long)path, (long)buf, (long)cap);
}
long mid_fsync(int fd) {
    return lx_raw3(LX_fsync, (long)fd, 0, 0);
}

/* ==================== 目录枚举（通用导出原语 sys_listdir） ==================== */
static void mid_dir_noop_cb(const char *name, bool is_dir, void *arg) {
    (void)name; (void)is_dir; (void)arg;
}

int mid_is_dir(const char *path) {
    if (!path || !*path) return 0;
    return sys_listdir(path, mid_dir_noop_cb, NULL) == 0 ? 1 : 0;
}

int mid_exists(const char *path) {
    if (!path || !*path) return 0;
    struct mid_kstat64 k;
    memset(&k, 0, sizeof(k));
    if (lx_raw3(LX_stat, (long)path, (long)&k, 0) >= 0) return 1;
    return mid_is_dir(path);
}

int mid_stat(const char *path, mid_stat_t *out) {
    if (!path || !out) return -MID_EINVAL;
    struct mid_kstat64 k;
    memset(&k, 0, sizeof(k));
    long r = lx_raw3(LX_stat, (long)path, (long)&k, 0);
    int dir = mid_is_dir(path);
    if (r < 0 && !dir) return (int)r;
    out->size   = (uint64_t)(k.st_size > 0 ? k.st_size : 0);
    out->mode   = k.st_mode;
    out->is_dir = (uint32_t)dir;
    return 0;
}

long mid_read_file(const char *path, void *buf, size_t cap) {
    if (!path || (!buf && cap)) return -(long)MID_EINVAL;
    long fd = mid_open(path, MID_O_RDONLY, 0);
    if (fd < 0) return fd;
    size_t total = 0;
    while (total < cap) {
        long n = mid_read((int)fd, (unsigned char *)buf + total, cap - total);
        if (n < 0) { mid_close((int)fd); return n; }
        if (n == 0) break;
        total += (size_t)n;
    }
    mid_close((int)fd);
    return (long)total;
}

long mid_write_file(const char *path, const void *data, size_t len, int append) {
    if (!path || (!data && len)) return -(long)MID_EINVAL;
    int flags = MID_O_WRONLY | MID_O_CREAT | (append ? MID_O_APPEND : MID_O_TRUNC);
    long fd = mid_open(path, flags, 0644);
    if (fd < 0) return fd;
    size_t off = 0;
    while (off < len) {
        long n = mid_write((int)fd, (const unsigned char *)data + off, len - off);
        if (n <= 0) { mid_close((int)fd); return -(long)MID_EIO; }
        off += (size_t)n;
    }
    mid_close((int)fd);
    return (long)off;
}

long mid_mkdir_p(const char *path) {
    if (!path || !*path) return -(long)MID_EINVAL;
    char tmp[320];
    size_t n = strlen(path);
    if (n >= sizeof(tmp)) return -(long)MID_ERANGE;
    memcpy(tmp, path, n + 1);
    /* 去尾斜杠（根除外） */
    while (n > 1 && tmp[n - 1] == '/') tmp[--n] = '\0';
    long last = 0;
    for (size_t i = 1; i < n; i++) {
        if (tmp[i] == '/') {
            tmp[i] = '\0';
            long r = mid_mkdir(tmp, 0755);
            /* 0=新建成功；-2/-17=已存在（本内核 mkdir 命中旧目录返回 -2） */
            if (r != 0 && r != -2 && r != -(long)MID_EEXIST) {
                if (!mid_is_dir(tmp)) { last = (r < 0) ? r : -(long)MID_EIO; tmp[i] = '/'; return last; }
            }
            tmp[i] = '/';
        }
    }
    long r = mid_mkdir(tmp, 0755);
    if (r == 0 || r == -2 || r == -(long)MID_EEXIST) return 0;
    if (mid_is_dir(tmp)) return 0;
    return r;
}

/* ---- 目录收集回调：动态扩容（计数无固定上限） ---- */
static void mid_dir_collect_cb(const char *name, bool is_dir, void *arg);

static int mid_dir_add(mid_dir_t *d, const char *name, int is_dir) {
    if (!name || !name[0]) return 0;
    if (name[0] == '.' && (name[1] == '\0' || (name[1] == '.' && name[2] == '\0'))) return 0;
    if (d->count >= d->cap) {
        int ncap = (d->cap > 0) ? d->cap * 2 : 16;
        mid_dirent_t *ni = (mid_dirent_t *)kmalloc((size_t)ncap * sizeof(mid_dirent_t), GFP_KERNEL);
        if (!ni) return -1;
        if (d->items && d->count > 0)
            memcpy(ni, d->items, (size_t)d->count * sizeof(mid_dirent_t));
        if (d->items) kfree(d->items);
        d->items = ni;
        d->cap = ncap;
    }
    mid_dirent_t *e = &d->items[d->count];
    size_t n = 0;
    while (name[n] && n + 1 < MID_NAME_MAX) { e->name[n] = name[n]; n++; }
    e->name[n] = '\0';
    e->is_dir = is_dir ? 1u : 0u;
    e->type = is_dir ? 4u : 8u;
    d->count++;
    return 0;
}

static void mid_dir_collect_cb(const char *name, bool is_dir, void *arg) {
    mid_dir_t *d = (mid_dir_t *)arg;
    if (!d) return;
    (void)mid_dir_add(d, name, is_dir ? 1 : 0);
}

int mid_dir_open(mid_dir_t *d, const char *path) {
    if (!d) return -MID_EINVAL;
    memset(d, 0, sizeof(*d));
    if (!path || !*path) return -MID_EINVAL;
    if (sys_listdir(path, mid_dir_collect_cb, d) != 0) {
        if (d->items) { kfree(d->items); d->items = NULL; }
        d->count = d->cap = 0;
        return -MID_ENOENT;
    }
    d->index = 0;
    return 0;
}

int mid_dir_next(mid_dir_t *d, mid_dirent_t *out) {
    if (!d || !out) return -MID_EINVAL;
    if (d->index >= d->count) return 0;
    *out = d->items[d->index++];
    return 1;
}

void mid_dir_close(mid_dir_t *d) {
    if (!d) return;
    if (d->items) kfree(d->items);
    memset(d, 0, sizeof(*d));
}

/* ==================== 路径工具 ==================== */
int mid_path_join(char *out, size_t cap, const char *a, const char *b) {
    if (!out || cap == 0) return -(int)MID_EINVAL;
    if (!a) a = "";
    if (!b) b = "";
    if (b[0] == '/') {
        size_t n = strlen(b);
        if (n + 1 > cap) return -(int)MID_ERANGE;
        memcpy(out, b, n + 1);
        return 0;
    }
    size_t na = strlen(a);
    while (na > 1 && a[na - 1] == '/') na--;
    size_t nb = strlen(b);
    int need_slash = (na > 0 && a[na - 1] != '/');
    if (na + (size_t)need_slash + nb + 1 > cap) return -(int)MID_ERANGE;
    size_t o = 0;
    memcpy(out, a, na); o = na;
    if (need_slash) out[o++] = '/';
    memcpy(out + o, b, nb + 1);
    if (o == 0) { out[0] = '.'; out[1] = '\0'; }
    return 0;
}

int mid_path_basename(char *out, size_t cap, const char *path) {
    if (!out || cap == 0) return -(int)MID_EINVAL;
    if (!path) path = "";
    size_t n = strlen(path);
    while (n > 1 && path[n - 1] == '/') n--;
    size_t start = n;
    while (start > 0 && path[start - 1] != '/') start--;
    size_t len = n - start;
    if (len + 1 > cap) return -(int)MID_ERANGE;
    memcpy(out, path + start, len);
    out[len] = '\0';
    return 0;
}

int mid_path_dirname(char *out, size_t cap, const char *path) {
    if (!out || cap == 0) return -(int)MID_EINVAL;
    if (!path || !path[0]) { if (cap < 2) return -(int)MID_ERANGE; out[0] = '.'; out[1] = '\0'; return 0; }
    size_t n = strlen(path);
    while (n > 1 && path[n - 1] == '/') n--;
    size_t cut = n;
    while (cut > 0 && path[cut - 1] != '/') cut--;
    if (cut == 0) { if (cap < 2) return -(int)MID_ERANGE; out[0] = '.'; out[1] = '\0'; return 0; }
    while (cut > 1 && path[cut - 1] == '/') cut--;
    if (cut + 1 > cap) return -(int)MID_ERANGE;
    memcpy(out, path, cut);
    out[cut] = '\0';
    if (out[0] == '\0') { out[0] = '/'; out[1] = '\0'; }
    return 0;
}

int mid_path_normalize(char *out, size_t cap, const char *path) {
    if (!out || cap == 0) return -(int)MID_EINVAL;
    if (!path || !path[0]) { if (cap < 2) return -(int)MID_ERANGE; out[0] = '.'; out[1] = '\0'; return 0; }
    int abs = (path[0] == '/');
    size_t o = 0;
    if (abs) { if (cap < 2) return -(int)MID_ERANGE; out[o++] = '/'; }
    const char *p = path;
    while (*p) {
        while (*p == '/') p++;
        if (!*p) break;
        const char *s = p;
        while (*p && *p != '/') p++;
        size_t len = (size_t)(p - s);
        if (len == 1 && s[0] == '.') continue;
        int keep_dotdot = 1;
        if (len == 2 && s[0] == '.' && s[1] == '.') {
            /* 退一级：绝对路径到根为止；相对路径若上一段已是 ".." 或没有可退段则保留 ".." */
            size_t k = o;
            if (abs) { while (k > 1 && out[k - 1] == '/') k--; }
            else     { while (k > 0 && out[k - 1] == '/') k--; }
            size_t seg = k;
            while (seg > (abs ? 1u : 0u) && out[seg - 1] != '/') seg--;
            size_t seg_len = k - seg;
            int is_dd = (seg_len == 2 && out[seg] == '.' && out[seg + 1] == '.');
            if (k > (abs ? 1u : 0u) && !is_dd) {
                o = seg;
                if (o > (abs ? 1u : 0u) && out[o - 1] == '/') o--;
                while (o > (abs ? 1u : 0u) && out[o - 1] == '/') o--;
                if (o == 0 && abs) o = 1;
                keep_dotdot = 0;
            } else if (abs) {
                keep_dotdot = 0;   /* 已在根：忽略多余的 ".." */
            }
        }
        if (!keep_dotdot) continue;
        /* 普通段，或相对路径需要保留的 ".." 段 */
        size_t extra = (o > 0 && out[o - 1] != '/') ? 1u : 0u;
        if (o + extra + len + 1 > cap) return -(int)MID_ERANGE;
        if (extra) out[o++] = '/';
        memcpy(out + o, s, len);
        o += len;
    }
    if (o == 0) { out[o++] = '.'; }
    out[o] = '\0';
    return 0;
}

int mid_path_abs(char *out, size_t cap, const char *path) {
    if (!out || cap == 0 || !path) return -(int)MID_EINVAL;
    if (path[0] == '/') return mid_path_normalize(out, cap, path);
    char cwd[256];
    if (mid_getcwd(cwd, sizeof(cwd)) < 0) { cwd[0] = '/'; cwd[1] = '\0'; }
    char tmp[512];
    if (mid_path_join(tmp, sizeof(tmp), cwd, path) != 0) return -(int)MID_ERANGE;
    return mid_path_normalize(out, cap, tmp);
}

const char *mid_home(void) {
    const char *h = sys_get_home_dir();
    if (!h || !h[0]) return "/";
    return h;
}

int mid_home_path(char *out, size_t cap, const char *rel) {
    return mid_path_join(out, cap, mid_home(), rel ? rel : "");
}

int mid_name_eq_ci(const char *a, const char *b) {
    if (!a || !b) return 0;
    for (;;) {
        unsigned char ca = (unsigned char)*a++;
        unsigned char cb = (unsigned char)*b++;
        if (ca >= 'A' && ca <= 'Z') ca = (unsigned char)(ca - 'A' + 'a');
        if (cb >= 'A' && cb <= 'Z') cb = (unsigned char)(cb - 'A' + 'a');
        if (ca != cb) return 0;
        if (ca == 0) return 1;
    }
}

/* ==================== 内存 ==================== */
void *mid_mmap(void *addr, size_t len, int prot, int flags, int fd, int64_t off) {
    long r = lx_raw6(LX_mmap, (long)addr, (long)len, (long)prot, (long)flags, (long)fd, (long)off);
    return (void *)r;
}
long mid_munmap(void *addr, size_t len) {
    return lx_raw3(LX_munmap, (long)addr, (long)len, 0);
}
long mid_mprotect(void *addr, size_t len, int prot) {
    return lx_raw3(LX_mprotect, (long)addr, (long)len, (long)prot);
}
void *mid_brk(void *addr) {
    return (void *)lx_raw1(LX_brk, (long)addr);
}
void *mid_alloc(size_t size) {
    if (size == 0) return NULL;
    return kmalloc(size, GFP_KERNEL);
}
void mid_free(void *p) {
    if (p) kfree(p);
}

/* ==================== 时间 / 进程 / 随机 ==================== */
uint64_t mid_now_ms(void) {
    return kapi_gettime_ms();
}
uint64_t mid_monotonic_us(void) {
    return platform_get_time_us();
}
void mid_sleep_ms(uint32_t ms) {
    kapi_msleep(ms);
}
long mid_sleep_ns(uint64_t ns) {
    struct mid_timespec ts;
    ts.tv_sec  = (int64_t)(ns / 1000000000ULL);
    ts.tv_nsec = (int64_t)(ns % 1000000000ULL);
    return lx_raw3(LX_nanosleep, (long)&ts, 0, 0);
}
void mid_yield(void) {
    (void)lx_raw0(LX_sched_yield);
}
long mid_getpid(void)  { return lx_raw0(LX_getpid); }
long mid_gettid(void)  { return lx_raw0(LX_gettid); }
long mid_getppid(void) { return lx_raw0(LX_getppid); }
long mid_getuid(void)  { return lx_raw0(LX_getuid); }
long mid_random(void *buf, size_t len) {
    if (!buf) return -(long)MID_EINVAL;
    return lx_raw3(LX_getrandom, (long)buf, (long)len, 0);
}
void mid_exit(int code) {
    (void)lx_raw1(LX_exit_group, (long)code);
    for (;;) __asm__ __volatile__("pause");
}

/* ==================== 阻塞同步（内核句柄式互斥量） ==================== */
int mid_mutex_init(mid_mutex_t *m) {
    if (!m) return -MID_EINVAL;
    m->handle = kapi_mutex_create();
    m->inited = (m->handle != 0) ? 1 : 0;
    return m->inited ? 0 : -MID_ENOMEM;
}
int mid_mutex_lock(mid_mutex_t *m) {
    if (!m || !m->inited) return -MID_EINVAL;
    return kapi_mutex_lock(m->handle);
}
int mid_mutex_unlock(mid_mutex_t *m) {
    if (!m || !m->inited) return -MID_EINVAL;
    return kapi_mutex_unlock(m->handle);
}
void mid_mutex_destroy(mid_mutex_t *m) {
    if (!m) return;
    if (m->inited) kapi_mutex_destroy(m->handle);
    m->handle = 0;
    m->inited = 0;
}

/* ==================== 桌面统一外观（读 <家目录>/settings.json） ==================== */
/* 从 JSON 文本里取 "key": 后的十进制整数；找不到返回 -1。 */
static int mid_json_uint(const char *src, size_t len, const char *key) {
    size_t kl = 0;
    while (key[kl]) kl++;
    for (size_t i = 0; i + kl < len; i++) {
        if (src[i] != '"') continue;
        if (memcmp(src + i + 1, key, kl) != 0) continue;
        if (src[i + 1 + kl] != '"') continue;
        size_t j = i + 1 + kl + 1;
        while (j < len && (src[j] == ' ' || src[j] == '\t')) j++;
        if (j >= len || src[j] != ':') continue;
        j++;
        while (j < len && (src[j] == ' ' || src[j] == '\t')) j++;
        int v = 0, any = 0;
        while (j < len && src[j] >= '0' && src[j] <= '9') {
            if (v < 100000) v = v * 10 + (src[j] - '0');
            j++; any = 1;
        }
        return any ? v : -1;
    }
    return -1;
}

static int mid_read_settings(int *theme_out, int *accent_out) {
    char path[300];
    if (mid_home_path(path, sizeof(path), "/settings.json") != 0) return -1;
    char buf[1024];
    long n = mid_read_file(path, buf, sizeof(buf));
    if (n <= 0) return -1;
    int th = mid_json_uint(buf, (size_t)n, "theme");
    int ac = mid_json_uint(buf, (size_t)n, "accent");
    if (theme_out) *theme_out = (th < 0) ? 0 : (th > 2 ? 2 : th);
    if (accent_out) *accent_out = (ac < 0) ? 0 : (ac > 5 ? 5 : ac);
    return 0;
}

int mid_theme(void) {
    int th = 0, ac = 0;
    if (mid_read_settings(&th, &ac) != 0) return MID_THEME_LIGHT;
    return th;
}

int mid_palette(mid_palette_t *out) {
    if (!out) return -MID_EINVAL;
    int th = 0, ac = 0;
    if (mid_read_settings(&th, &ac) != 0) { th = 0; ac = 0; }
    static const uint32_t accents[6] = {
        0xFF3584E4u, 0xFFE0413Eu, 0xFF2DA44Eu, 0xFF8B5CF6u, 0xFFD4A017u, 0xFFE8682Cu
    };
    uint32_t accent = accents[ac < 0 ? 0 : (ac > 5 ? 5 : ac)];
    out->theme = th;
    out->accent = accent;
    if (th == 0) {
        out->glass = 0;
        out->bg = 0xFFF4F7FCu; out->panel = 0xFFE8ECF3u; out->card = 0xFFFFFFFFu;
        out->hover = 0xFFE0E8F4u; out->selected = 0xFFD2E4F8u;
        out->text = 0xFF181C26u; out->dim = 0xFF545E70u; out->line = 0xFFCED6E2u;
        out->success = 0xFF2DA44Eu; out->danger = 0xFFD93025u;
    } else if (th == 1) {
        out->glass = 0;
        out->bg = 0xFF181C26u; out->panel = 0xFF1C222Eu; out->card = 0xFF262D3Cu;
        out->hover = 0xFF343E52u; out->selected = 0xFF2E5C96u;
        out->text = 0xFFEEF2F8u; out->dim = 0xFFA0ACBEu; out->line = 0xFF3C465Au;
        out->success = 0xFF3DDC84u; out->danger = 0xFFE0413Eu;
    } else {
        out->glass = 1;
        out->bg = 0x00000000u; /* 透明：桌面合成器的液态玻璃底板透出 */
        out->panel = 0xFF161C2Au; out->card = 0xFF20293Au;
        out->hover = 0xFF2E3C54u; out->selected = 0xFF345482u;
        out->text = 0xFFF3F7FDu; out->dim = 0xFFB0BCD0u; out->line = 0xFF465670u;
        out->success = 0xFF3DDC84u; out->danger = 0xFFE0413Eu;
    }
    return 0;
}

/* ==================== 服务注册 ==================== */
int mid_service_register(const char *name, void *fn) {
    if (!name || !fn) return -MID_EINVAL;
    return kapi_svc_register(name, fn);
}
int mid_service_unregister(const char *name) {
    if (!name) return -MID_EINVAL;
    return kapi_svc_unregister(name);
}
void *mid_service_lookup(const char *name) {
    if (!name) return NULL;
    return svc_lookup(name);
}
