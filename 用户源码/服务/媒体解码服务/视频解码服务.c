/* ============================================================================
 * 视频解码服务.c — /run/aura系统服务/媒体解码服务/视频解码服务.aua
 * ----------------------------------------------------------------------------
 * 以“用户态共享服务库”形式提供视频图像解码能力（baseline JPEG / MJPEG AVI）：
 *   内核引导时把本 .aua 装入共享服务窗并映射进每个应用的私有地址空间，
 *   应用直接调用导出的 aura_jpeg_decode / aura_avi_info / aura_avi_frame 函数
 *   —— 同一 CPL3、同一 CR3 的普通 C 函数调用，不经过内核 syscall / 中转拷贝。
 *
 * 全部实现无堆分配：分量缓冲与 AVI 帧索引表来自调用方提供的工作区（scratch），
 *   ARGB 写入调用方输出缓冲；返回码 0 成功 / -22 参数无效 / -28 输出容量不足 /
 *   -12 工作区不足 / -1 数据或格式错误。
 *
 * 导出符号（服务共享装载器直接绑定，必须以 aura_ 开头）：
 *   aura_jpeg_decode(输入, 输入长度, 输出, 输出容量, 工作区, 工作区容量, *宽, *高, *所需)
 *   aura_avi_info  (输入, 输入长度, 工作区, 工作区容量, *宽, *高, *帧数, *帧率分子, *帧率分母, *单帧字节)
 *   aura_avi_frame (输入, 输入长度, 帧序, 输出, 输出容量, 工作区, 工作区容量, *宽, *高, *所需, *帧数)
 *   aura_codec_version() -> 版本串
 * ==========================================================================*/
#include <stdint.h>
#include <stddef.h>
#include <string.h>
#include "libc/ulib.h"
#include "Aura服务.h"
#include "视频解码器.h"

/* ---- 自包含桩：本 ELF 作为共享服务镜像被装载，必须没有任何未定义符号。
   直调路径（aura_*）只用调用方缓冲/工作区，不会触碰这些桩；它们仅供旧接口
   jpeg_decode/avi_open 中的 kmalloc/kfree 引用在链接期闭合。 ---- */
void *kapi_kmalloc(size_t size, gfp_t flags) { (void)size; (void)flags; return 0; }
void kapi_kfree(void *p) { (void)p; }

long aura_jpeg_decode(const void *输入, uint32_t 输入长度,
                      void *输出, uint32_t 输出容量,
                      void *工作区, uint32_t 工作区容量,
                      uint32_t *宽, uint32_t *高, uint32_t *所需) {
    if (!输入 || 输入长度 < 4) return -22;
    uint32_t w = 0, h = 0, need = 0;
    long rc = (long)jpeg_decode_to((const uint8_t *)输入, 输入长度,
                                   输出, 输出容量, 工作区, 工作区容量,
                                   &w, &h, &need);
    if (宽) *宽 = w;
    if (高) *高 = h;
    if (所需) *所需 = need;
    return rc;
}

long aura_avi_info(const void *输入, uint32_t 输入长度,
                   void *工作区, uint32_t 工作区容量,
                   uint32_t *宽, uint32_t *高,
                   uint32_t *帧数, uint32_t *帧率分子, uint32_t *帧率分母,
                   uint32_t *单帧字节) {
    if (!输入 || 输入长度 < 200 || !工作区) return -22;
    AviInfo avi;
    memset(&avi, 0, sizeof(avi));
    int r = avi_open_direct((const uint8_t *)输入, 输入长度, &avi, 工作区, 工作区容量);
    if (r != 0) return (long)r;
    uint64_t fb = (uint64_t)(uint32_t)avi.width * (uint64_t)(uint32_t)avi.height * 4u;
    if (宽) *宽 = (uint32_t)avi.width;
    if (高) *高 = (uint32_t)avi.height;
    if (帧数) *帧数 = (uint32_t)avi.frames;
    if (帧率分子) *帧率分子 = (uint32_t)avi.fps_num;
    if (帧率分母) *帧率分母 = (uint32_t)avi.fps_den;
    if (单帧字节) *单帧字节 = (fb > 0xFFFFFFFFULL) ? 0u : (uint32_t)fb;
    return 0;
}

long aura_avi_frame(const void *输入, uint32_t 输入长度, uint32_t 帧序,
                    void *输出, uint32_t 输出容量,
                    void *工作区, uint32_t 工作区容量,
                    uint32_t *宽, uint32_t *高, uint32_t *所需, uint32_t *帧数) {
    if (!输入 || 输入长度 < 200 || !工作区 || !输出) return -22;
    AviInfo avi;
    memset(&avi, 0, sizeof(avi));
    int r = avi_open_direct((const uint8_t *)输入, 输入长度, &avi, 工作区, 工作区容量);
    if (r != 0) return (long)r;
    if (帧数) *帧数 = (uint32_t)avi.frames;
    uint32_t w = 0, h = 0, need = 0;
    long rc = (long)avi_frame_decode_to(&avi, (int)帧序,
                                        输出, 输出容量, 工作区, 工作区容量,
                                        &w, &h, &need);
    if (宽) *宽 = w;
    if (高) *高 = h;
    if (所需) *所需 = need;
    return rc;
}

const char *aura_codec_version(void) {
    return codec_get_version();
}

/* 本服务不再作为后台任务循环，main 仅满足 crt0 入口引用（不会被启动）。 */
int main(int argc, char **argv) {
    (void)argc;
    (void)argv;
    return 0;
}
