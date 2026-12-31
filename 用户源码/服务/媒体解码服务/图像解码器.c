/* ============================================================================
 * 图像解码器.c —— 自研图像解码器（不依赖任何外部库）
 *
 * 支持格式：
 *   - PNG：非隔行与 Adam7 隔行；颜色类型 0(灰度)/2(RGB)/3(调色板)/4(灰度+Alpha)/6(RGBA)；
 *          位深 1/2/4/8（灰度/调色板）与 8/16（RGB/RGBA 系列，16bit 四舍五入到 8bit）；
 *          PLTE 调色板、tRNS 透明色/调色板 Alpha；
 *          IDAT 用 zlib 封装，本解码器复用已有的流式 inflate 做 DEFLATE。
 *   - BMP：8bit 调色板 / 16bit(555、565 或 BI_BITFIELDS) / 24bit / 32bit，
 *          支持自下而上与自上而下（负高度）；32bit BI_RGB 全零 alpha 视为不透明。
 *
 * 解码结果统一为 ARGB 像素(0xAARRGGBB，与窗口管理模块 gc_draw_bitmap 一致)。
 *
 * 直调接口 img_decode_to() 不依赖堆分配：IDAT 流式解压 + 逐行滤波/转换后直接
 * 写入调用方输出缓冲，供 /run/aura系统服务/媒体解码服务/图像解码服务.aua 的导出函数使用，
 * 调用发生在调用方进程的用户态，不经过内核。旧的 img_decode() 仍保留（内部
 * 用 kmalloc 包一层 Bitmap），供历史调用方使用。
 *
 * 【2026-12-30 性能/效果迭代】
 *   · 解压侧：10 位 Huffman 快表 + 4KB 输入缓冲 + 32KB 整窗输出（见 解压.c）；
 *   · PNG 行处理：按整行批量拷贝，滤波/转 ARGB 热路径按位深与通道特化，
 *     调色板预展开 ARGB、RGBA8/RGB8 去每像素分支，16bit 改用四舍五入降位；
 *   · 新增 Adam7 隔行 PNG 解码；
 *   · BMP 16/32bit 位域快路径（555/565/BGRA）、32bit BI_RGB 全零 alpha 兼容。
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
/* BMP 字段为小端 */
static uint32_t le32(const uint8_t *p) {
    return (uint32_t)p[0] | ((uint32_t)p[1] << 8) |
           ((uint32_t)p[2] << 16) | ((uint32_t)p[3] << 24);
}
static uint16_t le16(const uint8_t *p) {
    return (uint16_t)((uint16_t)p[0] | ((uint16_t)p[1] << 8));
}

/* 把 RGB(A) 像素写为 0xAARRGGBB */
static inline uint32_t px(uint8_t r, uint8_t g, uint8_t b, uint8_t a) {
    return ((uint32_t)a << 24) | ((uint32_t)r << 16) | ((uint32_t)g << 8) | b;
}

/* 16bit 样本四舍五入到 8bit：round(v / 257) */
static inline uint8_t u16_to_u8(uint32_t v) {
    return (uint8_t)((v + 128u) / 257u);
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
    if (interlace > 1) return -1;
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

/* ---------- PNG 逐行滤波 + 转 ARGB（含 Adam7 隔行） ---------- */
static const uint8_t PNG_X0[7] = {0, 4, 0, 2, 0, 1, 0};
static const uint8_t PNG_Y0[7] = {0, 0, 4, 0, 2, 0, 1};
static const uint8_t PNG_DX[7] = {8, 8, 4, 4, 2, 2, 1};
static const uint8_t PNG_DY[7] = {8, 8, 8, 4, 4, 2, 2};

typedef struct {
    const PngInfo *pi;
    uint8_t  buf0[65536];
    uint8_t  buf1[65536];
    uint8_t *prev;
    uint8_t *cur;
    size_t   col;
    size_t   stride;
    int      need_filter;
    int      filter;
    int      done;
    int      has_key;
    uint32_t key_g;
    uint32_t key_r, key_gc, key_b;
    uint32_t *out;
    uint32_t pal_argb[256];
    int      pass;
    uint32_t pass_w, pass_h, pass_y;
    uint32_t x0, y0, dx, dy;
} PngRowCtx;

/* 计算当前/下一非空 pass 的几何并切换，返回 1 成功，0 全部结束 */
static int png_next_pass(PngRowCtx *r) {
    const PngInfo *pi = r->pi;
    for (;;) {
        uint32_t x0, y0, dx, dy;
        if (!pi->interlace) {
            if (r->pass > 0) return 0;
            x0 = 0; y0 = 0; dx = 1; dy = 1;
            r->pass++;
        } else {
            if (r->pass >= 7) return 0;
            int p = r->pass++;
            x0 = PNG_X0[p]; y0 = PNG_Y0[p]; dx = PNG_DX[p]; dy = PNG_DY[p];
        }
        if (pi->width <= x0 || pi->height <= y0) continue;
        uint32_t pw = (pi->width - x0 + dx - 1) / dx;
        uint32_t ph = (pi->height - y0 + dy - 1) / dy;
        if (pw == 0 || ph == 0) continue;
        size_t stride = ((size_t)pw * (size_t)pi->bits_per_pixel + 7) / 8;
        if (stride == 0 || stride > 65536) return 0;
        r->x0 = x0; r->y0 = y0; r->dx = dx; r->dy = dy;
        r->pass_w = pw; r->pass_h = ph; r->pass_y = 0;
        r->stride = stride;
        r->col = 0;
        r->need_filter = 1;
        memset(r->prev, 0, stride);
        return 1;
    }
}

static void png_unfilter_row(uint8_t *cur, const uint8_t *prev, size_t stride, int bpp, int filter) {
    size_t bp = (size_t)bpp;
    switch (filter) {
    case 0:
        break;
    case 1:
        for (size_t i = bp; i < stride; i++)
            cur[i] = (uint8_t)(cur[i] + cur[i - bp]);
        break;
    case 2:
        for (size_t i = 0; i < stride; i++)
            cur[i] = (uint8_t)(cur[i] + prev[i]);
        break;
    case 3:
        for (size_t i = 0; i < bp && i < stride; i++)
            cur[i] = (uint8_t)(cur[i] + (prev[i] >> 1));
        for (size_t i = bp; i < stride; i++)
            cur[i] = (uint8_t)(cur[i] + ((cur[i - bp] + prev[i]) >> 1));
        break;
    default:
        for (size_t i = 0; i < bp && i < stride; i++)
            cur[i] = (uint8_t)(cur[i] + prev[i]);          /* Paeth(0,b,0)=b */
        for (size_t i = bp; i < stride; i++) {
            int a = cur[i - bp];
            int b = prev[i];
            int c = prev[i - bp];
            int p = a + b - c;
            int pa = p > a ? p - a : a - p;
            int pb = p > b ? p - b : b - p;
            int pc = p > c ? p - c : c - p;
            int pr = (pa <= pb && pa <= pc) ? a : (pb <= pc ? b : c);
            cur[i] = (uint8_t)(cur[i] + pr);
        }
        break;
    }
}

/* 一行已反滤波的 PNG 样本 → ARGB 输出（按 pass 的 x0/y0/dx/dy 落位） */
static void png_row_to_argb(PngRowCtx *r, const uint8_t *cur, uint32_t w) {
    const PngInfo *pi = r->pi;
    uint32_t *d = r->out + ((size_t)(r->y0 + r->pass_y * r->dy) * pi->width + r->x0);
    uint32_t step = r->dx;
    int depth = pi->bit_depth;

    if (pi->color_type == 3) {
        const uint32_t *pal = r->pal_argb;
        if (depth == 8) {
            for (uint32_t x = 0; x < w; x++, d += step) *d = pal[cur[x]];
        } else if (depth == 4) {
            for (uint32_t x = 0; x < w; x++, d += step) {
                uint8_t b = cur[x >> 1];
                *d = pal[(x & 1u) ? (b & 0x0Fu) : (b >> 4)];
            }
        } else if (depth == 2) {
            for (uint32_t x = 0; x < w; x++, d += step) {
                uint8_t b = cur[x >> 2];
                *d = pal[(b >> (6 - 2 * (int)(x & 3u))) & 0x03u];
            }
        } else {
            for (uint32_t x = 0; x < w; x++, d += step) {
                uint8_t b = cur[x >> 3];
                *d = pal[(b >> (7 - (int)(x & 7u))) & 0x01u];
            }
        }
        return;
    }

    if (pi->color_type == 0) {
        if (depth == 16) {
            for (uint32_t x = 0; x < w; x++, d += step) {
                uint32_t raw = ((uint32_t)cur[x * 2] << 8) | cur[x * 2 + 1];
                uint8_t g = u16_to_u8(raw);
                uint8_t a = (r->has_key && raw == r->key_g) ? 0 : 255;
                *d = px(g, g, g, a);
            }
        } else if (depth == 8) {
            if (!r->has_key) {
                for (uint32_t x = 0; x < w; x++, d += step) {
                    uint32_t g = cur[x];
                    *d = 0xFF000000u | (g << 16) | (g << 8) | g;
                }
            } else {
                for (uint32_t x = 0; x < w; x++, d += step) {
                    uint32_t raw = cur[x];
                    uint32_t g = raw;
                    uint8_t a = (raw == r->key_g) ? 0 : 255;
                    *d = px((uint8_t)g, (uint8_t)g, (uint8_t)g, a);
                }
            }
        } else {
            uint32_t scale = (depth == 4) ? 17u : (depth == 2) ? 85u : 255u;
            for (uint32_t x = 0; x < w; x++, d += step) {
                uint32_t raw;
                if (depth == 4) {
                    uint8_t b = cur[x >> 1];
                    raw = (x & 1u) ? (b & 0x0Fu) : (b >> 4);
                } else if (depth == 2) {
                    raw = (cur[x >> 2] >> (6 - 2 * (int)(x & 3u))) & 0x03u;
                } else {
                    raw = (cur[x >> 3] >> (7 - (int)(x & 7u))) & 0x01u;
                }
                uint8_t g = (uint8_t)(raw ? (raw * scale) : 0);
                uint8_t a = (r->has_key && raw == r->key_g) ? 0 : 255;
                *d = px(g, g, g, a);
            }
        }
        return;
    }

    if (pi->color_type == 2) {
        if (depth == 16) {
            for (uint32_t x = 0; x < w; x++, d += step) {
                const uint8_t *p = cur + (size_t)x * 6;
                uint32_t rv = ((uint32_t)p[0] << 8) | p[1];
                uint32_t gv = ((uint32_t)p[2] << 8) | p[3];
                uint32_t bv = ((uint32_t)p[4] << 8) | p[5];
                uint8_t a = (r->has_key && rv == r->key_r && gv == r->key_gc && bv == r->key_b) ? 0 : 255;
                *d = px(u16_to_u8(rv), u16_to_u8(gv), u16_to_u8(bv), a);
            }
        } else if (!r->has_key) {
            const uint8_t *p = cur;
            for (uint32_t x = 0; x < w; x++, p += 3, d += step)
                *d = 0xFF000000u | ((uint32_t)p[0] << 16) | ((uint32_t)p[1] << 8) | p[2];
        } else {
            const uint8_t *p = cur;
            for (uint32_t x = 0; x < w; x++, p += 3, d += step) {
                uint32_t rv = p[0], gv = p[1], bv = p[2];
                uint8_t a = (rv == r->key_r && gv == r->key_gc && bv == r->key_b) ? 0 : 255;
                *d = px(p[0], p[1], p[2], a);
            }
        }
        return;
    }

    if (pi->color_type == 4) {
        if (depth == 16) {
            for (uint32_t x = 0; x < w; x++, d += step) {
                const uint8_t *p = cur + (size_t)x * 4;
                uint8_t g = u16_to_u8(((uint32_t)p[0] << 8) | p[1]);
                uint8_t a = u16_to_u8(((uint32_t)p[2] << 8) | p[3]);
                *d = px(g, g, g, a);
            }
        } else {
            const uint8_t *p = cur;
            for (uint32_t x = 0; x < w; x++, p += 2, d += step) {
                uint8_t g = p[0];
                *d = ((uint32_t)p[1] << 24) | ((uint32_t)g << 16) | ((uint32_t)g << 8) | g;
            }
        }
        return;
    }

    /* color_type == 6 (RGBA) */
    if (depth == 16) {
        for (uint32_t x = 0; x < w; x++, d += step) {
            const uint8_t *p = cur + (size_t)x * 8;
            *d = px(u16_to_u8(((uint32_t)p[0] << 8) | p[1]),
                    u16_to_u8(((uint32_t)p[2] << 8) | p[3]),
                    u16_to_u8(((uint32_t)p[4] << 8) | p[5]),
                    u16_to_u8(((uint32_t)p[6] << 8) | p[7]));
        }
    } else {
        const uint8_t *p = cur;
        for (uint32_t x = 0; x < w; x++, p += 4, d += step) {
            uint32_t v;
            memcpy(&v, p, 4);   /* 小端内存: A B G R → 目标 0xAARRGGBB */
            *d = (v & 0xFF000000u) | ((v & 0x000000FFu) << 16) |
                 (v & 0x0000FF00u) | ((v >> 16) & 0x000000FFu);
        }
    }
}

static void png_finish_row(PngRowCtx *r) {
    png_unfilter_row(r->cur, r->prev, r->stride, r->pi->filter_bpp, r->filter);
    png_row_to_argb(r, r->cur, r->pass_w);
    uint8_t *t = r->prev;
    r->prev = r->cur;
    r->cur = t;
    r->pass_y++;
    if (r->pass_y >= r->pass_h) {
        if (!png_next_pass(r)) r->done = 1;
        else r->done = 0;
    }
    r->col = 0;
    r->need_filter = 1;
}

static int png_emit(void *ctx, const uint8_t *data, size_t len) {
    PngRowCtx *r = (PngRowCtx *)ctx;
    size_t off = 0;
    while (off < len) {
        if (r->done) return -1;                           /* 输入行数超出图像高度 */
        if (r->need_filter) {
            r->filter = data[off++];
            if (r->filter > 4) return -1;
            r->need_filter = 0;
            continue;
        }
        size_t rem = r->stride - r->col;
        size_t take = len - off;
        if (take > rem) take = rem;
        memcpy(r->cur + r->col, data + off, take);
        r->col += take;
        off += take;
        if (r->col == r->stride) png_finish_row(r);
    }
    return 0;
}

static size_t png_raw_total(const PngInfo *pi) {
    if (!pi->interlace) return (pi->raw_stride + 1) * (size_t)pi->height;
    size_t total = 0;
    for (int p = 0; p < 7; p++) {
        uint32_t x0 = PNG_X0[p], y0 = PNG_Y0[p];
        uint32_t dx = PNG_DX[p], dy = PNG_DY[p];
        if (pi->width <= x0 || pi->height <= y0) continue;
        uint32_t pw = (pi->width - x0 + dx - 1) / dx;
        uint32_t ph = (pi->height - y0 + dy - 1) / dy;
        if (pw == 0 || ph == 0) continue;
        size_t stride = ((size_t)pw * (size_t)pi->bits_per_pixel + 7) / 8;
        total += (stride + 1) * (size_t)ph;
    }
    return total;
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
    uint32_t data_off = le32(buf + 10);
    int32_t w_s = (int32_t)le32(buf + 18);
    int32_t h_s = (int32_t)le32(buf + 22);
    uint32_t header_size = le32(buf + 14);
    uint16_t bpp = le16(buf + 28);
    uint32_t comp = le32(buf + 30);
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
        r.pass = 0;
        if (pi.color_type == 3) {
            for (uint32_t i = 0; i < 256; i++) {
                uint32_t idx = (i < pi.pal_n) ? i : 0;
                const uint8_t *p = pi.pal + (size_t)idx * 3;
                r.pal_argb[i] = px(p[0], p[1], p[2], pi.pal_a[idx]);
            }
        }
        if (pi.trns_len > 0 && pi.color_type == 0) {
            r.key_g = ((uint32_t)pi.trns[0] << 8) | pi.trns[1];
            r.has_key = 1;
        } else if (pi.trns_len >= 6 && pi.color_type == 2) {
            r.key_r  = ((uint32_t)pi.trns[0] << 8) | pi.trns[1];
            r.key_gc = ((uint32_t)pi.trns[2] << 8) | pi.trns[3];
            r.key_b  = ((uint32_t)pi.trns[4] << 8) | pi.trns[5];
            r.has_key = 1;
        }
        if (!png_next_pass(&r)) return -1;

        size_t raw_total = png_raw_total(&pi);
        if (raw_total == 0) return -1;

        PngSrc s;
        s.buf = buf; s.len = len; s.pos = 8; s.left = 0; s.started = 0;
        if (png_src_byte(&s) < 0 || png_src_byte(&s) < 0) return -1;  /* zlib 2 字节头 */
        size_t emitted = 0;
        int ir = inflate_deflate_stream(png_src_byte, &s, png_emit, &r,
                                        raw_total, &emitted);
        if (ir != 0 || !r.done) return -1;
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

        uint32_t pal_argb[256];
        uint32_t pal_n = 0;
        if (bi.bpp == 8) {
            size_t pal_step = (bi.header_size >= 40) ? 4 : 3;
            size_t pal_off = 14 + (size_t)bi.header_size;
            pal_n = (uint32_t)((bi.data_off - pal_off) / pal_step);
            if (pal_n > 256) pal_n = 256;
            const uint8_t *pal = buf + pal_off;
            for (uint32_t i = 0; i < 256; i++) {
                uint32_t idx = (i < pal_n) ? i : 0;
                const uint8_t *p = pal + (size_t)idx * pal_step;
                pal_argb[i] = px(p[2], p[1], p[0], 255);
            }
        }
        uint32_t rmask = 0, gmask = 0, bmask = 0, amask = 0;
        int use_masks = 0;
        if (bi.bpp == 16) {
            use_masks = 1;
            if (bi.comp == 3 && len >= 66) {
                rmask = le32(buf + 54);
                gmask = le32(buf + 58);
                bmask = le32(buf + 62);
            } else {
                rmask = 0x7C00u; gmask = 0x03E0u; bmask = 0x001Fu;
            }
        } else if (bi.bpp == 32 && bi.comp == 3 && len >= 66) {
            use_masks = 1;
            rmask = le32(buf + 54);
            gmask = le32(buf + 58);
            bmask = le32(buf + 62);
            amask = (bi.header_size >= 56 && len >= 70) ? le32(buf + 66) : 0xFF000000u;
            if (rmask == 0 || gmask == 0 || bmask == 0) {
                rmask = 0x00FF0000u; gmask = 0x0000FF00u; bmask = 0x000000FFu;
            }
        }
        /* 32bit BI_RGB 的第 4 字节规范上是未定义；全图 alpha 全 0 时按不透明处理，
           否则保留其 alpha（避免常见 32bit BMP 被整张解成全透明）。 */
        int bmp32_any_alpha = 0;
        if (bi.bpp == 32 && !use_masks) {
            size_t total = bi.row_bytes * (size_t)bi.H;
            for (size_t i = 3; i < total; i += 4) {
                if (buf[bi.data_off + i] != 0) { bmp32_any_alpha = 1; break; }
            }
        }

        uint32_t *out32 = (uint32_t *)out;
        int fast16_555 = (bi.bpp == 16 && rmask == 0x7C00u && gmask == 0x03E0u && bmask == 0x001Fu);
        int fast16_565 = (bi.bpp == 16 && rmask == 0xF800u && gmask == 0x07E0u && bmask == 0x001Fu);
        int fast32_bgra = (bi.bpp == 32 && use_masks &&
                           rmask == 0x00FF0000u && gmask == 0x0000FF00u && bmask == 0x000000FFu &&
                           (amask == 0xFF000000u || amask == 0u));
        int fast32_bgrx = (bi.bpp == 32 && use_masks &&
                           rmask == 0xFF000000u && gmask == 0x00FF0000u && bmask == 0x0000FF00u &&
                           amask == 0x000000FFu);
        for (uint32_t y = 0; y < bi.H; y++) {
            uint32_t src_row = bi.neg ? y : (bi.H - 1 - y);
            const uint8_t *row = buf + bi.data_off + (size_t)src_row * bi.row_bytes;
            uint32_t *dst = out32 + (size_t)y * bi.w;
            if (bi.bpp == 8) {
                for (uint32_t x = 0; x < bi.w; x++) dst[x] = pal_argb[row[x]];
            } else if (bi.bpp == 16 && fast16_555) {
                const uint8_t *r = row;
                for (uint32_t x = 0; x < bi.w; x++, r += 2) {
                    uint32_t v = (uint32_t)r[0] | ((uint32_t)r[1] << 8);
                    uint32_t r5 = (v >> 10) & 31u, g5 = (v >> 5) & 31u, b5 = v & 31u;
                    dst[x] = px((uint8_t)((r5 << 3) | (r5 >> 2)),
                                (uint8_t)((g5 << 3) | (g5 >> 2)),
                                (uint8_t)((b5 << 3) | (b5 >> 2)), 255);
                }
            } else if (bi.bpp == 16 && fast16_565) {
                const uint8_t *r = row;
                for (uint32_t x = 0; x < bi.w; x++, r += 2) {
                    uint32_t v = (uint32_t)r[0] | ((uint32_t)r[1] << 8);
                    uint32_t r5 = (v >> 11) & 31u, g6 = (v >> 5) & 63u, b5 = v & 31u;
                    dst[x] = px((uint8_t)((r5 << 3) | (r5 >> 2)),
                                (uint8_t)((g6 << 2) | (g6 >> 4)),
                                (uint8_t)((b5 << 3) | (b5 >> 2)), 255);
                }
            } else if (bi.bpp == 16) {
                const uint8_t *r = row;
                for (uint32_t x = 0; x < bi.w; x++, r += 2) {
                    uint32_t v = (uint32_t)r[0] | ((uint32_t)r[1] << 8);
                    dst[x] = px(mask_extract(v, rmask), mask_extract(v, gmask),
                                mask_extract(v, bmask), 255);
                }
            } else if (bi.bpp == 32 && fast32_bgra) {
                const uint8_t *r = row;
                for (uint32_t x = 0; x < bi.w; x++, r += 4) {
                    uint32_t v;
                    memcpy(&v, r, 4);
                    dst[x] = (amask == 0xFF000000u) ? v : (0xFF000000u | (v & 0x00FFFFFFu));
                }
            } else if (bi.bpp == 32 && fast32_bgrx) {
                const uint8_t *r = row;
                for (uint32_t x = 0; x < bi.w; x++, r += 4) {
                    uint32_t v;
                    memcpy(&v, r, 4);
                    dst[x] = ((v & 0x000000FFu) << 24) | ((v & 0xFFFFFF00u) >> 8);
                }
            } else if (bi.bpp == 32 && use_masks) {
                const uint8_t *r = row;
                for (uint32_t x = 0; x < bi.w; x++, r += 4) {
                    uint32_t v = (uint32_t)r[0] | ((uint32_t)r[1] << 8) |
                                 ((uint32_t)r[2] << 16) | ((uint32_t)r[3] << 24);
                    uint8_t a = amask ? mask_extract(v, amask) : 255;
                    dst[x] = px(mask_extract(v, rmask), mask_extract(v, gmask),
                                mask_extract(v, bmask), a);
                }
            } else if (bi.bpp == 32) {
                const uint8_t *r = row;
                if (bmp32_any_alpha) {
                    for (uint32_t x = 0; x < bi.w; x++, r += 4) dst[x] = px(r[2], r[1], r[0], r[3]);
                } else {
                    for (uint32_t x = 0; x < bi.w; x++, r += 4) dst[x] = px(r[2], r[1], r[0], 255);
                }
            } else {
                const uint8_t *r = row;
                for (uint32_t x = 0; x < bi.w; x++, r += 3) dst[x] = px(r[2], r[1], r[0], 255);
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
