/* scheduler_exit.c —— 任务正常退出后的资源回收 + 地址判定回归探针
 *
 * 覆盖两个曾被真实缺陷击中的点：
 *  1) 任务入口返回（不主动让出）时，调度器必须摘掉哈希条目，归还派发引用
 *     并真正销毁 TCB（旧实现因“已回收”判断跳过最后一次任务释放，每个正常
 *     退出的任务泄漏一个引用，TCB/内核栈永不回收）。
 *  2) 高半区内核地址（0xFFFF8000_00000000 起，原生内核堆/TCB 所在区域）
 *     不能被 野指针判定 误判；只有两类 canonical 区之间的空洞才算非法。
 *
 * USERLAND_TEST 下 推进堆 不做实际 free，因此“是否销毁”通过测试钩子
 * 调度_测_销毁数() 计数，而不是观察内存释放。
 */
#include <stdio.h>
#include <stdint.h>
#include <stdbool.h>
#include <stdlib.h>
#include <unistd.h>

static uint64_t g_now = 1000000;
uint64_t 平台_取微秒(void) { return g_now; }

extern void 调度_初始化(uint32_t, uint16_t, uint32_t);
extern void 调度_引导完成(void);
extern int  调度_建任务(uint32_t, int, void (*)(void *), void *);
extern void 调度_运行(void);
extern void 调度_让出(void);
extern int  调度_任务存在(uint32_t);
extern uint32_t 调度_测_销毁数(void);
extern uint32_t 调度_测_地址非规范(uintptr_t);
extern uint32_t 调度_自检(void);

static volatile int 一次性执行次数;
static volatile int 二次执行次数;

/* 跑一次就让出的任务：检验“让出后再次被调度并最终正常退出” */
static void 一次性任务(void *参数)
{
    (void)参数;
    一次性执行次数++;
}

/* 让出一次后在下一轮返回：检验 源让位 入队 → 再次派发 → 退出 全链路 */
static void 二次任务(void *参数)
{
    (void)参数;
    二次执行次数++;
    调度_让出();
    二次执行次数++;
}

int main(void)
{
    setvbuf(stdout, NULL, _IONBF, 0);
    printf("=== 任务退出回收 / 地址判定 探针 ===\n");

    调度_初始化(1, 8, 0x10u);
    调度_引导完成();

    uint32_t 销毁起点 = 调度_测_销毁数();
    int 建一 = 调度_建任务(51, 0, 一次性任务, NULL);
    int 建二 = 调度_建任务(52, 1, 二次任务, NULL);

    for (int i = 0; i < 40; i++) { g_now += 1000; 调度_运行(); }

    uint32_t 销毁数 = 调度_测_销毁数() - 销毁起点;
    int 失败 = 0;

    printf("  建任务=%d/%d 一次性执行=%d 二次执行=%d 销毁=%u\n",
           建一, 建二, 一次性执行次数, 二次执行次数, 销毁数);
    printf("  仍存在: 51=%d 52=%d\n", 调度_任务存在(51), 调度_任务存在(52));

    if (建一 != 0 || 建二 != 0) {
        printf("  [FAIL] 建任务失败\n"); 失败++;
    }
    if (一次性执行次数 != 1) {
        printf("  [FAIL] 一次性任务应恰好执行 1 次\n"); 失败++;
    } else {
        printf("  [PASS] 一次性任务执行 1 次\n");
    }
    if (二次执行次数 != 2) {
        printf("  [FAIL] 二次任务应执行 2 段（让出前/后）\n"); 失败++;
    } else {
        printf("  [PASS] 让出任务恢复并完成\n");
    }
    if (调度_任务存在(51) || 调度_任务存在(52)) {
        printf("  [FAIL] 退出任务仍留在哈希表\n"); 失败++;
    } else {
        printf("  [PASS] 退出任务已从哈希表摘除\n");
    }
    if (销毁数 < 2) {
        printf("  [FAIL] 退出任务未被真正销毁（引用泄漏）\n"); 失败++;
    } else {
        printf("  [PASS] 退出任务引用归零并销毁\n");
    }

    /* 高半区内核地址：合法，不得判为野指针/非规范 */
    uint32_t 内核高半区 = 调度_测_地址非规范(0xFFFFFFFF80000000ULL);
    uint32_t 内核堆区   = 调度_测_地址非规范(0xFFFF800000000000ULL);
    uint32_t 低半区     = 调度_测_地址非规范(0x00007FFFFFFFFFFFULL);
    uint32_t 空洞       = 调度_测_地址非规范(0x0000800000000000ULL);
    uint32_t 空指针     = 调度_测_地址非规范(0);
    printf("  地址判定: 高半区=%u 内核堆=%u 低半区=%u 空洞=%u 空=%u\n",
           内核高半区, 内核堆区, 低半区, 空洞, 空指针);
    if (内核高半区 || 内核堆区 || 低半区 || 空指针) {
        printf("  [FAIL] 合法地址被误判\n"); 失败++;
    } else {
        printf("  [PASS] 高半区/低半区合法地址未被误判\n");
    }
    if (!空洞) {
        printf("  [FAIL] 非 canonical 空洞未识别\n"); 失败++;
    } else {
        printf("  [PASS] 非 canonical 空洞被拒绝\n");
    }

    printf("  自检违规=%u\n", 调度_自检());
    printf("\n===== 合计失败 %d 项 =====\n", 失败);
    return 失败 ? 1 : 0;
}
