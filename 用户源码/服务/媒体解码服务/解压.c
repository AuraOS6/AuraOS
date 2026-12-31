/* ============================================================================
 * 服务/媒体/解压.c —— DEFLATE / gzip 解压（自研 RFC1951/1952 实现）
 * 从 服务/软件包管理.c 抽出为应用侧共享模块:
 *   · 服务/媒体/图像解码器.c 的 PNG(IDAT, zlib 流) 需要流式 inflate
 *   · Aura浏览器 的网页 gzip 解码 / deb 安装器需要整块解压
 *
 * 【2026-12-30 性能重写】
 *   旧实现逐位读取（每 bit 一次函数调用）、逐字节输出（每字节一次回调/环形
 *   缓冲写入），解码一张 4K PNG 耗时明显。现在：
 *     · 输入侧带 4KB 缓冲，批量填充 32 位位缓冲；
 *     · 10 位 Huffman 快表一次查表出符号，长码才回退逐位；
 *     · 32KB 滑动窗口直接输出，整窗（而非 1KB 小块）回调，LZ 无重叠时整段拷贝；
 *     · 存储块/固定/动态 Huffman 流式路径与整块 inflate_raw/gzip 共用同一实现。
 * ==========================================================================*/
#include <stdint.h>
#include <stddef.h>
#include <string.h>
#include "解压.h"

/* LZ77 长度/距离表（RFC1951 固定值） */
static const uint16_t LEN_BASE[29]  = {3,4,5,6,7,8,9,10,11,13,15,17,19,23,27,31,35,43,51,59,67,83,99,115,131,163,195,227,258};
static const uint8_t  LEN_EXTRA[29] = {0,0,0,0,0,0,0,0,1,1,1,1,2,2,2,2,3,3,3,3,4,4,4,4,5,5,5,5,0};
static const uint16_t DIST_BASE[30]  = {1,2,3,4,5,7,9,13,17,25,33,49,65,97,129,193,257,385,513,769,1025,1537,2049,3073,4097,6145,8193,12289,16385,24577};
static const uint8_t  DIST_EXTRA[30] = {0,0,0,0,1,1,2,2,3,3,4,4,5,5,6,6,7,7,8,8,9,9,10,10,11,11,12,12,13,13};

/* ---------------- Huffman 表（10 位快表 + canonical 慢路径） ---------------- */
struct huff_table {
    uint16_t counts[16];            /* counts[len] = 码长 len 的符号数 */
    uint16_t offs[16];              /* 码长 len 在 symbols 中的起始下标 */
    uint16_t first_code[16];        /* 码长 len 的首个码字 */
    uint16_t symbols[288];          /* canonical 排列后的符号 */
    uint16_t fast[1024];            /* 10 位查表: (符号<<4)|码长, 0=长码走慢路径 */
    int max_len;
};

/* 位反转：把 canonical 码字(流中先读 MSB)转成快表低位索引 */
static uint32_t huff_rev_bits(uint32_t v, int n) {
    uint32_t r = 0;
    for (int i = 0; i < n; i++) {
        r = (r << 1) | (v & 1u);
        v >>= 1;
    }
    return r;
}

/* 建表：符号按 canonical 顺序填入 symbols，同时铺好 10 位快表 */
static void huff_build(struct huff_table *h, const uint8_t *lengths, int n) {
    memset(h, 0, sizeof(*h));
    int max = 0;
    for (int i = 0; i < n; i++) {
        int len = lengths[i];
        if (len > 0) {
            h->counts[len]++;
            if (len > max) max = len;
        }
    }
    h->max_len = max;
    uint32_t code = 0;
    for (int len = 1; len <= 15; len++) {
        code = (code + h->counts[len - 1]) << 1;
        h->first_code[len] = (uint16_t)code;
    }
    uint16_t cursor[16];
    uint16_t off = 0;
    for (int len = 1; len <= 15; len++) {
        h->offs[len] = off;
        cursor[len] = off;
        off = (uint16_t)(off + h->counts[len]);
    }
    for (int i = 0; i < n; i++) {
        int len = lengths[i];
        if (len > 0) h->symbols[cursor[len]++] = (uint16_t)i;
    }
    for (int len = 1; len <= 15 && len <= 10; len++) {
        uint32_t cnt = h->counts[len];
        if (!cnt) continue;
        for (uint32_t j = 0; j < cnt; j++) {
            uint32_t sym = h->symbols[h->offs[len] + j];
            uint32_t rev = huff_rev_bits((uint32_t)h->first_code[len] + j, len);
            uint16_t ent = (uint16_t)((sym << 4) | (uint32_t)len);
            for (uint32_t idx = rev; idx < 1024u; idx += (1u << len))
                h->fast[idx] = ent;
        }
    }
}

/* ---------------- 流式位读取（4KB 输入缓冲 + 32 位位缓冲） ---------------- */
struct zbits {
    inflate_src_fn src;
    void          *ctx;
    uint8_t        in[4096];
    size_t         ipos;
    size_t         ilen;
    uint32_t       buf;
    int            cnt;
    int            eof;
    int            err;
};

static void zb_fill(struct zbits *b) {
    while (b->cnt <= 24) {
        if (b->ipos >= b->ilen) {
            if (b->eof) return;
            size_t n = 0;
            while (n < sizeof(b->in)) {
                int c = b->src(b->ctx);
                if (c < 0) { b->eof = 1; break; }
                b->in[n++] = (uint8_t)c;
            }
            b->ipos = 0;
            b->ilen = n;
            if (n == 0) return;
        }
        while (b->cnt <= 24 && b->ipos < b->ilen) {
            b->buf |= ((uint32_t)b->in[b->ipos++]) << b->cnt;
            b->cnt += 8;
        }
    }
}

static inline uint32_t zb_bits(struct zbits *b, int n) {
    if (n <= 0) return 0;
    if (b->cnt < n) {
        zb_fill(b);
        if (b->cnt < n) { b->err = 1; return 0; }
    }
    uint32_t v = b->buf & ((1u << n) - 1u);
    b->buf >>= n;
    b->cnt -= n;
    return v;
}

static inline uint32_t zb_peek10(struct zbits *b) {
    if (b->cnt < 10) zb_fill(b);
    return b->buf & 1023u;
}

static inline void zb_consume(struct zbits *b, int n) {
    b->buf >>= n;
    b->cnt -= n;
}

static void zb_align(struct zbits *b) {
    int drop = b->cnt & 7;
    b->buf >>= drop;
    b->cnt -= drop;
}

static inline int huff_decode_fast(struct zbits *b, const struct huff_table *h) {
    uint16_t e = h->fast[zb_peek10(b)];
    if (e) {
        int len = (int)(e & 15u);
        if (b->cnt < len) { b->err = 1; return -1; }
        zb_consume(b, len);
        return (int)(e >> 4);
    }
    /* 10 位以上长码（或非法码）走 canonical 逐位慢路径 */
    uint32_t code = 0;
    for (int len = 1; len <= h->max_len; len++) {
        if (b->cnt < 1) {
            zb_fill(b);
            if (b->cnt < 1) { b->err = 1; return -1; }
        }
        code = (code << 1) | (b->buf & 1u);
        b->buf >>= 1;
        b->cnt--;
        if (h->counts[len] && code >= h->first_code[len] &&
            code < (uint32_t)h->first_code[len] + h->counts[len]) {
            return h->symbols[h->offs[len] + (code - h->first_code[len])];
        }
    }
    b->err = 1;
    return -1;
}

/* ---------------- 32KB 滑动窗口流式输出 ---------------- */
struct zout {
    inflate_dst_fn dst;
    void          *ctx;
    uint8_t        win[32768];
    size_t         pos;
    size_t         total;
    size_t         cap;
};

static inline int zout_flush(struct zout *z, size_t n) {
    if (n == 0) return 0;
    return z->dst(z->ctx, z->win, n) ? -1 : 0;
}

static inline int zout_put(struct zout *z, uint8_t v) {
    if (z->total >= z->cap) return -1;
    z->win[z->pos++] = v;
    z->total++;
    if (z->pos == sizeof(z->win)) {
        if (zout_flush(z, sizeof(z->win))) return -1;
        z->pos = 0;
    }
    return 0;
}

static int zout_copy(struct zout *z, uint32_t dist, uint32_t len) {
    if (dist == 0 || (size_t)dist > z->total) return -1;
    if ((size_t)len > z->cap - z->total) return -1;
    if ((size_t)dist >= (size_t)len) {
        /* 无重叠重复：整段拷贝（dist==32768 时源/目标同槽，memmove 安全） */
        uint32_t src = (uint32_t)((z->total - dist) & 32767u);
        while (len > 0) {
            size_t room = sizeof(z->win) - z->pos;
            size_t n = len < room ? len : room;
            if (src + n <= sizeof(z->win)) {
                memmove(z->win + z->pos, z->win + src, n);
            } else {
                size_t n1 = sizeof(z->win) - src;
                memmove(z->win + z->pos, z->win + src, n1);
                memmove(z->win + z->pos + n1, z->win, n - n1);
            }
            z->pos += n;
            src = (uint32_t)((src + n) & 32767u);
            z->total += n;
            len -= (uint32_t)n;
            if (z->pos == sizeof(z->win)) {
                if (zout_flush(z, sizeof(z->win))) return -1;
                z->pos = 0;
            }
        }
        return 0;
    }
    /* 重叠重复（如 dist=1 的长游程）：逐字节，保证读取到刚写入的字节 */
    while (len-- > 0) {
        uint8_t v = z->win[(z->total - dist) & 32767u];
        if (zout_put(z, v)) return -1;
    }
    return 0;
}

/* ---------------- 流式 DEFLATE 解码（核心） ---------------- */
int inflate_deflate_stream(inflate_src_fn src, void *src_ctx,
                           inflate_dst_fn dst, void *dst_ctx,
                           size_t out_cap, size_t *out_len) {
    if (!src || !dst) return -1;
    struct zbits b;
    b.src = src; b.ctx = src_ctx; b.ipos = 0; b.ilen = 0;
    b.buf = 0; b.cnt = 0; b.eof = 0; b.err = 0;
    struct zout z;
    z.dst = dst; z.ctx = dst_ctx; z.pos = 0; z.total = 0; z.cap = out_cap;

    int final = 0;
    while (!final) {
        if (b.err) return -1;
        final = (int)zb_bits(&b, 1);
        int btype = (int)zb_bits(&b, 2);
        if (b.err) return -1;
        if (btype == 0) {
            zb_align(&b);
            uint16_t len = (uint16_t)zb_bits(&b, 16);
            uint16_t nlen = (uint16_t)zb_bits(&b, 16);
            if (b.err) return -1;
            if ((uint16_t)(len ^ 0xFFFF) != nlen) return -1;
            for (uint32_t i = 0; i < len; i++) {
                int c = (int)zb_bits(&b, 8);
                if (b.err) return -1;
                if (zout_put(&z, (uint8_t)c)) return -1;
            }
            continue;
        }
        struct huff_table lit, dist;
        if (btype == 1) {
            uint8_t ll[288];
            for (int i = 0; i <= 143; i++) ll[i] = 8;
            for (int i = 144; i <= 255; i++) ll[i] = 9;
            for (int i = 256; i <= 279; i++) ll[i] = 7;
            for (int i = 280; i <= 287; i++) ll[i] = 8;
            huff_build(&lit, ll, 288);
            uint8_t dd[30];
            for (int i = 0; i < 30; i++) dd[i] = 5;
            huff_build(&dist, dd, 30);
        } else if (btype == 2) {
            int hlit = (int)zb_bits(&b, 5) + 257;
            int hdist = (int)zb_bits(&b, 5) + 1;
            int hclen = (int)zb_bits(&b, 4) + 4;
            if (b.err) return -1;
            static const uint8_t CL_ORDER[19] = {16,17,18,0,8,7,9,6,10,5,11,4,12,3,13,2,14,1,15};
            uint8_t clcl[19];
            memset(clcl, 0, sizeof(clcl));
            for (int i = 0; i < hclen; i++) clcl[CL_ORDER[i]] = (uint8_t)zb_bits(&b, 3);
            if (b.err) return -1;
            struct huff_table cltab;
            huff_build(&cltab, clcl, 19);
            uint8_t lengths[288 + 32];
            int n = 0;
            while (n < hlit + hdist) {
                int sym = huff_decode_fast(&b, &cltab);
                if (sym < 0) return -1;
                if (sym < 16) {
                    lengths[n++] = (uint8_t)sym;
                } else if (sym == 16) {
                    if (n == 0) return -1;
                    int rep = 3 + (int)zb_bits(&b, 2);
                    uint8_t prev = lengths[n - 1];
                    while (rep-- && n < hlit + hdist) lengths[n++] = prev;
                } else if (sym == 17) {
                    int rep = 3 + (int)zb_bits(&b, 3);
                    while (rep-- && n < hlit + hdist) lengths[n++] = 0;
                } else {
                    int rep = 11 + (int)zb_bits(&b, 7);
                    while (rep-- && n < hlit + hdist) lengths[n++] = 0;
                }
                if (b.err) return -1;
            }
            huff_build(&lit, lengths, hlit);
            huff_build(&dist, lengths + hlit, hdist);
        } else {
            return -1;
        }
        for (;;) {
            int sym = huff_decode_fast(&b, &lit);
            if (sym < 0) return -1;
            if (sym < 256) {
                if (zout_put(&z, (uint8_t)sym)) return -1;
            } else if (sym == 256) {
                break;
            } else {
                int li = sym - 257;
                if (li < 0 || li > 28) return -1;
                int len = LEN_BASE[li] + (int)zb_bits(&b, LEN_EXTRA[li]);
                if (b.err) return -1;
                int dsym = huff_decode_fast(&b, &dist);
                if (dsym < 0 || dsym > 29) return -1;
                int d = DIST_BASE[dsym] + (int)zb_bits(&b, DIST_EXTRA[dsym]);
                if (b.err) return -1;
                if (zout_copy(&z, (uint32_t)d, (uint32_t)len)) return -1;
            }
        }
    }
    if (zout_flush(&z, z.pos)) return -1;
    if (out_len) *out_len = z.total;
    return 0;
}

/* ---------------- 整块接口（gzip / 裸 DEFLATE） ---------------- */
struct mem_in {
    const uint8_t *p;
    size_t len;
    size_t pos;
};

static int mem_src(void *ctx) {
    struct mem_in *m = (struct mem_in *)ctx;
    if (m->pos >= m->len) return -1;
    return m->p[m->pos++];
}

struct mem_out {
    uint8_t *p;
    size_t len;
    size_t pos;
};

static int mem_dst(void *ctx, const uint8_t *data, size_t n) {
    struct mem_out *m = (struct mem_out *)ctx;
    if (n > m->len - m->pos) return -1;
    memcpy(m->p + m->pos, data, n);
    m->pos += n;
    return 0;
}

int inflate_raw(const uint8_t *in, size_t in_len, uint8_t *out, size_t out_cap, size_t *out_len) {
    if (!in || in_len == 0 || !out) return -1;
    struct mem_in mi = { in, in_len, 0 };
    struct mem_out mo = { out, out_cap, 0 };
    size_t total = 0;
    if (inflate_deflate_stream(mem_src, &mi, mem_dst, &mo, out_cap, &total) != 0) return -1;
    if (out_len) *out_len = total;
    return 0;
}

int gzip_decompress(const uint8_t *src, size_t src_size, uint8_t *dst, size_t dst_cap, size_t *dst_len) {
    if (!src || src_size < 10 || src[0] != 0x1F || src[1] != 0x8B) return -1;
    if (src[2] != 8) return -1;                        /* CM=deflate */
    size_t p = 10;
    uint8_t flg = src[3];
    if (flg & 0x04) { if (p + 2 > src_size) return -1; p += 2 + (src[p] | (src[p + 1] << 8)); }
    if (flg & 0x08) { while (p < src_size && src[p]) p++; p++; }
    if (flg & 0x10) { while (p < src_size && src[p]) p++; p++; }
    if (flg & 0x02) p += 2;
    if (p >= src_size) return -1;
    return inflate_raw(src + p, src_size - p, dst, dst_cap, dst_len);
}
