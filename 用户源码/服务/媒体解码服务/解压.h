/* 服务/媒体/解压.h —— DEFLATE/gzip 解压接口(实现见 服务/媒体/解压.c) */
#ifndef MEDIA_INFLATE_H
#define MEDIA_INFLATE_H

#include <stddef.h>
#include <stdint.h>

/* 裸 DEFLATE 流(无头); PNG 的 IDAT 跳过 2 字节 zlib 头后调用。返回 0 成功。 */
int inflate_raw(const uint8_t *in, size_t in_len, uint8_t *out, size_t out_cap, size_t *out_len);

/* 流式裸 DEFLATE（无头）：
   - src(ctx) 逐字节取压缩数据，0..255；返回负值表示输入结束；
   - dst(ctx, data, len) 增量接收解压输出，返回 0 成功；
   - 解码器内部用 32KB 滑动窗口，不需要调用方提供整块解压缓冲。
   返回 0 成功（*out_len=输出总字节数），-1 失败。 */
typedef int (*inflate_src_fn)(void *ctx);
typedef int (*inflate_dst_fn)(void *ctx, const uint8_t *data, size_t len);
int inflate_deflate_stream(inflate_src_fn src, void *src_ctx,
                           inflate_dst_fn dst, void *dst_ctx,
                           size_t out_cap, size_t *out_len);

/* gzip(RFC1952) 完整流解压。返回 0 成功。 */
int gzip_decompress(const uint8_t *src, size_t src_size, uint8_t *dst, size_t dst_cap, size_t *dst_len);

#endif /* MEDIA_INFLATE_H */
