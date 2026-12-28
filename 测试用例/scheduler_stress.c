/* scheduler_stress.c —— 多任务长睡眠压力探针
 *
 * 目的：
 *  1) 每核同时睡眠任务数 > 64，强制触发 唤醒堆 的溢出链（主块 64 项之外）。
 *     高半区内核地址判定、窥时/弹出对溢出链的遍历、块回收/复用都在这里被走到。
 *  2) 96 个任务反复“跑一段 → 睡 100ms → 醒”，覆盖三色轮、超额堆、唤醒入队、
 *     老化优先（等待超过 20ms 的公平任务）与自洽校验。
 *  3) 验证无插入失败、无任务饿死、无唤醒丢弃。
 *
 * 用 手动推进的 g_now 与 swapcontext 协程模拟，不代表硬件时钟/多核并发。
 * 期望：96 个任务全部至少运行一次；睡眠插入失败=0；弹出>0；唤醒成功>0。
 */
#include <stdio.h>
#include <stdint.h>
#include <stdbool.h>
#include <stdlib.h>
#include <unistd.h>

static uint64_t g_now = 1000000;
uint64_t 平台_取微秒(void) { return g_now; }

#define 任务总数 96

extern void 调度_初始化(uint32_t, uint16_t, uint32_t);
extern void 调度_引导完成(void);
extern int  调度_建任务(uint32_t, int, void (*)(void *), void *);
extern void 调度_运行(void);
extern void 调度_睡眠(uint32_t);
extern uint32_t 调度_自检(void);
extern void 调度_睡眠统计(uint32_t *, uint32_t *, uint32_t *, uint32_t *, uint32_t *, uint32_t *);

typedef struct {
    uint32_t 任务号;
    volatile uint32_t 运行次数;
} 压力任务;

static 压力任务 任务们[任务总数];

static void 压力入口(void *参数)
{
    压力任务 *自身 = (压力任务 *)参数;
    for (;;) {
        自身->运行次数++;
        调度_睡眠(100);          /* 100 拍 × 1000us = 100ms */
    }
}

int main(void)
{
    setvbuf(stdout, NULL, _IONBF, 0);
    printf("=== 多任务长睡眠压力探针（%d 任务，唤醒堆溢出链） ===\n", 任务总数);

    调度_初始化(1, 8, 0x10u);
    调度_引导完成();

    int 建失败 = 0;
    for (int i = 0; i < 任务总数; i++) {
        任务们[i].任务号 = 100u + (uint32_t)i;
        任务们[i].运行次数 = 0;
        int r = 调度_建任务(任务们[i].任务号, i % 8, 压力入口, &任务们[i]);
        if (r != 0) 建失败++;
    }

    /* 3 秒虚拟时间，每轮推进 1ms。96 个任务都睡 100ms，会周期性出现
       “几乎全部同时在唤醒堆里”的局面；初始 96 个入堆即超过主块 64 项。 */
    for (int i = 0; i < 3000; i++) {
        g_now += 1000;
        调度_运行();
    }

    uint32_t 插 = 0, 插败 = 0, 弹 = 0, 丢 = 0, 成功 = 0, cas败 = 0;
    调度_睡眠统计(&插, &插败, &弹, &丢, &成功, &cas败);

    uint32_t 未运行 = 0;
    uint32_t 最少运行 = UINT32_MAX;
    uint64_t 总运行 = 0;
    for (int i = 0; i < 任务总数; i++) {
        if (任务们[i].运行次数 == 0) 未运行++;
        if (任务们[i].运行次数 < 最少运行) 最少运行 = 任务们[i].运行次数;
        总运行 += 任务们[i].运行次数;
    }
    uint32_t 自检 = 调度_自检();

    printf("  建任务失败=%d 未运行任务=%u 最少运行=%u 总运行=%llu\n",
           建失败, 未运行, 最少运行, (unsigned long long)总运行);
    printf("  睡眠插入=%u 插入失败=%u 弹出=%u 丢弃=%u 唤醒成功=%u CAS失败=%u\n",
           插, 插败, 弹, 丢, 成功, cas败);
    printf("  自检违规=%u\n", 自检);

    int 失败 = 0;
    if (建失败 != 0) { printf("  [FAIL] 建任务失败\n"); 失败++; }
    if (未运行 != 0) { printf("  [FAIL] 有任务一次都没被调度（饿死/丢失）\n"); 失败++; }
    else printf("  [PASS] 全部 %d 个任务均至少运行一次\n", 任务总数);
    if (插败 != 0) { printf("  [FAIL] 唤醒堆插入失败\n"); 失败++; }
    else printf("  [PASS] 唤醒堆插入无失败\n");
    if (弹 == 0 || 成功 == 0) { printf("  [FAIL] 没有定时唤醒发生\n"); 失败++; }
    else printf("  [PASS] 定时唤醒发生 %u 次\n", 成功);
    if (丢 != 0) { printf("  [FAIL] 有唤醒因快照不匹配被丢弃\n"); 失败++; }
    else printf("  [PASS] 无唤醒丢弃\n");

    printf("\n===== 合计失败 %d 项 =====\n", 失败);
    return 失败 ? 1 : 0;
}
