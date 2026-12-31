/* ============================================================================
 * 图像解码服务.c — /run/aura系统服务/媒体解码服务/图像解码服务.aua
 * ----------------------------------------------------------------------------
 * 以“用户态共享服务库”形式提供图像解码能力（PNG/BMP → ARGB）：
 *   内核引导时把本 .aua 作为共享服务镜像映射进每个应用的私有地址空间，
 *   应用直接调用导出的 aura_img_decode / aura_img_size 函数即可 ——
 *   调用发生在调用方自己的 CPL3 上下文，不经过内核 syscall/中转。
 *
 * 导出符号（服务共享装载器直接绑定，符号必须以 aura_ 开头）：
 *   aura_img_decode(输入, 输入长度, 输出, 输出容量, *宽, *高, *所需) -> 0 / -28 / -1
 *   aura_img_size  (输入, 输入长度, *宽, *高) -> 0 / -1
 *
 * 关键约定：
 *   · 输出容量不足返回 -28，同时已填好 *宽 / *高 / *所需，调用方可据此扩容重试；
 *   · 传入 输出=NULL 或 输出容量=0 时作为“只查询”模式：只校验头部并填
 *     *宽 / *高 / *所需，合法图像返回 0，不写入任何像素；
 *   · 实现为无堆分配：流式解压 + 逐行滤波直接写入输出缓冲，不产生任何堆分配
 *     或系统调用；同一份共享代码可被多个进程并发调用（只读 .text/.rodata，
 *     全部工作状态在各自调用栈上）。
 *
 * 【2026-12-30】配合 图像解码器.c 速度/效果升级（Adam7 隔行、10 位 Huffman
 *   快表、整行批量滤波、16bit 四舍五入、BMP 32bit alpha 兼容等），服务入口
 *   新增只查询模式并统一参数校验/结果回填。
 * ==========================================================================*/
#include <stdint.h>
#include <stddef.h>
#include <string.h>
#include "libc/ulib.h"
#include "Aura服务.h"

extern int   img_size(const uint8_t *buf, size_t len, uint32_t *w, uint32_t *h);
extern long  img_decode_to(const uint8_t *buf, size_t len, void *out, size_t out_cap,
                           uint32_t *out_w, uint32_t *out_h, uint32_t *out_need);

/* ---- 自包含桩：本 ELF 作为共享服务镜像被装载，必须没有任何未定义符号。
   直接调用路径（aura_img_*）只走纯计算，不会触碰这些桩；它们仅供 usys.o 的
   kmalloc/kfree 包装函数引用（历史 libc 对象链接需要）。 ---- */
void *kapi_kmalloc(size_t size, gfp_t flags) { (void)size; (void)flags; return 0; }
void kapi_kfree(void *p) { (void)p; }

long aura_img_size(const void *输入, uint32_t 输入长度, uint32_t *宽, uint32_t *高) {
    if (!输入 || 输入长度 < 8) return -1;
    uint32_t w = 0, h = 0;
    if (img_size((const uint8_t *)输入, (size_t)输入长度, &w, &h) != 0) return -1;
    if (宽) *宽 = w;
    if (高) *高 = h;
    return 0;
}

long aura_img_decode(const void *输入, uint32_t 输入长度,
                     void *输出, uint32_t 输出容量,
                     uint32_t *宽, uint32_t *高, uint32_t *所需) {
    if (!输入 || 输入长度 < 8) return -1;
    uint32_t w = 0, h = 0, need = 0;
    if (!输出 || 输出容量 == 0) {
        /* 只查询模式：解析头部并回填尺寸/所需字节数，不写像素。 */
        long r = img_decode_to((const uint8_t *)输入, (size_t)输入长度,
                               NULL, 0, &w, &h, &need);
        if (宽) *宽 = w;
        if (高) *高 = h;
        if (所需) *所需 = need;
        return (r == -22 || r == -28) ? 0 : r;
    }
    long r = img_decode_to((const uint8_t *)输入, (size_t)输入长度,
                           输出, (size_t)输出容量, &w, &h, &need);
    if (宽) *宽 = w;
    if (高) *高 = h;
    if (所需) *所需 = need;
    return r;
}

/* 本服务不再作为后台任务循环，main 仅满足 crt0 入口引用（不会被启动）。 */
int main(int argc, char **argv) {
    (void)argc;
    (void)argv;
    return 0;
}
