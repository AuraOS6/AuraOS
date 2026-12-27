/* ============================================================================
 * Aura服务.h — AuraOS 系统级用户态服务（/run/aura服务/ 下 .aua）调用契约
 * ----------------------------------------------------------------------------
 * 目标：图像解码、视频解码等基础能力不静态链进桌面/各应用，而是编译成
 *       /run/aura服务/ 下的 .aua 服务包；内核引导阶段把它们作为“用户态共享
 *       服务库”装载到镜像区固定窗口（服务共享.c），并在创建每个应用的私有
 *       页表时以 U=1、共享物理页映射进该应用地址空间；应用加载期的未定义
 *       符号若匹配服务导出名字，直接绑定到服务函数地址。
 *
 * 调用模型：
 *   应用 ── 普通 C 函数调用（同一 CPL3、同一 CR3）──> 共享服务窗内的函数
 *   不经过任何 syscall / 内核桥 / 中转拷贝；服务函数只用调用方提供的
 *   输入/输出/工作区缓冲，自身不做堆分配与系统调用。
 *
 * 返回码：0 成功；-22 参数无效；-28 输出容量不足（*所需 填所需字节数）；
 *         -12 工作区不足；-1 数据/格式错误。
 * ==========================================================================*/
#ifndef AURA_SERVICE_H
#define AURA_SERVICE_H

#include <stdint.h>

/* ---- 图像解码服务（/run/aura服务/图像解码服务.aua） ---- */
extern long aura_img_size(const void *输入, uint32_t 输入长度,
                          uint32_t *宽, uint32_t *高);
extern long aura_img_decode(const void *输入, uint32_t 输入长度,
                            void *输出, uint32_t 输出容量,
                            uint32_t *宽, uint32_t *高, uint32_t *所需);

/* ---- 视频解码服务（/run/aura服务/视频解码服务.aua） ---- */
/* 内部结构 AviInfo 由调用方按 视频解码器.h 布局提供（工作区存放帧索引表）。 */
extern long aura_jpeg_decode(const void *输入, uint32_t 输入长度,
                             void *输出, uint32_t 输出容量,
                             void *工作区, uint32_t 工作区容量,
                             uint32_t *宽, uint32_t *高, uint32_t *所需);
extern long aura_avi_info(const void *输入, uint32_t 输入长度,
                          void *工作区, uint32_t 工作区容量,
                          uint32_t *宽, uint32_t *高,
                          uint32_t *帧数, uint32_t *帧率分子, uint32_t *帧率分母,
                          uint32_t *单帧字节);
extern long aura_avi_frame(const void *输入, uint32_t 输入长度, uint32_t 帧序,
                           void *输出, uint32_t 输出容量,
                           void *工作区, uint32_t 工作区容量,
                           uint32_t *宽, uint32_t *高, uint32_t *所需,
                           uint32_t *帧数);
extern const char *aura_codec_version(void);

/* ---- 图形引擎服务（run/Aura图形引擎2.0/Aura图形引擎2.0.aua） ---- */
/* 目标帧缓冲为调用方线性 ARGB（跨距=每行 u32 数），服务原地绘制、零分配。 */
extern int aura_gfx_fill_rect(void *基址, uint32_t 宽, uint32_t 高, uint32_t 跨距,
                              int x, int y, uint32_t w, uint32_t h, uint32_t argb);
extern int aura_gfx_liquid_glass(void *基址, uint32_t 宽, uint32_t 高, uint32_t 跨距,
                                 int 盒x, int 盒y, uint32_t 盒宽, uint32_t 盒高,
                                 uint32_t 圆角, uint32_t 深色);
extern const char *aura_gfx_version(void);

/* /run/aura服务/拼音服务.aua。输入 1–24 个小写 ASCII 字母，优先精确匹配，
 * 否则返回首个前缀匹配。成功时返回常驻只读 UTF-8 候选串（空格分隔，无 NUL），
 * 并写入匹配键长度和候选串字节数。失败返回 NULL，两个输出无效。 */
extern const uint8_t *aura_ime_lookup(const uint8_t *输入, uint32_t 长,
                                      uint32_t *键长, uint32_t *字节数);

/* 内核侧：共享服务库装载/查询（服务共享.c 实现） */
void 服务共享_初始化(void);
int  服务共享_窗口数(void);
int  服务共享_窗口信息(int 序, uint64_t *低, uint64_t *高);
int  服务共享_符号(const char *名字, uint64_t *地址);

#endif /* AURA_SERVICE_H */
