/* ============================================================================
 * 服务/包管理器/包管理器.c — AuraOS 包管理器（命令行前端）
 * ----------------------------------------------------------------------------
 * .aua 既是 AuraOS 的应用格式，也是安装包（相当于 Windows 的 exe / Debian 的 deb）。
 * 本程序是它的【命令行前端】；双击弹图形安装向导属于后续阶段，两者共用同一套
 * 安装落位规则（见下）。
 *
 * 安装落位（由桌面扫描规则决定，不能改）：
 *     /run/<包名>/<包名>.aua        ← 桌面只认"目录名 == 包文件名"的应用目录
 *     /usr/root/zm/<显示名>.desktop ← 桌面图标（hidden=1 的内部组件不写）
 * 包名取【包文件名去 .aua】，例如 计算器.aua → /run/计算器/计算器.aua。
 *
 * 用法：
 *     pkg install <包路径>   安装
 *     pkg remove  <包名>     卸载（包名 = 安装目录名，如 计算器）
 *     pkg list               列出已安装
 *     pkg info    <包路径>   查看包头元数据
 *
 * 运行方式：终端内置命令 pkg 同步加载 run/aura系统服务/包管理器/包管理器.aua（就是本包），
 *   于是 main 拿到的是 {"pkg","install","<路径>"}。
 * 输出走 libc printf → kapi_putn → AURA_SYS_PUTN（与终端同一条显示通道）。
 * ==========================================================================*/
#include "../../libc/ulib.h"        /* libc + 内核接口契约(类型/常量/sys_* 原型) */

/* 安装根目录与桌面快捷方式目录（VFS 根相对路径，可不带前导 '/'） */
#define RUN_ROOT      "run"
#define SHORTCUT_DIR  "usr/root/zm"
#define PATH_CAP      320

/* ---------------------------------------------------------------------------
 * 包头元数据解析
 * 头部 12 字节: "AURA" | ver(u8) | meta_len(u32 LE) | 3B 保留
 * 元数据正文:   key=value;...   （';' 与 '\n' 都是分隔符）
 * 键不存在返回 0。
 * -------------------------------------------------------------------------*/
/* 包头魔数："AURA"=应用执行包， "AURP"=归档安装包（AURP）。*/
static int is_aua_magic(const char *buf) {
    return buf && buf[0] == 'A' && buf[1] == 'U' && buf[2] == 'R'
        && (buf[3] == 'A' || buf[3] == 'P');
}
static int is_archive_pkg(const char *buf) {
    return buf && buf[0] == 'A' && buf[1] == 'U' && buf[2] == 'R' && buf[3] == 'P';
}

static unsigned int meta_len_of(const char *buf) {
    return (unsigned int)(unsigned char)buf[5]
         | ((unsigned int)(unsigned char)buf[6] << 8)
         | ((unsigned int)(unsigned char)buf[7] << 16)
         | ((unsigned int)(unsigned char)buf[8] << 24);
}

static unsigned int rd_le16(const unsigned char *p) {
    return (unsigned int)p[0] | ((unsigned int)p[1] << 8);
}
static unsigned int rd_le32(const unsigned char *p) {
    return (unsigned int)p[0] | ((unsigned int)p[1] << 8)
         | ((unsigned int)p[2] << 16) | ((unsigned int)p[3] << 24);
}

/* 归档内相对路径安全校验：非空、非绝对、无 '\\'、无 '.'/'..' 段。 */
static int rel_path_safe(const char *p, int n) {
    if (n <= 0 || p[0] == '/' || p[n - 1] == '/') return 0;
    int start = 0;
    for (int i = 0; i <= n; i++) {
        if (i < n && p[i] == '\\') return 0;
        if (i == n || p[i] == '/') {
            int len = i - start;
            if (len == 0) return 0;
            if (len == 1 && p[start] == '.') return 0;
            if (len == 2 && p[start] == '.' && p[start + 1] == '.') return 0;
            start = i + 1;
        }
    }
    return 1;
}

static int meta_get(const char *buf, long sz, const char *key, char *out, int outsz) {
    if (!buf || sz < 12 || !out || outsz <= 1) return 0;
    if (!is_aua_magic(buf)) return 0;
    unsigned int mlen = meta_len_of(buf);
    if (mlen > (unsigned int)(sz - 12)) mlen = (unsigned int)(sz - 12);
    if (mlen >= 512) mlen = 511;
    char meta[512];
    memcpy(meta, buf + 12, mlen);
    meta[mlen] = '\0';
    for (unsigned int i = 0; i < mlen; i++) if (meta[i] == ';') meta[i] = '\n';

    int klen = (int)strlen(key);
    for (char *line = meta; line && *line; ) {
        char *nl = strchr(line, '\n');
        if (nl) *nl = '\0';
        char *eq = strchr(line, '=');
        if (eq && (int)(eq - line) == klen && strncmp(line, key, (size_t)klen) == 0) {
            const char *v = eq + 1;
            while (*v == ' ' || *v == '\t') v++;
            int n = 0;
            while (v[n] && n < outsz - 1) { out[n] = v[n]; n++; }
            while (n > 0 && (out[n - 1] == ' ' || out[n - 1] == '\t')) n--;
            out[n] = '\0';
            return 1;
        }
        if (!nl) break;
        line = nl + 1;
    }
    return 0;
}

/* ---------------------------------------------------------------------------
 * 文件读写（整包读入内存 / 整段写出）
 * -------------------------------------------------------------------------*/
static int read_file_all(const char *path, char **out, long *out_sz) {
    int fd = sys_open(path, O_RDONLY, 0);
    if (fd < 0) return (int)fd;                       /* 负 errno，-2 = 不存在 */
    long sz = (long)sys_lseek(fd, 0, 2);              /* SEEK_END */
    if (sz <= 0) { sys_close(fd); return -1; }
    sys_lseek(fd, 0, 0);                              /* SEEK_SET */
    char *buf = kmalloc((size_t)sz, GFP_KERNEL);
    if (!buf) { sys_close(fd); return -1; }
    long rd = 0;
    while (rd < sz) {
        long n = sys_read(fd, buf + rd, (size_t)(sz - rd));
        if (n <= 0) break;
        rd += n;
    }
    sys_close(fd);
    if (rd != sz) { kfree(buf); return -1; }
    *out = buf;
    *out_sz = sz;
    return 0;
}

/* 只读包头（≤4KB）到调用方栈缓冲：list/info/remove 只需要元数据，不必整包读入。
 * 返回读到的字节数（0 或负 = 失败），total 返回文件总大小。 */
#define META_RD 4096
/* 安装用的整包暂存：放 BSS 静态区（应用镜像内、必定可写），
 * 不再走 kmalloc 大块分配——早期 list 返回 0 就是大块分配/整包读不可靠导致。 */
#define PKG_MAX (4 * 1024 * 1024)
static unsigned char g_pkg_buf[PKG_MAX];

static int read_header(const char *path, char *out, int cap, long *total) {
    int fd = sys_open(path, O_RDONLY, 0);
    if (fd < 0) return (int)fd;
    long sz = (long)sys_lseek(fd, 0, 2);              /* SEEK_END */
    if (sz <= 0) { sys_close(fd); return -1; }
    sys_lseek(fd, 0, 0);                              /* SEEK_SET */
    int want = cap - 1;
    if (sz < want) want = (int)sz;
    long rd = 0;
    while (rd < want) {
        long n = sys_read(fd, out + rd, (size_t)(want - rd));
        if (n <= 0) break;
        rd += n;
    }
    sys_close(fd);
    out[rd] = '\0';
    if (total) *total = sz;
    return (int)rd;
}

static int write_file_all(const char *path, const void *data, long len) {
    int cr = sys_create_file(path);
    if (cr != 0 && cr != -2) return -1;               /* -2 = 已存在，可覆盖 */
    int fd = sys_open(path, O_WRONLY | O_TRUNC, 0644);
    if (fd < 0) return -1;
    long wr = 0;
    while (wr < len) {
        long n = sys_write(fd, (const char *)data + wr, (size_t)(len - wr));
        if (n <= 0) { sys_close(fd); return -1; }
        wr += n;
    }
    sys_close(fd);
    return (wr == len) ? 0 : -1;
}

/* 逐级建目录（sys_mkdir 一次一层；已存在返回 -2，视为成功） */
static int mkdirs(const char *path) {
    char tmp[PATH_CAP];
    snprintf(tmp, sizeof(tmp), "%s", path);
    for (char *p = tmp + 1; *p; p++) {
        if (*p == '/') { *p = '\0'; sys_mkdir(tmp); *p = '/'; }
    }
    int rc = sys_mkdir(tmp);
    return (rc == 0 || rc == -2) ? 0 : -1;           /* -2 = 已存在 */
}

/* 由包路径取包名：basename 去 .aua 后缀（"run/安装包/计算器.aua" → "计算器"） */
static int pkg_base_name(const char *path, char *out, int cap) {
    if (!path || !path[0] || cap <= 1) return 0;
    const char *base = path;
    for (const char *p = path; *p; p++) if (*p == '/' || *p == '\\') base = p + 1;
    int n = 0;
    while (base[n] && n < cap - 1) {
        if (base[n] == '.' && strcmp(base + n, ".aua") == 0) break;
        out[n] = base[n];
        n++;
    }
    out[n] = '\0';
    return n;
}

static void usage(void) {
    printf("AuraOS 包管理器\n");
    printf("  用法: pkg <命令> [参数]\n");
    printf("    pkg install <包路径>   安装 .aua 安装包\n");
    printf("    pkg remove  <包名>     卸载（包名 = 安装目录名）\n");
    printf("    pkg list               列出已安装软件包\n");
    printf("    pkg info    <包路径>   查看包头信息\n");
    printf("  例: pkg install /run/安装包/计算器.aua\n");
}

/* ---------------------------------------------------------------------------
 * install：校验包头 → 读元数据 → 复制到 /run/<包名>/ → 写桌面快捷方式
 * -------------------------------------------------------------------------*/
static int do_install(const char *src) {
    if (!src || !src[0]) { printf("错误: 缺少包路径\n"); usage(); return 1; }

    char name[128];
    if (!pkg_base_name(src, name, (int)sizeof(name))) {
        printf("错误: 包名无效（需 .aua 结尾）: %s\n", src);
        return 1;
    }

    long sz = 0;
    int rd = read_header(src, (char *)g_pkg_buf, PKG_MAX, &sz);
    if (rd <= 0) {
        printf("错误: 读取包失败: %s\n", src);
        return 1;
    }
    if (sz > PKG_MAX) {
        printf("错误: 包过大（%ld 字节 > %d）: %s\n", sz, PKG_MAX, src);
        return 1;
    }
    /* read_header 只读了包头；安装要整包，把剩余部分补读进同一个静态缓冲。 */
    if (sz > rd) {
        int fd = sys_open(src, O_RDONLY, 0);
        if (fd < 0) { printf("错误: 读取包失败: %s\n", src); return 1; }
        sys_lseek(fd, rd, 0);
        long got = rd;
        while (got < sz) {
            long n = sys_read(fd, g_pkg_buf + got, (size_t)(sz - got));
            if (n <= 0) break;
            got += n;
        }
        sys_close(fd);
        if (got != sz) { printf("错误: 整包读取不完整: %s\n", src); return 1; }
    }
    char *buf = (char *)g_pkg_buf;
    if (sz < 12 || !is_aua_magic(buf)) {
        printf("错误: 不是有效 .aua 包（缺少 AURA/AURP 包头）: %s\n", src);
        return 1;
    }
    int archive = is_archive_pkg(buf);

    char display[64];
    char val[16];
    if (!meta_get(buf, sz, "display", display, (int)sizeof(display)) || !display[0])
        snprintf(display, sizeof(display), "%s", name);
    int hidden = meta_get(buf, sz, "hidden", val, (int)sizeof(val)) &&
                 (strcmp(val, "1") == 0 || strcmp(val, "true") == 0);

    char dir[PATH_CAP];
    char dst[PATH_CAP];
    snprintf(dir, sizeof(dir), RUN_ROOT "/%s", name);
    snprintf(dst, sizeof(dst), "%s/%s.aua", dir, name);

    if (mkdirs(dir) != 0) {
        printf("错误: 创建安装目录失败: %s\n", dir);
        return 1;
    }
    int has_entry = 0;
    if (archive) {
        /* AURP 归档安装包：像压缩包一样把全部文件/子目录解压到 run/<包名>/ */
        long off = 12 + (long)meta_len_of(buf);
        if (off + 4 > sz) { printf("错误: 安装包归档损坏: %s\n", src); return 1; }
        unsigned int count = rd_le32((const unsigned char *)buf + off); off += 4;
        if (count == 0 || count > 4096) { printf("错误: 安装包文件表无效: %s\n", src); return 1; }
        unsigned int ok = 0;
        for (unsigned int k = 0; k < count; k++) {
            if (off + 2 > sz) { printf("错误: 安装包归档截断: %s\n", src); return 1; }
            unsigned int plen = rd_le16((const unsigned char *)buf + off); off += 2;
            if (plen == 0 || plen > 512 || off + (long)plen + 4 > sz) {
                printf("错误: 安装包路径表损坏: %s\n", src);
                return 1;
            }
            const char *rel = buf + off; off += (long)plen;
            unsigned int dlen = rd_le32((const unsigned char *)buf + off); off += 4;
            if (off + (long)dlen > sz) { printf("错误: 安装包数据截断: %s\n", src); return 1; }
            const char *data = buf + off; off += (long)dlen;
            if (!rel_path_safe(rel, (int)plen)) continue;
            char full[PATH_CAP];
            int fn = snprintf(full, sizeof(full), "%s/%.*s", dir, (int)plen, rel);
            if (fn <= 0 || fn >= (int)sizeof(full)) continue;
            for (char *p = full + 1; *p; p++) {
                if (*p == '/') { *p = '\0'; sys_mkdir(full); *p = '/'; }
            }
            sys_unlink(full);
            if (write_file_all(full, data, (long)dlen) != 0) {
                printf("错误: 写入安装文件失败: %s\n", full);
                return 1;
            }
            ok++;
            int nl = (int)strlen(name);
            if ((int)plen == nl + 4 && memcmp(rel, name, (size_t)nl) == 0 &&
                memcmp(rel + nl, ".aua", 4) == 0)
                has_entry = 1;
        }
        if (ok == 0) { printf("错误: 安装包为空: %s\n", src); return 1; }
        printf("已解压安装: %s → %s (%u 个文件)\n", display, dir, ok);
    } else {
        sys_unlink(dst);                              /* 覆盖安装：先删旧包 */
        if (write_file_all(dst, buf, sz) != 0) {
            printf("错误: 写入安装包失败: %s\n", dst);
            return 1;
        }
        has_entry = 1;
        printf("已安装: %s → %s (%ld 字节)\n", display, dst, sz);
    }

    /* 桌面只显示快捷方式；hidden=1 的内部组件不摆图标 */
    if (!hidden && has_entry) {
        char sc[PATH_CAP];
        char body[512];
        snprintf(sc, sizeof(sc), SHORTCUT_DIR "/%s.desktop", display);
        int n = snprintf(body, sizeof(body), "name=%s\ntarget=/%s/%s.aua\n",
                         display, RUN_ROOT, name);
        mkdirs(SHORTCUT_DIR);
        sys_unlink(sc);
        if (write_file_all(sc, body, n) != 0)
            printf("警告: 桌面快捷方式写入失败: %s\n", sc);
    }

    if (!hidden && has_entry) printf("桌面图标已生成: %s/%s.desktop\n", SHORTCUT_DIR, display);
    wm_notify_apps_changed();                         /* 桌面/任务栏刷新应用列表 */
    return 0;
}

/* ---------------------------------------------------------------------------
 * remove：删快捷方式 → 递归删除整个安装目录（归档安装包可能含多个文件/子目录）
 * -------------------------------------------------------------------------*/
struct rm_ctx { char parent[PATH_CAP]; };

static void remove_tree(const char *path);

static void rm_cb(const char *name, bool is_dir, void *arg) {
    struct rm_ctx *ctx = (struct rm_ctx *)arg;
    if (!name || !name[0] || strcmp(name, ".") == 0 || strcmp(name, "..") == 0) return;
    char full[PATH_CAP];
    int n = snprintf(full, sizeof(full), "%s/%s", ctx->parent, name);
    if (n <= 0 || n >= (int)sizeof(full)) return;
    if (is_dir) remove_tree(full);
    else sys_unlink(full);
}

static void remove_tree(const char *path) {
    struct rm_ctx ctx;
    snprintf(ctx.parent, sizeof(ctx.parent), "%s", path);
    sys_listdir(path, rm_cb, &ctx);
    sys_rmdir(path);
}

static int do_remove(const char *name) {
    if (!name || !name[0]) { printf("错误: 缺少包名\n"); usage(); return 1; }

    char dir[PATH_CAP];
    char file[PATH_CAP];
    snprintf(dir, sizeof(dir), RUN_ROOT "/%s", name);
    snprintf(file, sizeof(file), "%s/%s.aua", dir, name);

    char hdr[META_RD];
    long sz = 0;
    int rd = read_header(file, hdr, META_RD, &sz);
    if (rd <= 0) {
        printf("错误: 未安装: %s（%s 不存在）\n", name, file);
        return 1;
    }
    char display[64];
    if (!meta_get(hdr, rd, "display", display, (int)sizeof(display)) || !display[0])
        snprintf(display, sizeof(display), "%s", name);

    char sc[PATH_CAP];
    snprintf(sc, sizeof(sc), SHORTCUT_DIR "/%s.desktop", display);
    sys_unlink(sc);
    remove_tree(dir);

    printf("已卸载: %s（%s）\n", display, name);
    wm_notify_apps_changed();
    return 0;
}

/* ---------------------------------------------------------------------------
 * list：扫 /run 下"目录名 == 包名"的应用目录（与桌面同一判定规则）
 * -------------------------------------------------------------------------*/
struct list_stat { int count; };

static void list_cb(const char *name, bool is_dir, void *arg) {
    struct list_stat *st = (struct list_stat *)arg;
    if (!is_dir || !name || !name[0]) return;

    char file[PATH_CAP];
    snprintf(file, sizeof(file), RUN_ROOT "/%s/%s.aua", name, name);

    char hdr[META_RD];
    long sz = 0;
    int rd = read_header(file, hdr, META_RD, &sz);
    if (rd <= 0) return;                               /* 不是应用目录（安装包/命令/字库等） */

    char display[64];
    char ver[32];
    if (!meta_get(hdr, rd, "display", display, (int)sizeof(display)) || !display[0])
        snprintf(display, sizeof(display), "%s", name);
    if (!meta_get(hdr, rd, "version", ver, (int)sizeof(ver)) || !ver[0])
        snprintf(ver, sizeof(ver), "-");

    printf("  %s  %s  %s\n", display, ver, file);
    st->count++;
}

static int do_list(void) {
    printf("已安装软件包:\n");
    struct list_stat st = { 0 };
    if (sys_listdir(RUN_ROOT, list_cb, &st) != 0) {
        printf("错误: 无法读取 %s\n", RUN_ROOT);
        return 1;
    }
    printf("共 %d 个\n", st.count);
    return 0;
}

/* ---------------------------------------------------------------------------
 * info：只读包头元数据，不安装
 * -------------------------------------------------------------------------*/
static int do_info(const char *path) {
    if (!path || !path[0]) { printf("错误: 缺少包路径\n"); usage(); return 1; }

    char hdr[META_RD];
    long sz = 0;
    int rd = read_header(path, hdr, META_RD, &sz);
    if (rd <= 0) {
        printf("错误: 读取包失败: %s\n", path);
        return 1;
    }
    if (sz < 12 || !is_aua_magic(hdr)) {
        printf("错误: 不是有效 .aua 包（缺少 AURA/AURP 包头）: %s\n", path);
        return 1;
    }
    printf("类型: %s\n", is_archive_pkg(hdr) ? "归档安装包 (AURP)" : "应用执行包 (AURA)");

    static const char *const keys[] = { "name", "display", "version", "icon", "color", "hidden" };
    printf("包文件: %s (%ld 字节)\n", path, sz);
    for (unsigned i = 0; i < sizeof(keys) / sizeof(keys[0]); i++) {
        char v[64];
        if (meta_get(hdr, rd, keys[i], v, (int)sizeof(v)) && v[0])
            printf("  %s = %s\n", keys[i], v);
    }
    return 0;
}

int main(int argc, char **argv) {
    if (argc < 2) { usage(); return 0; }
    const char *cmd = argv[1];
    const char *arg = (argc > 2) ? argv[2] : NULL;

    if (strcmp(cmd, "install") == 0) return do_install(arg);
    if (strcmp(cmd, "remove")  == 0) return do_remove(arg);
    if (strcmp(cmd, "list")    == 0) return do_list();
    if (strcmp(cmd, "info")    == 0) return do_info(arg);
    if (strcmp(cmd, "-h") == 0 || strcmp(cmd, "--help") == 0 || strcmp(cmd, "help") == 0) {
        usage();
        return 0;
    }
    printf("未知命令: %s\n", cmd);
    usage();
    return 1;
}
