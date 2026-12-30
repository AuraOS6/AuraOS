// ============================================================================
// 服务共享.c — 用户态共享服务库装载器（/run/aura系统服务/... 下 .aua）
// 服务产物布局镜像 用户源码/服务/：如 图像解码服务.aua 位于
//   run/aura系统服务/媒体解码服务/ 下。
// ----------------------------------------------------------------------------
// 模型：服务 .aua 不再作为常驻任务 + 内核桥中转，而是在引导阶段被剥壳、按
//   映像装载进镜像区中的一个固定窗口（VA=PA 恒等，与内核低半区同一物理页）。
//   创建每个应用的私有页表时，该窗口以 U=1、共享物理页（owned=0）映射进去；
//   应用加载期的未定义符号若在服务导出表里命中，就直接绑定为绝对地址。
//   调用因此是同一 CPL3、同一 CR3 下的普通 C 函数调用，不经过任何 syscall。
//   服务函数不得做堆分配/系统调用（全部使用调用方提供的输入/输出缓冲）。
//
// 窗口登记进 地址空间.c 的窗表（kind=3 镜像）后永不回收，其它应用镜像窗
//   的首次适配会自动避开它；keep 表里以 PT_KEEP_SHARED 标记，dynmap 不复制。
// ============================================================================

#include <stdint.h>
#include <stddef.h>
#include <stdbool.h>
#include <string.h>
#include "Aura内核唯一总契约头.h"
#include "Aura服务.h"

extern void *kernel_export_lookup(const char *name);
extern int   elf_relocate_shared(const uint8_t *d, uint32_t size, uint64_t lbase);

/* ==================== ELF64 结构（自给自足） ==================== */
typedef struct {
    uint32_t e_magic;
    uint8_t  e_class;
    uint8_t  e_data;
    uint8_t  e_version;
    uint8_t  e_osabi;
    uint8_t  e_abiver;
    uint8_t  e_pad[7];
    uint16_t e_type;
    uint16_t e_machine;
    uint32_t e_version2;
    uint64_t e_entry;
    uint64_t e_phoff;
    uint64_t e_shoff;
    uint32_t e_flags;
    uint16_t e_ehsize;
    uint16_t e_phentsize;
    uint16_t e_phnum;
    uint16_t e_shentsize;
    uint16_t e_shnum;
    uint16_t e_shstrndx;
} SharedEhdr;

typedef struct {
    uint32_t p_type;
    uint32_t p_flags;
    uint64_t p_offset;
    uint64_t p_vaddr;
    uint64_t p_paddr;
    uint64_t p_filesz;
    uint64_t p_memsz;
    uint64_t p_align;
} SharedPhdr;

typedef struct {
    uint32_t sh_name;
    uint32_t sh_type;
    uint64_t sh_flags;
    uint64_t sh_addr;
    uint64_t sh_offset;
    uint64_t sh_size;
    uint32_t sh_link;
    uint32_t sh_info;
    uint64_t sh_addralign;
    uint64_t sh_entsize;
} SharedShdr;

typedef struct {
    uint32_t st_name;
    uint8_t  st_info;
    uint8_t  st_other;
    uint16_t st_shndx;
    uint64_t st_value;
    uint64_t st_size;
} SharedSym;

#define SH_SHT_SYMTAB 2
#define SH_SHT_STRTAB 3
#define SH_PT_LOAD    1
#define SH_APP_HI     0x05000000UL   /* 与加载器 PROG_APP_HI 一致 */
#define SH_AURA_HDR   12u

#define 服务共享_窗最大      4
#define 服务共享_符号最大    64
#define 服务共享_名长        48

struct 共享符号 {
    char     名[服务共享_名长];
    uint64_t 址;
};

struct 共享窗 {
    int        有效;
    char       名[32];
    uint64_t   低, 高;        /* 应用页表要共享映射的窗口 */
    int        符号数;
    struct 共享符号 符号[服务共享_符号最大];
};

static struct 共享窗 g_共享窗[服务共享_窗最大];
static int g_共享窗数;

/* 读整文件到内核堆；失败返回 NULL。 */
static uint8_t *共享读文件(const char *路径, uint32_t *出大小) {
    int fd = sys_open(路径, 0, 0);
    if (fd < 0) return NULL;
    long fsz = (long)sys_lseek(fd, 0, 2 /*SEEK_END*/);
    if (fsz <= 0 || fsz > 16L * 1024L * 1024L) {
        sys_close(fd);
        return NULL;
    }
    uint32_t cap = (uint32_t)fsz;
    uint8_t *buf = (uint8_t *)kmalloc(cap, GFP_KERNEL);
    if (!buf) {
        sys_close(fd);
        return NULL;
    }
    sys_lseek(fd, 0, 0 /*SEEK_SET*/);
    uint32_t off = 0;
    while (off < cap) {
        ssize_t n = sys_read(fd, buf + off, cap - off);
        if (n <= 0) break;
        off += (uint32_t)n;
    }
    sys_close(fd);
    if (off == 0) {
        kfree(buf);
        return NULL;
    }
    *出大小 = off;
    return buf;
}

/* 装载一个共享服务包：剥 AURA 头 → 在镜像区取窗 → 拷段清零 → 重定位 → 收导出符号。 */
static int 装载一个服务(const char *路径, const char *短名) {
    if (g_共享窗数 >= 服务共享_窗最大) return -1;
    uint32_t fsize = 0;
    uint8_t *fbuf = 共享读文件(路径, &fsize);
    if (!fbuf) {
        printk("[服务共享] 服务包缺失: %s\n", 路径);
        return -1;
    }
    int ret = -1;
    if (fsize < SH_AURA_HDR + 64 || memcmp(fbuf, "AURA", 4) != 0) {
        printk("[服务共享] 头部非法: %s\n", 路径);
        goto out;
    }
    uint32_t meta_len = 0;
    memcpy(&meta_len, fbuf + 5, 4);
    if (meta_len > fsize - SH_AURA_HDR) {
        printk("[服务共享] 元数据越界: %s\n", 路径);
        goto out;
    }
    uint64_t elf_off = (uint64_t)SH_AURA_HDR + meta_len;
    const uint8_t *d = fbuf + elf_off;
    uint32_t esz = (uint32_t)(fsize - elf_off);
    if (esz < sizeof(SharedEhdr) || d[0] != 0x7f || d[1] != 'E' || d[2] != 'L' || d[3] != 'F') {
        printk("[服务共享] 内嵌 ELF 非法: %s\n", 路径);
        goto out;
    }
    const SharedEhdr *eh = (const SharedEhdr *)d;
    if (eh->e_phentsize < sizeof(SharedPhdr) || eh->e_phoff > esz ||
        (uint64_t)eh->e_phnum * eh->e_phentsize > esz - eh->e_phoff) {
        printk("[服务共享] 程序头越界: %s\n", 路径);
        goto out;
    }
    /* 段范围 */
    uint64_t lo = UINT64_MAX, hi = 0;
    for (int i = 0; i < eh->e_phnum; i++) {
        const SharedPhdr *ph = (const SharedPhdr *)(d + eh->e_phoff +
                                                    (uint64_t)i * eh->e_phentsize);
        if (ph->p_type != SH_PT_LOAD || ph->p_memsz == 0) continue;
        if (ph->p_filesz > ph->p_memsz || ph->p_offset > esz ||
            ph->p_filesz > esz - ph->p_offset) {
            printk("[服务共享] 段越过文件末尾: %s\n", 路径);
            goto out;
        }
        if (ph->p_memsz > UINT64_MAX - ph->p_vaddr) goto out;
        uint64_t e = ph->p_vaddr + ph->p_memsz;
        if (ph->p_vaddr < lo) lo = ph->p_vaddr;
        if (e > hi) hi = e;
    }
    if (lo == UINT64_MAX || (lo & 0xFFFULL) || hi <= lo) {
        printk("[服务共享] 段布局非法: %s\n", 路径);
        goto out;
    }
    uint64_t span = (hi - lo + 0xFFFULL) & ~0xFFFULL;
    uint64_t wlo = 0, whi = 0;
    if (mm_dyn_alloc(span, 3 /*镜像*/, 0, &wlo, &whi) != 0) {
        printk("[服务共享] 镜像区无位 span=%lx %s\n", (unsigned long)span, 路径);
        goto out;
    }
    uint64_t lbase = wlo - lo;
    if (whi > SH_APP_HI) {
        printk("[服务共享] 窗口越过应用天花板 [%lx,%lx) %s\n",
               (unsigned long)wlo, (unsigned long)whi, 路径);
        goto out;
    }
    /* 拷段（镜像区 VA=PA 恒等，内核主页表下直接写） */
    for (int i = 0; i < eh->e_phnum; i++) {
        const SharedPhdr *ph = (const SharedPhdr *)(d + eh->e_phoff +
                                                    (uint64_t)i * eh->e_phentsize);
        if (ph->p_type != SH_PT_LOAD || ph->p_memsz == 0) continue;
        uint64_t dst = lbase + ph->p_vaddr;
        if (ph->p_filesz)
            memcpy((void *)(uintptr_t)dst, d + ph->p_offset, (size_t)ph->p_filesz);
        if (ph->p_memsz > ph->p_filesz)
            memset((void *)(uintptr_t)(dst + ph->p_filesz), 0,
                   (size_t)(ph->p_memsz - ph->p_filesz));
    }
    /* 重定位（复用应用加载器同一套重定位器；无外部内核依赖） */
    if (elf_relocate_shared(d, esz, lbase) != 0) {
        printk("[服务共享] 重定位失败: %s\n", 路径);
        goto out;
    }
    struct 共享窗 *w = &g_共享窗[g_共享窗数];
    memset(w, 0, sizeof(*w));
    { int n = 0; while (n < 31 && 短名[n]) { w->名[n] = 短名[n]; n++; } w->名[n] = 0; }
    w->低 = wlo;
    w->高 = whi;
    /* 收集导出符号：GLOBAL/WEAK 的 FUNC/OBJECT，名字以 aura_ 开头，
       且不是内核导出表已有符号（内核导出优先，避免误绑 libc 封装如 aura_gettime_ms）。 */
    if (eh->e_shnum && eh->e_shoff && eh->e_shoff <= esz &&
        (uint64_t)eh->e_shnum * eh->e_shentsize <= esz - eh->e_shoff &&
        eh->e_shentsize >= sizeof(SharedShdr)) {
        const SharedShdr *sh = (const SharedShdr *)(d + eh->e_shoff);
        const SharedShdr *symtab = NULL, *strtab = NULL;
        for (int i = 0; i < eh->e_shnum; i++) {
            if (sh[i].sh_type == SH_SHT_SYMTAB && sh[i].sh_link < eh->e_shnum &&
                sh[sh[i].sh_link].sh_type == SH_SHT_STRTAB) {
                symtab = &sh[i];
                strtab = &sh[sh[i].sh_link];
                break;
            }
        }
        if (symtab && strtab && symtab->sh_entsize >= sizeof(SharedSym) &&
            symtab->sh_offset <= esz && symtab->sh_size <= esz - symtab->sh_offset &&
            strtab->sh_offset <= esz && strtab->sh_size <= esz - strtab->sh_offset) {
            const SharedShdr *st = symtab;
            const SharedShdr *str = strtab;
            uint32_t n = (uint32_t)(st->sh_size / st->sh_entsize);
            for (uint32_t i = 1; i < n && w->符号数 < 服务共享_符号最大; i++) {
                const SharedSym *s = (const SharedSym *)(d + st->sh_offset +
                                                         (uint64_t)i * st->sh_entsize);
                if (s->st_shndx == 0 || s->st_name >= str->sh_size) continue;
                uint8_t bind = (uint8_t)(s->st_info >> 4);
                uint8_t typ = (uint8_t)(s->st_info & 0xF);
                if (bind != 1 && bind != 2) continue;      /* GLOBAL / WEAK */
                if (typ != 1 && typ != 2) continue;        /* OBJECT / FUNC */
                const char *nm = (const char *)(d + str->sh_offset) + s->st_name;
                uint32_t maxn = (uint32_t)(str->sh_size - s->st_name);
                uint32_t ln = 0;
                while (ln < maxn && nm[ln]) ln++;
                if (ln == maxn || ln < 5) continue;
                if (nm[0] != 'a' || nm[1] != 'u' || nm[2] != 'r' || nm[3] != 'a' || nm[4] != '_')
                    continue;
                if (kernel_export_lookup(nm)) continue;
                struct 共享符号 *sb = &w->符号[w->符号数];
                int k = 0;
                while (k < 服务共享_名长 - 1 && (uint32_t)k < ln) { sb->名[k] = nm[k]; k++; }
                sb->名[k] = 0;
                sb->址 = lbase + s->st_value;
                w->符号数++;
            }
        }
    }
    w->有效 = 1;
    g_共享窗数++;
    printk("[服务共享] 已装载 %s: 窗口=[%lx,%lx) 导出=%d\n",
           短名, (unsigned long)w->低, (unsigned long)w->高, w->符号数);
    ret = 0;
out:
    kfree(fbuf);
    return ret;
}

void 服务共享_初始化(void) {
    static const char *const 列表[][2] = {
        { "run/aura系统服务/媒体解码服务/图像解码服务.aua", "图像解码服务" },
        { "run/aura系统服务/媒体解码服务/视频解码服务.aua", "视频解码服务" },
        /* 独立图形引擎：两套桌面共享同一份液态玻璃与光栅实现，不再各自静态携带。 */
        { "run/aura系统服务/Aura图形引擎2.0/Aura图形引擎2.0.aua", "Aura图形引擎2.0" },
    };
    g_共享窗数 = 0;
    memset(g_共享窗, 0, sizeof(g_共享窗));
    for (unsigned i = 0; i < sizeof(列表) / sizeof(列表[0]); i++)
        (void)装载一个服务(列表[i][0], 列表[i][1]);
}

int 服务共享_窗口数(void) { return g_共享窗数; }

int 服务共享_窗口信息(int 序, uint64_t *低, uint64_t *高) {
    if (序 < 0 || 序 >= g_共享窗数 || !g_共享窗[序].有效) return 0;
    if (低) *低 = g_共享窗[序].低;
    if (高) *高 = g_共享窗[序].高;
    return 1;
}

int 服务共享_符号(const char *名字, uint64_t *地址) {
    if (!名字 || !地址) return 0;
    for (int i = 0; i < g_共享窗数; i++) {
        const struct 共享窗 *w = &g_共享窗[i];
        if (!w->有效) continue;
        for (int k = 0; k < w->符号数; k++) {
            if (strcmp(w->符号[k].名, 名字) == 0) {
                *地址 = w->符号[k].址;
                return 1;
            }
        }
    }
    return 0;
}
