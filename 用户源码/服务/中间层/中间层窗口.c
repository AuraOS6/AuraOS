/* ============================================================================
 * 服务/中间层/中间层窗口.c — 共享窗口桥（用户态协议，不改内核）
 * ----------------------------------------------------------------------------
 * 桌面（Rust Aura运行时2.0/src/共享窗口.rs）与所有外部应用共用一块窗口槽表：
 *   · 首选：共享服务库 Aura图形引擎2.0 导出的静态数据段 aura_win_share_region，
 *     内核以 PT_KEEP_SHARED 映射进每个应用页表（所有应用同一物理页、同一虚拟地址），
 *     加载器对未定义引用按名直接绑定 —— 不依赖任何内核新接口；
 *   · 兜底：旧路径 —— kmalloc 低区地址 + <家目录>/.win_share 文件会合。注意内核
 *     kmalloc 低区地址可能落在别的应用私有页表被窄化摘除的动态区区间，跨进程访问
 *     会 #PF，所以只在共享库符号不可用时才走；
 *   · 共享区头 4 字节魔数 0x41555257 ("AURW")；
 *   · 每个窗口槽 644 字节，8 个槽；像素缓冲另由 kmalloc 分配，地址存槽内。
 * 本文件按该协议布局读写槽位（镜像结构 + 编译期尺寸断言），提供：
 *   认领桌面预建槽 → 画像素 → 提交(布局尺寸+脏位) → 读输入事件。
 * ==========================================================================*/
#include "中间层.h"
#include "../../libc/ulib.h"
#include "../../libc/ulinux.h"

#define MID_WIN_MAGIC      0x41555257u   /* "AURW" */
#define MID_WIN_PIXEL_LIMIT (8u * 1024u * 1024u)

/* 与 Rust #[repr(C)] struct 窗口槽 逐字段一致的镜像 */
typedef struct mid_win_slot_raw {
    uint32_t id;
    uint32_t used;
    uint32_t claimed;
    uint32_t tid;
    int32_t  x;
    int32_t  y;
    uint32_t w;
    uint32_t h;
    uint32_t state;
    uint32_t focus;
    uint32_t dirty;
    uint32_t pixels;
    uint32_t pixel_cap;
    uint32_t layout_w;
    uint32_t layout_h;
    uint32_t ev_type[MID_WIN_EVENT_MAX];
    int32_t  ev_x[MID_WIN_EVENT_MAX];
    int32_t  ev_y[MID_WIN_EVENT_MAX];
    uint32_t ev_data[MID_WIN_EVENT_MAX];
    uint32_t head;
    uint32_t tail;
    uint8_t  title[MID_WIN_TITLE_MAX];
} mid_win_slot_raw_t;

typedef struct mid_win_region_raw {
    uint32_t magic;
    mid_win_slot_raw_t slots[MID_WIN_MAX];
} mid_win_region_raw_t;

_Static_assert(sizeof(mid_win_slot_raw_t) == 644, "窗口槽布局必须与桌面共享区一致");
_Static_assert(sizeof(mid_win_region_raw_t) == 5156, "共享区布局必须与桌面共享区一致");

static mid_win_region_raw_t *g_mid_region;

/* 全应用共享窗口区：Aura图形引擎2.0 共享服务库导出的静态数据段。
   链接时为未定义符号，加载器按名绑定到共享库中该对象的绝对地址（R_X86_64_64）；
   所有应用（Rust 与 C）映射同一物理页，所以直接解引用即可。 */
extern unsigned char aura_win_share_region[];

/* 取共享服务库里的共享区；符号未绑定（地址 0）或未对齐时返回 NULL。
   第一次使用者负责清零 + 写魔数（幂等）。 */
static mid_win_region_raw_t *mid_win_shared_region(void) {
    uintptr_t addr = (uintptr_t)(void *)aura_win_share_region;
    if (addr == 0 || (addr & 3u) != 0 || addr >= 0xF0000000u) return NULL;
    mid_win_region_raw_t *r = (mid_win_region_raw_t *)addr;
    if (r->magic != MID_WIN_MAGIC) {
        memset(r, 0, sizeof(*r));
        r->magic = MID_WIN_MAGIC;
    }
    return r;
}

/* 十进制文本 → 低区地址（无文件/非法内容返回 0） */
static uintptr_t mid_win_read_published(const char *path) {
    char buf[40];
    memset(buf, 0, sizeof(buf));
    long n = mid_read_file(path, buf, sizeof(buf) - 1);
    if (n <= 0) return 0;
    uintptr_t v = 0;
    int seen = 0;
    for (long i = 0; i < n; i++) {
        unsigned char c = (unsigned char)buf[i];
        if (c >= '0' && c <= '9') {
            /* 防止超长数字回绕 */
            if (v > (uintptr_t)0x0FFFFFFFFu) return 0;
            v = v * 10u + (uintptr_t)(c - '0');
            seen = 1;
        } else if (seen) {
            break;
        }
    }
    return seen ? v : 0;
}

static int mid_win_write_published(const char *path, uintptr_t addr) {
    char out[24];
    int n = 0;
    if (addr == 0) {
        out[n++] = '0';
    } else {
        char rev[24];
        int k = 0;
        uintptr_t v = addr;
        while (v > 0 && k < (int)sizeof(rev)) { rev[k++] = (char)('0' + (v % 10u)); v /= 10u; }
        while (k > 0) out[n++] = rev[--k];
    }
    return mid_write_file(path, out, (size_t)n, 0) == (long)n ? 0 : -1;
}

int mid_win_region_open(void **region_out) {
    if (!region_out) return 0;
    if (g_mid_region) { *region_out = g_mid_region; return 1; }

    /* 首选：共享服务库的全应用共享区（所有应用同一物理页） */
    {
        mid_win_region_raw_t *sh = mid_win_shared_region();
        if (sh) {
            g_mid_region = sh;
            *region_out = g_mid_region;
            return 1;
        }
    }

    /* 兜底：旧路径（.win_share 文件 + kmalloc 低区地址） */
    char path[300];
    if (mid_home_path(path, sizeof(path), "/.win_share") != 0) return 0;

    uintptr_t pub = mid_win_read_published(path);
    if (pub >= 0x10000u && pub < 0xF0000000u && (pub & 3u) == 0) {
        uint32_t *p = (uint32_t *)pub;
        if (*p == MID_WIN_MAGIC) {
            g_mid_region = (mid_win_region_raw_t *)pub;
            *region_out = g_mid_region;
            return 1;
        }
    }

    /* 还没有可用共享区：本进程分配并发布，再回读一次以处理并发抢先 */
    size_t sz = sizeof(mid_win_region_raw_t);
    void *q = kmalloc(sz, GFP_KERNEL);
    if (!q) return 0;
    memset(q, 0, sz);
    ((mid_win_region_raw_t *)q)->magic = MID_WIN_MAGIC;
    (void)mid_win_write_published(path, (uintptr_t)q);

    uintptr_t fin = mid_win_read_published(path);
    if (fin != 0 && fin != (uintptr_t)q && fin >= 0x10000u && fin < 0xF0000000u &&
        (fin & 3u) == 0) {
        uint32_t *p = (uint32_t *)fin;
        if (*p == MID_WIN_MAGIC) {
            kfree(q);   /* 采用了别的进程先发布的共享区 */
            g_mid_region = (mid_win_region_raw_t *)fin;
            *region_out = g_mid_region;
            return 1;
        }
    }
    g_mid_region = (mid_win_region_raw_t *)q;
    *region_out = g_mid_region;
    return 1;
}

static mid_win_slot_raw_t *mid_win_find(mid_window_t *win) {
    if (!win || !win->open || !win->region) return NULL;
    mid_win_region_raw_t *r = (mid_win_region_raw_t *)win->region;
    for (int i = 0; i < MID_WIN_MAX; i++) {
        mid_win_slot_raw_t *s = &r->slots[i];
        if (s->used && s->id == win->id) return s;
    }
    return NULL;
}

int mid_win_claim(mid_window_t *win) {
    if (!win) return 0;
    memset(win, 0, sizeof(*win));
    void *rp = NULL;
    if (!mid_win_region_open(&rp) || !rp) return 0;
    mid_win_region_raw_t *r = (mid_win_region_raw_t *)rp;
    for (int i = 0; i < MID_WIN_MAX; i++) {
        mid_win_slot_raw_t *s = &r->slots[i];
        if (!s->used || s->claimed) continue;
        if (s->w == 0 || s->h == 0 || s->pixels == 0) continue;
        /* 认领：协议规定 tid 保持 0（应用任务里 tid 语义与调度任务号并不等同，
           合成器按 已认领 标志判断任务是否起来；退出时由 mid_win_close 置
           状态=请求关闭，合成器下一帧回收槽）。 */
        s->claimed = 1;
        s->tid = 0;
        win->open = 1;
        win->region = r;
        win->id = s->id;
        win->x = s->x;
        win->y = s->y;
        win->w = s->w;
        win->h = s->h;
        win->pixels = (uint32_t *)(uintptr_t)s->pixels;
        return 1;
    }
    return 0;
}

int mid_win_refresh(mid_window_t *win) {
    mid_win_slot_raw_t *s = mid_win_find(win);
    if (!s) return -1;
    int changed = 0;
    if (win->w != s->w || win->h != s->h ||
        win->x != s->x || win->y != s->y ||
        win->pixels != (uint32_t *)(uintptr_t)s->pixels)
        changed = 1;
    win->x = s->x;
    win->y = s->y;
    win->w = s->w;
    win->h = s->h;
    win->pixels = (uint32_t *)(uintptr_t)s->pixels;
    return changed;
}

int mid_win_present(mid_window_t *win, uint32_t layout_w, uint32_t layout_h) {
    mid_win_slot_raw_t *s = mid_win_find(win);
    if (!s || !win->pixels) return 0;
    if (layout_w && layout_h) {
        uint64_t bytes = (uint64_t)layout_w * (uint64_t)layout_h * 4u;
        if (bytes <= (uint64_t)s->pixel_cap) {
            s->layout_w = layout_w;
            s->layout_h = layout_h;
        }
    }
    s->dirty = 1;
    return 1;
}

int mid_win_poll(mid_window_t *win, mid_event_t *ev) {
    if (!ev) return 0;
    mid_win_slot_raw_t *s = mid_win_find(win);
    if (!s) return 0;
    if (s->head == s->tail) return 0;
    uint32_t i = s->head % MID_WIN_EVENT_MAX;
    ev->type = s->ev_type[i];
    ev->x    = s->ev_x[i];
    ev->y    = s->ev_y[i];
    ev->data = s->ev_data[i];
    s->head = (s->head + 1u) % MID_WIN_EVENT_MAX;
    return 1;
}

uint32_t mid_win_state(const mid_window_t *win) {
    if (!win || !win->open || !win->region) return MID_WIN_STATE_CLOSE_REQ;
    const mid_win_region_raw_t *r = (const mid_win_region_raw_t *)win->region;
    for (int i = 0; i < MID_WIN_MAX; i++) {
        const mid_win_slot_raw_t *s = &r->slots[i];
        if (s->used && s->id == win->id) return s->state;
    }
    return MID_WIN_STATE_CLOSE_REQ;
}

int mid_win_close(mid_window_t *win) {
    mid_win_slot_raw_t *s = mid_win_find(win);
    if (!s) return 0;
    s->state = MID_WIN_STATE_CLOSE_REQ;
    s->dirty = 1;
    return 1;
}
