/*
 * 通用GPU驱动.c —— Aura 的最小通用图形设备层
 *
 * 目标不是绑定某一家显卡，而是先建立 Linux DRM/KMS/fbdev 那种最小分层：
 *   - 显示设备：扫描输出尺寸、pitch、像素格式与能力
 *   - GPU 曲面：由驱动管理的连续像素内存（stride/width/height/format）
 *   - 命令队列：FILL / COPY / PRESENT，顺序号即 fence
 *   - 可替换后端：后端只实现 fill/copy/present 三类操作
 *
 * 当前随 Aura 启动提供的是“线性帧缓冲兼容后端”。它没有可编程 GPU 的命令
 * 接口可调用，所以默认用 CPU 内存操作执行 2D 命令；这不是硬件加速。
 * 未来 virtio-gpu / VMSVGA 等硬件后端只需注册自己的 ops，上层命令模型不变。
 * 不复制 Linux 源码；仅采用设备、dumb buffer、命令提交、完成序号这些通用概念。
 */

#include <stdint.h>
#include <stdbool.h>
#include <stddef.h>

extern int fbcon_get_fb_info(uint32_t *w, uint32_t *h, uint32_t *pitch, uint32_t **virt);
extern int 驱动_自注册(const char *, int (*)(void), uint32_t, uint32_t, int);
extern int printk_impl(const char *, ...);
extern void *kmalloc(size_t, uint64_t);
extern void kfree(void *);
extern int pci_device_total(void);
extern struct pci_device *pci_device_at(int);
extern void *page_alloc_contig(size_t);
extern uint64_t aura_virt_to_phys(const void *);
extern void udelay(uint32_t);

/* 与Aura设备枚举层 ABI 一致；本文件不引入整套内核契约头，保持独立可编译。 */
struct pci_device {
    uint16_t vendor_id, device_id, command, status;
    uint8_t revision, prog_if, subclass, class_code;
    uint8_t cache_line_size, latency_timer, header_type, bist;
    uint32_t bar[6];
    uint8_t bus, slot, func, irq;
};

#define AURA_GPU_FORMAT_XRGB8888 1u
#define AURA_GPU_CAP_SW_2D       (1u << 0)
#define AURA_GPU_CAP_HW_2D       (1u << 1)
#define AURA_GPU_CAP_SCANOUT     (1u << 2)
#define AURA_GPU_CAP_VIRTIO_2D   (1u << 3)
#define AURA_GPU_CMD_MAX         64
#define AURA_GPU_MAX_DIMENSION   8192u

typedef struct {
    int32_t x, y;
    uint32_t w, h;
} aura_gpu_rect;

typedef struct {
    uint32_t handle;
    uint32_t width;
    uint32_t height;
    uint32_t stride;          /* pixels per row */
    uint32_t format;
    uint32_t flags;
    void *pixels;
} aura_gpu_surface;

struct aura_gpu_device;
struct aura_gpu_backend {
    const char *name;
    uint32_t capabilities;
    /* 以下操作都由后端着色/搬移；返回0成功。rect为裁剪前的请求，后端须自行裁剪。 */
    int (*fill)(struct aura_gpu_device *, aura_gpu_surface *, aura_gpu_rect, uint32_t);
    int (*copy)(struct aura_gpu_device *, aura_gpu_surface *dst, aura_gpu_rect dst_rect,
                aura_gpu_surface *src, aura_gpu_rect src_rect);
    int (*present)(struct aura_gpu_device *, aura_gpu_surface *, aura_gpu_rect);
};
typedef struct aura_gpu_backend aura_gpu_backend;

typedef struct aura_gpu_device {
    const char *name;
    bool ready;
    uint32_t capabilities;
    uint32_t width;
    uint32_t height;
    uint32_t pitch_bytes;
    uint32_t format;
    aura_gpu_surface scanout;
    const struct aura_gpu_backend *backend;
    uint32_t next_handle;
    uint64_t submitted;
    uint64_t completed;
    uint64_t rejected;
    uint32_t backend_fallbacks;
} aura_gpu_device;

enum {
    AURA_GPU_CMD_NOP = 0,
    AURA_GPU_CMD_FILL = 1,
    AURA_GPU_CMD_COPY = 2,
    AURA_GPU_CMD_PRESENT = 3
};

typedef struct {
    uint32_t type;
    uint64_t seq;
    aura_gpu_surface *dst;
    aura_gpu_surface *src;
    aura_gpu_rect dst_rect;
    aura_gpu_rect src_rect;
    uint32_t color;
} aura_gpu_command;

static aura_gpu_device g_gpu;
static aura_gpu_command g_ring[AURA_GPU_CMD_MAX];
static uint32_t g_ring_head;
static uint32_t g_ring_tail;
static uint32_t g_ring_count;

static void gpu_mem_copy(void *dst, const void *src, uint32_t bytes)
{
    uint8_t *d = (uint8_t *)dst;
    const uint8_t *s = (const uint8_t *)src;
    uint32_t i = 0;
    /* 大块按64位搬运，尾部逐字节。 */
    while (i + 8 <= bytes) {
        __builtin_memcpy(d + i, s + i, 8);
        i += 8;
    }
    while (i < bytes) { d[i] = s[i]; i++; }
}

static void gpu_mem_fill32(void *dst, uint32_t count, uint32_t value)
{
    uint32_t *p = (uint32_t *)dst;
    uint32_t i = 0;
    while (i < count) { p[i] = value; i++; }
}

static bool gpu_surface_valid(const aura_gpu_surface *s)
{
    return s && s->pixels && s->width && s->height && s->stride >= s->width
        && s->format == AURA_GPU_FORMAT_XRGB8888;
}

static bool gpu_clip(const aura_gpu_surface *s, aura_gpu_rect *r)
{
    if (!gpu_surface_valid(s) || !r || r->w == 0 || r->h == 0) return false;
    int64_t x0 = r->x < 0 ? 0 : r->x;
    int64_t y0 = r->y < 0 ? 0 : r->y;
    int64_t x1 = (int64_t)r->x + r->w;
    int64_t y1 = (int64_t)r->y + r->h;
    if (x1 > (int64_t)s->width) x1 = s->width;
    if (y1 > (int64_t)s->height) y1 = s->height;
    if (x1 <= x0 || y1 <= y0) return false;
    r->x = (int32_t)x0; r->y = (int32_t)y0;
    r->w = (uint32_t)(x1 - x0); r->h = (uint32_t)(y1 - y0);
    return true;
}

/* ---------- 默认后端：线性内存2D（无硬件加速语义） ---------- */
static int sw_fill(aura_gpu_device *dev, aura_gpu_surface *s, aura_gpu_rect r, uint32_t color)
{
    (void)dev;
    if (!gpu_clip(s, &r)) return -1;
    uint32_t *base = (uint32_t *)s->pixels;
    uint32_t y = 0;
    while (y < r.h) {
        gpu_mem_fill32(base + (uint64_t)(r.y + (int32_t)y) * s->stride + r.x, r.w, color);
        y++;
    }
    return 0;
}

static int sw_copy(aura_gpu_device *dev, aura_gpu_surface *dst, aura_gpu_rect dr,
                   aura_gpu_surface *src, aura_gpu_rect sr)
{
    (void)dev;
    if (!gpu_clip(src, &sr)) return -1;
    /* 目标区域按源尺寸先算出未裁剪矩形，再分别裁目标与源。 */
    if (!gpu_surface_valid(dst)) return -1;
    int32_t dx = dr.x, dy = dr.y;
    if (sr.x != dr.x || sr.y != dr.y) {
        dx = dr.x; dy = dr.y; /* 保留参数以支持显式区域拷贝 */
    }
    aura_gpu_rect out = { dx, dy, sr.w, sr.h };
    int64_t x0 = out.x < 0 ? 0 : out.x;
    int64_t y0 = out.y < 0 ? 0 : out.y;
    int64_t x1 = (int64_t)out.x + out.w, y1 = (int64_t)out.y + out.h;
    if (x1 > (int64_t)dst->width) x1 = dst->width;
    if (y1 > (int64_t)dst->height) y1 = dst->height;
    if (x1 <= x0 || y1 <= y0) return -1;
    uint32_t w = (uint32_t)(x1 - x0), h = (uint32_t)(y1 - y0);
    uint32_t sx = (uint32_t)(x0 - out.x), sy = (uint32_t)(y0 - out.y);
    uint32_t *d = (uint32_t *)dst->pixels;
    const uint32_t *s = (const uint32_t *)src->pixels;
    /* 同表面自拷贝按方向搬运，避免覆盖尚未读取的源像素。 */
    bool same = d == s && dst->stride == src->stride;
    bool reverse_y = same && out.y > sr.y;
    uint32_t row = 0;
    while (row < h) {
        uint32_t yr = reverse_y ? (h - 1 - row) : row;
        uint32_t *drp = d + (uint64_t)((uint32_t)y0 + yr) * dst->stride + (uint32_t)x0;
        const uint32_t *srcp = s + (uint64_t)((uint32_t)sr.y + sy + yr) * src->stride + sr.x + sx;
        if (same && drp > srcp && drp < srcp + w) {
            uint32_t i = w;
            while (i > 0) { i--; drp[i] = srcp[i]; }
        } else {
            gpu_mem_copy(drp, srcp, w * 4u);
        }
        row++;
    }
    return 0;
}

static int sw_present(aura_gpu_device *dev, aura_gpu_surface *src, aura_gpu_rect r)
{
    if (!dev || !dev->ready) return -1;
    aura_gpu_rect dst = { (int32_t)r.x, (int32_t)r.y, r.w, r.h };
    return sw_copy(dev, &dev->scanout, dst, src, r);
}

static const aura_gpu_backend g_sw_backend = {
    "linear-framebuffer-compat",
    AURA_GPU_CAP_SW_2D | AURA_GPU_CAP_SCANOUT,
    sw_fill, sw_copy, sw_present
};

/* ---------- 设备与后端 ---------- */
aura_gpu_device *通用gpu设备(void)
{
    return g_gpu.ready ? &g_gpu : NULL;
}

const char *通用gpu后端名(void)
{
    return g_gpu.backend ? g_gpu.backend->name : "(无)";
}

/**
 * 注册一个2D后端。传NULL恢复线性内存兼容后端。
 * 硬件后端提供 fill/copy/present 后，设备能力位会显示 HW_2D。
 */
int 通用gpu注册后端(const aura_gpu_backend *backend)
{
    if (!g_gpu.ready) return -1;
    if (!backend) {
        g_gpu.backend = &g_sw_backend;
        g_gpu.capabilities = AURA_GPU_CAP_SW_2D | AURA_GPU_CAP_SCANOUT;
        return 0;
    }
    if (!backend->name || !backend->fill || !backend->copy || !backend->present)
        return -1;
    g_gpu.backend = backend;
    g_gpu.capabilities = backend->capabilities | AURA_GPU_CAP_SCANOUT;
    return 0;
}

/* ---------- 曲面（dumb buffer） ---------- */
int 通用gpu创建曲面(aura_gpu_surface *out, uint32_t width, uint32_t height)
{
    if (!g_gpu.ready || !out || !width || !height
        || width > AURA_GPU_MAX_DIMENSION || height > AURA_GPU_MAX_DIMENSION)
        return -1;
    uint32_t stride = (width + 7u) & ~7u; /* 32字节行对齐 */
    uint64_t bytes64 = (uint64_t)stride * (uint64_t)height * 4u;
    if (bytes64 > 64u * 1024u * 1024u) return -1;
    void *mem = kmalloc((size_t)bytes64, 0);
    if (!mem) return -1;
    uint8_t *b = (uint8_t *)mem;
    uint32_t i = 0;
    while ((uint64_t)i < bytes64) { b[i] = 0; i++; }
    out->handle = ++g_gpu.next_handle;
    out->width = width; out->height = height; out->stride = stride;
    out->format = AURA_GPU_FORMAT_XRGB8888; out->flags = 0; out->pixels = mem;
    return 0;
}

void 通用gpu销毁曲面(aura_gpu_surface *s)
{
    if (!s || !s->pixels || s == &g_gpu.scanout) return;
    kfree(s->pixels);
    s->pixels = NULL;
    s->handle = 0;
}

/* ---------- 命令队列：同步执行，seq即GPU完成序号 ---------- */
static int gpu_emit(aura_gpu_command *cmd)
{
    if (!g_gpu.ready || !cmd || g_ring_count >= AURA_GPU_CMD_MAX) {
        g_gpu.rejected++;
        return -1;
    }
    cmd->seq = ++g_gpu.submitted;
    g_ring[g_ring_head] = *cmd;
    g_ring_head = (g_ring_head + 1u) % AURA_GPU_CMD_MAX;
    g_ring_count++;
    return (int)cmd->seq;
}

/** 执行队列到完成。返回完成的命令数，失败则停止并返回负值。 */
int 通用gpu提交命令(void)
{
    if (!g_gpu.ready || !g_gpu.backend) return -1;
    int done = 0;
    while (g_ring_count) {
        aura_gpu_command *cmd = &g_ring[g_ring_tail];
        int rc = -1;
        switch (cmd->type) {
        case AURA_GPU_CMD_FILL:
            rc = g_gpu.backend->fill(&g_gpu, cmd->dst, cmd->dst_rect, cmd->color);
            break;
        case AURA_GPU_CMD_COPY:
            rc = g_gpu.backend->copy(&g_gpu, cmd->dst, cmd->dst_rect, cmd->src, cmd->src_rect);
            break;
        case AURA_GPU_CMD_PRESENT:
            rc = g_gpu.backend->present(&g_gpu, cmd->dst, cmd->dst_rect);
            break;
        default: rc = -1; break;
        }
        g_ring_tail = (g_ring_tail + 1u) % AURA_GPU_CMD_MAX;
        g_ring_count--;
        if (rc != 0) { g_gpu.rejected++; return -1; }
        g_gpu.completed = cmd->seq;
        done++;
    }
    return done;
}

int 通用gpu填充(aura_gpu_surface *dst, aura_gpu_rect r, uint32_t argb)
{
    aura_gpu_command c = {0};
    c.type = AURA_GPU_CMD_FILL; c.dst = dst; c.dst_rect = r; c.color = argb;
    if (gpu_emit(&c) < 0) return -1;
    return 通用gpu提交命令() < 0 ? -1 : 0;
}

int 通用gpu拷贝(aura_gpu_surface *dst, aura_gpu_rect dr,
               const aura_gpu_surface *src, aura_gpu_rect sr)
{
    aura_gpu_command c = {0};
    c.type = AURA_GPU_CMD_COPY; c.dst = dst; c.dst_rect = dr;
    c.src = (aura_gpu_surface *)src; c.src_rect = sr;
    if (gpu_emit(&c) < 0) return -1;
    return 通用gpu提交命令() < 0 ? -1 : 0;
}

int 通用gpu呈现(aura_gpu_surface *src, aura_gpu_rect r)
{
    aura_gpu_command c = {0};
    c.type = AURA_GPU_CMD_PRESENT; c.dst = src; c.dst_rect = r;
    if (gpu_emit(&c) < 0) return -1;
    return 通用gpu提交命令() < 0 ? -1 : 0;
}

/* ============================================================================
 * virtio-gpu（legacy/transitional）扫描输出后端
 * 设备ID 0x1010=legacy GPU，0x1050=transitional/modern GPU；仅采用0.9.5
 * 的IO寄存器+单控制virtqueue，协商特性0，不使用virgl/3D。把现有线性帧缓冲
 * 注册为host可见资源，CPU写完像素后TRANSFER_TO_HOST_2D + RESOURCE_FLUSH。
 * 这使显示提交进入GPU设备队列，但fill/copy像素运算仍由软件后端完成。
 * ========================================================================== */
#define VG_HOST_FEATURES 0x00
#define VG_GUEST_FEATURES 0x04
#define VG_QUEUE_PFN 0x08
#define VG_QUEUE_SIZE 0x0C
#define VG_QUEUE_SEL 0x0E
#define VG_QUEUE_NOTIFY 0x10
#define VG_STATUS 0x12
#define VG_ISR 0x13
#define VG_STATUS_ACK 1u
#define VG_STATUS_DRIVER 2u
#define VG_STATUS_DRIVER_OK 4u
#define VG_STATUS_FEAT_OK 8u
#define VG_CMD_GET_DISPLAY_INFO 0x0100u
#define VG_CMD_RESOURCE_CREATE_2D 0x0101u
#define VG_CMD_SET_SCANOUT 0x0103u
#define VG_CMD_RESOURCE_FLUSH 0x0104u
#define VG_CMD_TRANSFER_TO_HOST_2D 0x0105u
#define VG_CMD_RESOURCE_ATTACH_BACKING 0x0106u
#define VG_FORMAT_B8G8R8A8_UNORM 1u
#define VG_RESP_OK_NODATA 0x1100u
#define VG_RESP_OK_DISPLAY_INFO 0x1101u

struct vg_hdr { uint32_t type, flags; uint64_t fence; uint32_t ctx, pad; };
struct vg_rect { uint32_t x, y, w, h; };
struct vg_cache { uint16_t io, qsize; int valid; uint8_t *ring; uint8_t *req; uint8_t *resp;
                  uint16_t last_used; uint32_t width, height; uint32_t format; };
static struct vg_cache g_vg;

static inline void vg_outb(uint16_t p, uint8_t v) { __asm__ __volatile__("outb %0,%1"::"a"(v),"Nd"(p)); }
static inline uint8_t vg_inb(uint16_t p) { uint8_t v; __asm__ __volatile__("inb %1,%0":"=a"(v):"Nd"(p)); return v; }
static inline void vg_outw(uint16_t p, uint16_t v) { __asm__ __volatile__("outw %0,%1"::"a"(v),"Nd"(p)); }
static inline uint16_t vg_inw(uint16_t p) { uint16_t v; __asm__ __volatile__("inw %1,%0":"=a"(v):"Nd"(p)); return v; }
static inline void vg_outl(uint16_t p, uint32_t v) { __asm__ __volatile__("outl %0,%1"::"a"(v),"Nd"(p)); }
static inline void vg_zero(void *p, uint32_t n) { uint8_t *b=(uint8_t*)p; uint32_t i=0; while(i<n)b[i++]=0; }
static inline void vg_copy(void *d,const void *s,uint32_t n){uint8_t*a=(uint8_t*)d;const uint8_t*b=(const uint8_t*)s;uint32_t i=0;while(i<n){a[i]=b[i];i++;}}

static void vg_desc(int i, uint64_t addr, uint32_t len, uint16_t flags, uint16_t next)
{
    uint16_t *w = (uint16_t *)(g_vg.ring + i * 16u);
    w[0]=(uint16_t)addr; w[1]=(uint16_t)(addr>>16); w[2]=(uint16_t)(addr>>32); w[3]=(uint16_t)(addr>>48);
    w[4]=(uint16_t)len; w[5]=(uint16_t)(len>>16); w[6]=flags; w[7]=next;
}

static int vg_submit(uint32_t cmd, uint32_t req_len, uint32_t resp_len)
{
    if (!g_vg.valid) return -1;
    vg_zero(g_vg.resp, resp_len);
    ((struct vg_hdr *)g_vg.req)->type = cmd;
    ((struct vg_hdr *)g_vg.req)->flags = 0;
    ((struct vg_hdr *)g_vg.req)->fence = 0;
    ((struct vg_hdr *)g_vg.req)->ctx = 0;
    ((struct vg_hdr *)g_vg.req)->pad = 0;
    vg_desc(0, aura_virt_to_phys(g_vg.req), req_len, 1u, 1); /* NEXT */
    vg_desc(1, aura_virt_to_phys(g_vg.resp), resp_len, 2u, 0); /* WRITE */
    uint32_t avail_off = 16u * g_vg.qsize;
    uint16_t *avail = (uint16_t *)(g_vg.ring + avail_off);
    uint16_t idx = avail[1];
    avail[2 + (idx % g_vg.qsize)] = 0;
    __sync_synchronize();
    avail[1] = (uint16_t)(idx + 1u);
    vg_outw(g_vg.io + VG_QUEUE_NOTIFY, 0);
    uint32_t used_off = (avail_off + 6u + 2u * g_vg.qsize + 4095u) & ~4095u;
    volatile uint16_t *used_idx = (volatile uint16_t *)(g_vg.ring + used_off + 2u);
    uint16_t want = (uint16_t)(g_vg.last_used + 1u);
    int guard = 0;
    while (*used_idx != want) {
        if (++guard > 200000) { printk_impl("[virtio-gpu] 控制队列超时 cmd=0x%x\n", (unsigned)cmd); return -1; }
        udelay(10);
    }
    g_vg.last_used = want;
    uint32_t rt = ((struct vg_hdr *)g_vg.resp)->type;
    if (rt >= 0x1200u) { printk_impl("[virtio-gpu] 命令0x%x失败 resp=0x%x\n", (unsigned)cmd, (unsigned)rt); return -1; }
    return (int)rt;
}

/* CPU填完线性帧后发2D传输与刷新；这是GPU设备真正执行的显示提交。 */
static int vg_present(aura_gpu_device *dev, aura_gpu_surface *src, aura_gpu_rect r)
{
    (void)dev;
    if (!g_vg.valid) return -1;
    if (src != &g_gpu.scanout && src->pixels != g_gpu.scanout.pixels) {
        /* 非扫描输出曲面先由CPU拷回已注册的线性帧，再通知GPU刷新。 */
        if (sw_copy(&g_gpu, &g_gpu.scanout, r, src, r) != 0) return -1;
    }
    uint8_t *q = g_vg.req;
    struct vg_hdr *h = (struct vg_hdr *)q;
    struct vg_rect *vr = (struct vg_rect *)(q + sizeof(struct vg_hdr));
    h->type = VG_CMD_TRANSFER_TO_HOST_2D; h->flags=0; h->fence=0; h->ctx=0; h->pad=0;
    vr->x=(uint32_t)r.x; vr->y=(uint32_t)r.y; vr->w=r.w; vr->h=r.h;
    *(uint64_t *)(q + 40) = 0;            /* offset */
    *(uint32_t *)(q + 48) = 1;             /* resource_id */
    *(uint32_t *)(q + 52) = 0;             /* padding */
    if (vg_submit(VG_CMD_TRANSFER_TO_HOST_2D, 56, 24) < 0) return -1;
    h = (struct vg_hdr *)q; vr = (struct vg_rect *)(q + sizeof(struct vg_hdr));
    h->type = VG_CMD_RESOURCE_FLUSH; h->flags=0; h->fence=0; h->ctx=0; h->pad=0;
    vr->x=(uint32_t)r.x; vr->y=(uint32_t)r.y; vr->w=r.w; vr->h=r.h;
    *(uint32_t *)(q + 40) = 1;
    *(uint32_t *)(q + 44) = 0;
    return vg_submit(VG_CMD_RESOURCE_FLUSH, 48, 24) < 0 ? -1 : 0;
}

static const aura_gpu_backend g_virtio_backend = {
    "virtio-gpu-2d", AURA_GPU_CAP_SW_2D | AURA_GPU_CAP_SCANOUT | AURA_GPU_CAP_VIRTIO_2D,
    sw_fill, sw_copy, vg_present
};

static int vg_init_backend(uint32_t w, uint32_t h, uint32_t pitch, void *fb)
{
    vg_zero(&g_vg, sizeof(g_vg));
    int total = pci_device_total();
    uint16_t io = 0; uint32_t did = 0;
    for (int i = 0; i < total; i++) {
        struct pci_device *d = pci_device_at(i);
        if (!d || d->vendor_id != 0x1AF4u) continue;
        if (d->device_id != 0x1010u && d->device_id != 0x1050u) continue;
        if (!(d->bar[0] & 1u)) continue;
        io = (uint16_t)(d->bar[0] & ~3u); did = d->device_id; break;
    }
    if (!io) { printk_impl("[virtio-gpu] 未发现legacy IO设备（当前显示继续用线性帧缓冲）\n"); return -1; }
    uint16_t qsz = 0;
    vg_outb(io + VG_STATUS, 0);
    for (int i=0;i<1000 && vg_inb(io+VG_STATUS)!=0;i++) udelay(100);
    vg_outb(io + VG_STATUS, VG_STATUS_ACK | VG_STATUS_DRIVER);
    vg_outl(io + VG_GUEST_FEATURES, 0);
    vg_outb(io + VG_STATUS, VG_STATUS_ACK | VG_STATUS_DRIVER | VG_STATUS_FEAT_OK);
    if (!(vg_inb(io + VG_STATUS) & VG_STATUS_FEAT_OK)) return -1;
    vg_outw(io + VG_QUEUE_SEL, 0);
    qsz = vg_inw(io + VG_QUEUE_SIZE);
    if (qsz < 3 || qsz > 256) return -1;
    uint32_t desc_bytes = 16u * qsz;
    uint32_t avail_off = desc_bytes;
    uint32_t used_off = (desc_bytes + 6u + 2u * qsz + 4095u) & ~4095u;
    uint32_t ring_bytes = used_off + 6u + 8u * qsz;
    uint8_t *ring = page_alloc_contig(ring_bytes);
    uint8_t *req = page_alloc_contig(4096);
    uint8_t *resp = page_alloc_contig(4096);
    if (!ring || !req || !resp) return -1;
    vg_zero(ring, ring_bytes); vg_zero(req, 4096); vg_zero(resp, 4096);
    g_vg.io=io; g_vg.qsize=qsz; g_vg.ring=ring; g_vg.req=req; g_vg.resp=resp;
    g_vg.width=w; g_vg.height=h;
    vg_outl(io + VG_QUEUE_PFN, (uint32_t)(aura_virt_to_phys(ring) >> 12));
    vg_outb(io + VG_STATUS, VG_STATUS_ACK|VG_STATUS_DRIVER|VG_STATUS_FEAT_OK|VG_STATUS_DRIVER_OK);
    g_vg.valid=1;
    /* 查询host显示信息；只取第一个启用scanout作为能力确认。 */
    if (vg_submit(VG_CMD_GET_DISPLAY_INFO, 24, 408) != (int)VG_RESP_OK_DISPLAY_INFO) { g_vg.valid=0; return -1; }
    /* resource create2d(id=1,BGRA8888,w,h) */
    uint8_t *q=g_vg.req; vg_zero(q,64); ((struct vg_hdr*)q)->type=VG_CMD_RESOURCE_CREATE_2D;
    *(uint32_t*)(q+24)=1; *(uint32_t*)(q+28)=VG_FORMAT_B8G8R8A8_UNORM;
    *(uint32_t*)(q+32)=w; *(uint32_t*)(q+36)=h; *(uint32_t*)(q+40)=0;
    if (vg_submit(VG_CMD_RESOURCE_CREATE_2D,44,24)<0) { g_vg.valid=0; return -1; }
    /* attach backing: 线性帧缓冲就是资源1的唯一guest页连续区 */
    vg_zero(q,128); ((struct vg_hdr*)q)->type=VG_CMD_RESOURCE_ATTACH_BACKING;
    *(uint32_t*)(q+24)=1; *(uint32_t*)(q+28)=1;
    *(uint64_t*)(q+32)=aura_virt_to_phys(fb); *(uint32_t*)(q+40)=pitch*h; *(uint32_t*)(q+44)=0;
    if (vg_submit(VG_CMD_RESOURCE_ATTACH_BACKING,48,24)<0) { g_vg.valid=0; return -1; }
    /* set scanout 0 -> resource1 */
    vg_zero(q,64); ((struct vg_hdr*)q)->type=VG_CMD_SET_SCANOUT;
    *(uint32_t*)(q+24)=0; *(uint32_t*)(q+28)=0; *(uint32_t*)(q+32)=w; *(uint32_t*)(q+36)=h;
    *(uint32_t*)(q+40)=0; *(uint32_t*)(q+44)=1;
    if (vg_submit(VG_CMD_SET_SCANOUT,48,24)<0) { g_vg.valid=0; return -1; }
    g_gpu.backend=&g_virtio_backend;
    g_gpu.capabilities=AURA_GPU_CAP_SW_2D|AURA_GPU_CAP_SCANOUT|AURA_GPU_CAP_VIRTIO_2D;
    printk_impl("[virtio-gpu] PCI 1af4:%x io=0x%x q=%u resource=1 BGRA8888 %ux%u backing=%llx\n",
                (unsigned)did,(unsigned)io,(unsigned)qsz,(unsigned)w,(unsigned)h,
                (unsigned long long)aura_virt_to_phys(fb));
    vg_present(&g_gpu,&g_gpu.scanout,(aura_gpu_rect){0,0,w,h});
    return 0;
}

/** 运行时显示后端的最终提交钩子：若virtio-gpu后端已接管，则通知设备传输并刷新。 */
int aura_gpu_flush_rect(uint32_t x, uint32_t y, uint32_t w, uint32_t h)
{
    if (!g_gpu.ready || !g_vg.valid || g_gpu.backend != &g_virtio_backend) return -1;
    aura_gpu_rect r = { (int32_t)x, (int32_t)y, w, h };
    return vg_present(&g_gpu, &g_gpu.scanout, r);
}

/** 已完成的命令序号：轮询式 fence，调用方可据此知道上次提交是否完成。 */
uint64_t 通用gpu已完成序号(void) { return g_gpu.completed; }

int 通用gpu初始化(void)
{
    uint32_t w = 0, h = 0, pitch = 0;
    uint32_t *virt = NULL;
    if (fbcon_get_fb_info(&w, &h, &pitch, &virt) != 0 || !virt
        || w == 0 || h == 0 || w > AURA_GPU_MAX_DIMENSION || h > AURA_GPU_MAX_DIMENSION
        || pitch < w * 4u) {
        printk_impl("[通用GPU] 未取得线性帧缓冲，驱动不启用\n");
        return -1;
    }
    uint8_t *p = (uint8_t *)&g_gpu;
    uint32_t i = 0;
    while (i < sizeof(g_gpu)) { p[i] = 0; i++; }
    g_gpu.name = "Aura generic GPU";
    g_gpu.width = w; g_gpu.height = h; g_gpu.pitch_bytes = pitch;
    g_gpu.format = AURA_GPU_FORMAT_XRGB8888;
    g_gpu.scanout.handle = 0; g_gpu.scanout.width = w; g_gpu.scanout.height = h;
    g_gpu.scanout.stride = pitch / 4u; g_gpu.scanout.format = AURA_GPU_FORMAT_XRGB8888;
    g_gpu.scanout.pixels = virt;
    g_gpu.backend = &g_sw_backend;
    g_gpu.capabilities = AURA_GPU_CAP_SW_2D | AURA_GPU_CAP_SCANOUT;
    g_gpu.ready = true;
    g_ring_head = g_ring_tail = g_ring_count = 0;
    (void)vg_init_backend(w, h, pitch, virt);
    printk_impl("[通用GPU] 帧缓冲 %ux%u pitch=%u · 后端=%s · 2D命令队列=%u · 像素运算=软件后端\n",
                (unsigned)w, (unsigned)h, (unsigned)pitch, g_gpu.backend->name,
                (unsigned)AURA_GPU_CMD_MAX);
    return 0;
}

/* 驱动自注册：显示输出先由Aura显示建立，再挂上通用设备模型。 */
int 通用GPU驱动_模块注册总线(void)
{
    return 驱动_自注册("通用GPU驱动", 通用gpu初始化, 6u, 45u, 1);
}
