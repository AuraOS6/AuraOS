/* ============================================================================
 * 图像解码器.c —— 自研图像解码器（不依赖任何外部库）
 *
 * 支持格式：
 *   - PNG：非隔行；颜色类型 0(灰度)/2(RGB)/3(调色板)/4(灰度+Alpha)/6(RGBA)；
 *          位深 1/2/4/8（灰度/调色板）与 8/16（RGB/RGBA 系列，16bit 取高字节）；
 *          PLTE 调色板、tRNS 透明色/调色板 Alpha；
 *          IDAT 用 zlib 封装，本解码器复用已有的流式 inflate 做 DEFLATE。
 *   - BMP：8bit 调色板 / 16bit(555 或 BI_BITFIELDS) / 24bit / 32bit，
 *          支持自下而上与自上而下（负高度）。
 *
 * 解码结果统一为 ARGB 像素(0xAARRGGBB，与窗口管理模块 gc_draw_bitmap 一致)。
 *
 * 直调接口 img_decode_to() 不依赖堆分配：IDAT 流式解压 + 逐行滤波/转换后直接
 * 写入调用方输出缓冲，供 /run/aura系统服务/媒体解码服务/图像解码服务.aua 的导出函数使用，
 * 调用发生在调用方进程的用户态，不经过内核。旧的 img_decode() 仍保留（内部
 * 用 kmalloc 包一层 Bitmap），供历史调用方使用。
 *
 * 严禁复制/参考任何第三方图像库源码；以下算法均为自研实现。
 * ========================================================================== */

#include "Aura内核唯一总契约头.h"   /* kmalloc/kfree/GFP_KERNEL */
#include <stdint.h>
#include <stddef.h>
#include <string.h>
#include "解压.h"

/* Bitmap 与窗口管理模块/gc_draw_bitmap 的内存布局保持一致：
 * 像素为 0xAARRGGBB（a<<24|r<<16|g<<8|b），pitch 为每行字节数。 */
typedef struct Bitmap {
    uint32_t width;
    uint32_t height;
    int32_t  pitch;     /* 每行字节数（= width*4 对于 32bit） */
    uint8_t  bpp;
    uint32_t *data;
} Bitmap;

/* ---------- 工具：大端读取 ---------- */
static uint32_t rd32(const uint8_t *p) {
    return ((uint32_t)p[0] << 24) | ((uint32_t)p[1] << 16) |
           ((uint32_t)p[2] << 8)  |  (uint32_t)p[3];
}
static uint16_t rd16(const uint8_t *p) {
    return (uint16_t)(((uint16_t)p[0]) | ((uint16_t)p[1] << 8));
}

/* 把 RGB(A) 像素写为 0xAARRGGBB */
static inline uint32_t px(uint8_t r, uint8_t g, uint8_t b, uint8_t a) {
    return ((uint32_t)a << 24) | ((uint32_t)r << 16) | ((uint32_t)g << 8) | b;
}

/* ---------- Paeth 预测器（PNG 滤波器） ---------- */
static int paeth(int a, int b, int c) {
    int p = a + b - c;
    int pa = p > a ? p - a : a - p;
    int pb = p > b ? p - b : b - p;
    int pc = p > c ? p - c : c - p;
    if (pa <= pb && pa <= pc) return a;
    if (pb <= pc) return b;
    return c;
}

/* 从 PNG 扫描行里取第 x 个指定深度的样本（仅用于单通道的灰度/调色板）。 */
static inline uint32_t png_sample(const uint8_t *row, uint32_t x, int depth) {
    if (depth == 8) return row[x];
    if (depth == 4) {
        uint8_t byte = row[x >> 1];
        return (x & 1u) ? (uint32_t)(byte & 0x0Fu) : (uint32_t)(byte >> 4);
    }
    if (depth == 2) {
        uint8_t byte = row[x >> 2];
        return (uint32_t)((byte >> (6 - 2 * (int)(x & 3u))) & 0x03u);
    }
    /* depth == 1 */
    return (uint32_t)((row[x >> 3] >> (7 - (int)(x & 7u))) & 0x01u);
}

/* ---------- PNG 头解析 ---------- */
typedef struct {
    uint32_t width, height;
    uint8_t  bit_depth, color_type, interlace;
    uint32_t pal_n;
    uint8_t  pal[256 * 3];
    uint8_t  pal_a[256];
    uint8_t  trns[6];
    int      trns_len;
    int      channels;
    int      bits_per_pixel;
    int      filter_bpp;
    size_t   raw_stride;
} PngInfo;

static int png_parse(const uint8_t *buf, size_t len, PngInfo *pi) {
    if (!buf || !pi || len < 33) return -1;
    const uint8_t sig[8] = {0x89,0x50,0x4E,0x47,0x0D,0x0A,0x1A,0x0A};
    if (memcmp(buf, sig, 8) != 0) return -1;
    memset(pi, 0, sizeof(*pi));
    for (int i = 0; i < 256; i++) pi->pal_a[i] = 255;

    uint32_t width = 0, height = 0;
    uint8_t bit_depth = 0, color_type = 0, interlace = 0;
    uint64_t idat_total = 0;
    int found_ihdr = 0;
    size_t pos = 8;
    while (pos + 12 <= len) {
        uint32_t clen = rd32(buf + pos);
        const uint8_t *ctype = buf + pos + 4;
        const uint8_t *cdata = buf + pos + 8;
        if ((size_t)clen > len - pos - 12) break;
        if (memcmp(ctype, "IHDR", 4) == 0 && clen >= 13) {
            width = rd32(cdata);
            height = rd32(cdata + 4);
            bit_depth = cdata[8];
            color_type = cdata[9];
            interlace = cdata[12];
            found_ihdr = 1;
        } else if (memcmp(ctype, "PLTE", 4) == 0) {
            uint32_t n = clen / 3;
            if (n > 256) n = 256;
            pi->pal_n = n;
            if (n) memcpy(pi->pal, cdata, (size_t)n * 3);
        } else if (memcmp(ctype, "tRNS", 4) == 0) {
            pi->trns_len = (int)(clen < sizeof(pi->trns) ? clen : sizeof(pi->trns));
            if (pi->trns_len > 0) memcpy(pi->trns, cdata, (size_t)pi->trns_len);
        } else if (memcmp(ctype, "IDAT", 4) == 0) {
            idat_total += clen;
        } else if (memcmp(ctype, "IEND", 4) == 0) {
            break;
        }
        pos += 12 + clen;
    }
    if (!found_ihdr || width == 0 || height == 0) return -1;
    if (width > 8192 || height > 8192) return -1;
    if (interlace != 0) return -1;
    int ok_depth = 0;
    if (color_type == 0) ok_depth = (bit_depth == 1 || bit_depth == 2 || bit_depth == 4 ||
                                     bit_depth == 8 || bit_depth == 16);
    else if (color_type == 2) ok_depth = (bit_depth == 8 || bit_depth == 16);
    else if (color_type == 3) ok_depth = (bit_depth == 1 || bit_depth == 2 ||
                                          bit_depth == 4 || bit_depth == 8);
    else if (color_type == 4 || color_type == 6) ok_depth = (bit_depth == 8 || bit_depth == 16);
    if (!ok_depth) return -1;
    if (color_type == 3 && pi->pal_n == 0) return -1;
    if (idat_total < 2) return -1;

    int channels = (color_type == 0) ? 1 : (color_type == 2) ? 3 :
                   (color_type == 3) ? 1 : (color_type == 4) ? 2 : 4;
    int bits_per_pixel = channels * (int)bit_depth;
    size_t raw_stride = ((size_t)width * (size_t)bits_per_pixel + 7) / 8;
    int filter_bpp = (bits_per_pixel + 7) / 8;
    if (filter_bpp < 1) filter_bpp = 1;
    if (raw_stride == 0 || raw_stride > 65536) return -1;
    if ((raw_stride + 1) > SIZE_MAX / (size_t)height) return -1;

    pi->width = width;
    pi->height = height;
    pi->bit_depth = bit_depth;
    pi->color_type = color_type;
    pi->interlace = interlace;
    pi->channels = channels;
    pi->bits_per_pixel = bits_per_pixel;
    pi->filter_bpp = filter_bpp;
    pi->raw_stride = raw_stride;
    if (color_type == 3 && pi->trns_len > 0) {
        for (int i = 0; i < pi->trns_len && i < 256; i++) pi->pal_a[i] = pi->trns[i];
    }
    return 0;
}

/* ---------- PNG 流式输入：遍历文件块，只输出 IDAT 数据字节 ---------- */
typedef struct {
    const uint8_t *buf;
    size_t         len;
    size_t         pos;
    uint32_t       left;
    int            started;
} PngSrc;

static int png_src_byte(void *ctx) {
    PngSrc *s = (PngSrc *)ctx;
    for (;;) {
        if (s->left > 0) {
            int c = s->buf[s->pos++];
            s->left--;
            return c;
        }
        if (s->started) { s->pos += 4; s->started = 0; }   /* 跳过上一 IDAT 的 CRC */
        if (s->pos + 12 > s->len) return -1;
        uint32_t clen = rd32(s->buf + s->pos);
        const uint8_t *ct = s->buf + s->pos + 4;
        if ((size_t)clen > s->len - s->pos - 12) return -1;
        if (memcmp(ct, "IDAT", 4) == 0) {
            s->pos += 8;
            s->left = clen;
            s->started = 1;
            if (clen == 0) continue;
            int c = s->buf[s->pos++];
            s->left--;
            return c;
        }
        s->pos += 12 + clen;
    }
}

/* ---------- PNG 逐行滤波 + 转 ARGB ---------- */
typedef struct {
    const PngInfo *pi;
    uint8_t  buf0[65536];
    uint8_t  buf1[65536];
    uint8_t *prev;
    uint8_t *cur;
    size_t   col;
    int      need_filter;
    int      filter;
    uint32_t y;
    uint32_t *out;
    int      done;
    int      has_key;
    uint32_t key_g;
    uint32_t key_r, key_gc, key_b;
} PngRowCtx;

static int png_emit(void *ctx, const uint8_t *data, size_t len) {
    PngRowCtx *r = (PngRowCtx *)ctx;
    const PngInfo *pi = r->pi;
    for (size_t n = 0; n < len; n++) {
        if (r->done) return -1;                           /* 输入行数超出图像高度 */
        uint8_t byte = data[n];
        if (r->need_filter) {
            r->filter = byte;
            if (r->filter > 4) return -1;
            r->need_filter = 0;
            continue;
        }
        r->cur[r->col++] = byte;
        if (r->col < pi->raw_stride) continue;

        /* 反滤波（原地，左邻是已还原的 cur[i-bpp]） */
        int bpp = pi->filter_bpp;
        size_t stride = pi->raw_stride;
        switch (r->filter) {
            case 0: break;
            case 1:
                for (size_t i = 0; i < stride; i++) {
                    int a = (i >= (size_t)bpp) ? r->cur[i - bpp] : 0;
                    r->cur[i] = (uint8_t)((r->cur[i] + a) & 0xFF);
                }
                break;
            case 2:
                for (size_t i = 0; i < stride; i++)
                    r->cur[i] = (uint8_t)((r->cur[i] + r->prev[i]) & 0xFF);
                break;
            case 3:
                for (size_t i = 0; i < stride; i++) {
                    int a = (i >= (size_t)bpp) ? r->cur[i - bpp] : 0;
                    r->cur[i] = (uint8_t)((r->cur[i] + ((a + r->prev[i]) >> 1)) & 0xFF);
                }
                break;
            default:
                for (size_t i = 0; i < stride; i++) {
                    int a = (i >= (size_t)bpp) ? r->cur[i - bpp] : 0;
                    int b = r->prev[i];
                    int c = (i >= (size_t)bpp) ? r->prev[i - bpp] : 0;
                    r->cur[i] = (uint8_t)((r->cur[i] + paeth(a, b, c)) & 0xFF);
                }
                break;
        }

        /* 转 ARGB，直接写入调用方输出缓冲的第 y 行 */
        uint32_t *dst = r->out + (size_t)r->y * pi->width;
        const uint8_t *cur = r->cur;
        if (pi->color_type == 3) {
            for (uint32_t x = 0; x < pi->width; x++) {
                uint32_t idx = png_sample(cur, x, pi->bit_depth);
                if (idx >= pi->pal_n) idx = 0;
                const uint8_t *p = pi->pal + (size_t)idx * 3;
                dst[x] = px(p[0], p[1], p[2], pi->pal_a[idx]);
            }
        } else if (pi->color_type == 0) {
            for (uint32_t x = 0; x < pi->width; x++) {
                uint32_t raw_v;
                uint8_t gray;
                if (pi->bit_depth == 16) {
                    raw_v = ((uint32_t)cur[(size_t)x * 2] << 8) | cur[(size_t)x * 2 + 1];
                    gray = (uint8_t)(raw_v >> 8);
                } else {
                    raw_v = png_sample(cur, x, pi->bit_depth);
                    if (pi->bit_depth == 8) gray = (uint8_t)raw_v;
                    else if (pi->bit_depth == 4) gray = (uint8_t)(raw_v * 17u);
                    else if (pi->bit_depth == 2) gray = (uint8_t)(raw_v * 85u);
                    else gray = raw_v ? 255 : 0;
                }
                uint8_t al = (r->has_key && raw_v == r->key_g) ? 0 : 255;
                dst[x] = px(gray, gray, gray, al);
            }
        } else if (pi->color_type == 2) {
            for (uint32_t x = 0; x < pi->width; x++) {
                uint32_t rv, gv, bv;
                if (pi->bit_depth == 16) {
                    const uint8_t *p = cur + (size_t)x * 6;
                    rv = ((uint32_t)p[0] << 8) | p[1];
                    gv = ((uint32_t)p[2] << 8) | p[3];
                    bv = ((uint32_t)p[4] << 8) | p[5];
                    dst[x] = px((uint8_t)(rv >> 8), (uint8_t)(gv >> 8), (uint8_t)(bv >> 8),
                                (r->has_key && rv == r->key_r && gv == r->key_gc && bv == r->key_b) ? 0 : 255);
                } else {
                    const uint8_t *p = cur + (size_t)x * 3;
                    rv = p[0]; gv = p[1]; bv = p[2];
                    dst[x] = px(p[0], p[1], p[2],
                                (r->has_key && rv == r->key_r && gv == r->key_gc && bv == r->key_b) ? 0 : 255);
                }
            }
        } else if (pi->color_type == 4) {
            for (uint32_t x = 0; x < pi->width; x++) {
                if (pi->bit_depth == 16) {
                    const uint8_t *p = cur + (size_t)x * 4;
                    uint8_t g = p[0];
                    uint8_t a = p[2];
                    dst[x] = px(g, g, g, a);
                } else {
                    const uint8_t *p = cur + (size_t)x * 2;
                    dst[x] = px(p[0], p[0], p[0], p[1]);
                }
            }
        } else {
            for (uint32_t x = 0; x < pi->width; x++) {
                if (pi->bit_depth == 16) {
                    const uint8_t *p = cur + (size_t)x * 8;
                    dst[x] = px(p[0], p[2], p[4], p[6]);
                } else {
                    const uint8_t *p = cur + (size_t)x * 4;
                    dst[x] = px(p[0], p[1], p[2], p[3]);
                }
            }
        }

        r->y++;
        uint8_t *t = r->prev;
        r->prev = r->cur;
        r->cur = t;
        r->col = 0;
        r->need_filter = 1;
        if (r->y == pi->height) r->done = 1;
    }
    return 0;
}

/* ---------- BMP 头解析 ---------- */
typedef struct {
    uint32_t w, H;
    uint32_t data_off;
    uint16_t bpp;
    uint32_t header_size;
    uint32_t comp;
    int      neg;
    size_t   row_bytes;
    size_t   bytespp;
} BmpInfo;

static int bmp_parse(const uint8_t *buf, size_t len, BmpInfo *bi) {
    if (!buf || !bi || len < 54) return -1;
    if (buf[0] != 'B' || buf[1] != 'M') return -1;
    uint32_t data_off = rd32(buf + 10);
    int32_t w_s = (int32_t)rd32(buf + 18);
    int32_t h_s = (int32_t)rd32(buf + 22);
    uint32_t header_size = rd32(buf + 14);
    uint16_t bpp = rd16(buf + 28);
    uint32_t comp = rd32(buf + 30);
    if (w_s <= 0 || h_s == 0 || h_s == (-2147483647 - 1)) return -1;
    uint32_t w = (uint32_t)w_s;
    int neg = (h_s < 0);
    uint32_t H = (uint32_t)(neg ? -h_s : h_s);
    if (w > 8192 || H > 8192) return -1;
    if (bpp != 8 && bpp != 16 && bpp != 24 && bpp != 32) return -1;
    if (comp != 0 && !(comp == 3 && (bpp == 16 || bpp == 32))) return -1;
    if (header_size < 12) return -1;
    size_t bytespp = bpp / 8;
    size_t row_bytes = (((size_t)w * bpp + 31) / 32) * 4;
    if (data_off > len) return -1;
    if (row_bytes == 0 || row_bytes > (len - data_off) / H) return -1;
    if (bpp == 8) {
        size_t pal_step = (header_size >= 40) ? 4 : 3;
        size_t pal_off = 14 + (size_t)header_size;
        if (pal_off >= data_off) return -1;
        uint32_t pal_n = (uint32_t)((data_off - pal_off) / pal_step);
        if (pal_n > 256) pal_n = 256;
        if (pal_n == 0) return -1;
    }
    bi->w = w; bi->H = H; bi->data_off = data_off; bi->bpp = bpp;
    bi->header_size = header_size; bi->comp = comp; bi->neg = neg;
    bi->row_bytes = row_bytes; bi->bytespp = bytespp;
    return 0;
}

static inline uint8_t mask_extract(uint32_t v, uint32_t mask) {
    if (mask == 0) return 0;
    int shift = 0;
    while (shift < 32 && ((mask >> shift) & 1u) == 0) shift++;
    uint32_t m = mask >> shift;
    if (m == 0) return 0;
    uint32_t val = (v & mask) >> shift;
    return (uint8_t)((val * 255u + (m >> 1)) / m);
}

/* ---------- 像素格式解码核心（写入调用方缓冲） ----------
   输出尺寸/所需字节数即使容量不足也会填上（便于调用方扩容重试）。
   返回 0 成功；-22 参数无效；-28 输出容量不足；-1 解码失败/格式不支持。 */
long img_decode_to(const uint8_t *buf, size_t len, void *out, size_t out_cap,
                   uint32_t *out_w, uint32_t *out_h, uint32_t *out_need) {
    if (!buf || len < 8) return -1;
    if (out_w) *out_w = 0;
    if (out_h) *out_h = 0;
    if (out_need) *out_need = 0;

    if (buf[0] == 0x89 && buf[1] == 'P' && buf[2] == 'N' && buf[3] == 'G') {
        PngInfo pi;
        if (png_parse(buf, len, &pi) != 0) return -1;
        uint64_t need64 = (uint64_t)pi.width * (uint64_t)pi.height * 4u;
        if (out_w) *out_w = pi.width;
        if (out_h) *out_h = pi.height;
        if (out_need) *out_need = (need64 > 0xFFFFFFFFULL) ? 0xFFFFFFFFu : (uint32_t)need64;
        if (need64 > 0xFFFFFFFFULL) return -1;
        if (!out) return -22;
        if (need64 > (uint64_t)out_cap) return -28;

        PngRowCtx r;
        memset(&r, 0, sizeof(r));
        r.prev = r.buf0;
        r.cur  = r.buf1;
        r.pi = &pi;
        r.out = (uint32_t *)out;
        r.need_filter = 1;
        if (pi.trns_len > 0 && pi.color_type == 0) {
            r.key_g = ((uint32_t)pi.trns[0] << 8) | pi.trns[1];
            r.has_key = 1;
        } else if (pi.trns_len >= 6 && pi.color_type == 2) {
            r.key_r  = ((uint32_t)pi.trns[0] << 8) | pi.trns[1];
            r.key_gc = ((uint32_t)pi.trns[2] << 8) | pi.trns[3];
            r.key_b  = ((uint32_t)pi.trns[4] << 8) | pi.trns[5];
            r.has_key = 1;
        }

        PngSrc s;
        s.buf = buf; s.len = len; s.pos = 8; s.left = 0; s.started = 0;
        if (png_src_byte(&s) < 0 || png_src_byte(&s) < 0) return -1;  /* zlib 2 字节头 */
        size_t raw_total = (pi.raw_stride + 1) * (size_t)pi.height;
        size_t emitted = 0;
        int ir = inflate_deflate_stream(png_src_byte, &s, png_emit, &r,
                                        raw_total, &emitted);
        if (ir != 0 || !r.done || r.y != pi.height) return -1;
        return 0;
    }
    if (buf[0] == 'B' && buf[1] == 'M') {
        BmpInfo bi;
        if (bmp_parse(buf, len, &bi) != 0) return -1;
        uint64_t need64 = (uint64_t)bi.w * (uint64_t)bi.H * 4u;
        if (out_w) *out_w = bi.w;
        if (out_h) *out_h = bi.H;
        if (out_need) *out_need = (need64 > 0xFFFFFFFFULL) ? 0xFFFFFFFFu : (uint32_t)need64;
        if (need64 > 0xFFFFFFFFULL) return -1;
        if (!out) return -22;
        if (need64 > (uint64_t)out_cap) return -28;

        const uint8_t *pal = NULL;
        uint32_t pal_n = 0;
        size_t pal_step = (bi.header_size >= 40) ? 4 : 3;
        if (bi.bpp == 8) {
            size_t pal_off = 14 + (size_t)bi.header_size;
            pal_n = (uint32_t)((bi.data_off - pal_off) / pal_step);
            if (pal_n > 256) pal_n = 256;
            pal = buf + pal_off;
        }
        uint32_t rmask = 0, gmask = 0, bmask = 0, amask = 0;
        int use_masks = 0;
        if (bi.bpp == 16) {
            use_masks = 1;
            if (bi.comp == 3 && len >= 66) {
                rmask = rd32(buf + 54);
                gmask = rd32(buf + 58);
                bmask = rd32(buf + 62);
            } else {
                rmask = 0x7C00u; gmask = 0x03E0u; bmask = 0x001Fu;
            }
        } else if (bi.bpp == 32 && bi.comp == 3 && len >= 66) {
            use_masks = 1;
            rmask = rd32(buf + 54);
            gmask = rd32(buf + 58);
            bmask = rd32(buf + 62);
            amask = (bi.header_size >= 56 && len >= 70) ? rd32(buf + 66) : 0xFF000000u;
            if (rmask == 0 || gmask == 0 || bmask == 0) {
                rmask = 0x00FF0000u; gmask = 0x0000FF00u; bmask = 0x000000FFu;
            }
        }

        uint32_t *out32 = (uint32_t *)out;
        for (uint32_t y = 0; y < bi.H; y++) {
            uint32_t src_row = bi.neg ? y : (bi.H - 1 - y);
            const uint8_t *row = buf + bi.data_off + (size_t)src_row * bi.row_bytes;
            uint32_t *dst = out32 + (size_t)y * bi.w;
            if (bi.bpp == 8) {
                for (uint32_t x = 0; x < bi.w; x++) {
                    uint32_t idx = row[x];
                    if (idx >= pal_n) idx = 0;
                    const uint8_t *p = pal + (size_t)idx * pal_step;
                    dst[x] = px(p[2], p[1], p[0], 255);
                }
            } else if (bi.bpp == 16) {
                const uint8_t *r = row;
                for (uint32_t x = 0; x < bi.w; x++) {
                    uint32_t v = (uint32_t)r[0] | ((uint32_t)r[1] << 8);
                    r += 2;
                    dst[x] = px(mask_extract(v, rmask), mask_extract(v, gmask),
                                mask_extract(v, bmask), 255);
                }
            } else if (bi.bpp == 32 && use_masks) {
                const uint8_t *r = row;
                for (uint32_t x = 0; x < bi.w; x++) {
                    uint32_t v = (uint32_t)r[0] | ((uint32_t)r[1] << 8) |
                                 ((uint32_t)r[2] << 16) | ((uint32_t)r[3] << 24);
                    r += 4;
                    uint8_t a = amask ? mask_extract(v, amask) : 255;
                    dst[x] = px(mask_extract(v, rmask), mask_extract(v, gmask),
                                mask_extract(v, bmask), a);
                }
            } else if (bi.bpp == 32) {
                const uint8_t *r = row;
                for (uint32_t x = 0; x < bi.w; x++) {
                    dst[x] = px(r[2], r[1], r[0], r[3]);
                    r += 4;
                }
            } else {
                const uint8_t *r = row;
                for (uint32_t x = 0; x < bi.w; x++) {
                    dst[x] = px(r[2], r[1], r[0], 255);
                    r += 3;
                }
            }
        }
        return 0;
    }
    return -1;
}

/* ---------- 对外统一入口 ---------- */
/* 只读头部取尺寸：0 成功，-1 非支持格式。 */
int img_size(const uint8_t *buf, size_t len, uint32_t *w, uint32_t *h) {
    if (!buf || len < 8) return -1;
    if (buf[0] == 0x89 && buf[1] == 'P' && buf[2] == 'N' && buf[3] == 'G') {
        PngInfo pi;
        if (png_parse(buf, len, &pi) != 0) return -1;
        if (w) *w = pi.width;
        if (h) *h = pi.height;
        return 0;
    }
    if (buf[0] == 'B' && buf[1] == 'M') {
        BmpInfo bi;
        if (bmp_parse(buf, len, &bi) != 0) return -1;
        if (w) *w = bi.w;
        if (h) *h = bi.H;
        return 0;
    }
    return -1;
}

Bitmap *img_decode(const uint8_t *buf, size_t len) {
    uint32_t w = 0, h = 0;
    if (!buf || len < 8) return NULL;
    if (img_size(buf, len, &w, &h) != 0 || w == 0 || h == 0) return NULL;
    uint64_t bytes = (uint64_t)w * (uint64_t)h * 4u;
    if (bytes == 0 || bytes > 0xFFFFFFFFULL) return NULL;
    Bitmap *bmp = (Bitmap *)kmalloc(sizeof(Bitmap), GFP_KERNEL);
    if (!bmp) return NULL;
    bmp->width  = w;
    bmp->height = h;
    bmp->pitch  = (int32_t)(w * 4);
    bmp->bpp    = 32;
    bmp->data   = (uint32_t *)kmalloc((size_t)bytes, GFP_KERNEL);
    if (!bmp->data) { kfree(bmp); return NULL; }
    uint32_t ow = 0, oh = 0, oneed = 0;
    if (img_decode_to(buf, len, bmp->data, (size_t)bytes, &ow, &oh, &oneed) != 0) {
        kfree(bmp->data);
        kfree(bmp);
        return NULL;
    }
    return bmp;
}
