/* ============================================================================
 * 模块总线实现 *
 * 极简：静态服务表 + 线性查找。模块数量是几十个量级，没必要上哈希；
 * 派发一次的开销是"一次数组遍历 + 一次间接调用"，与直接函数调用同数量级。
 *
 * 记账：每个模块一个调用计数，供后续"把模块当调度实体"时做统计与限额。
 * ========================================================================== */
#include "模块总线.h"
#include "Aura内核唯一总契约头.h"   /* aura_spinlock_t / aura_spin_lock_irqsave */
#include <stddef.h>

#define 总线_最大模块数 64
#define 总线_最大方法数 16

typedef struct {
    /* 【所有权修复】原先保存调用方传进来的【指针】，而登记表
       用的是循环内栈上的临时描述符 —— 第二项开始指针就悬空/被覆盖，
       重复检查会拿"当前新项"和"上一项残留"比较，全部误判重复。
       现在槽位自己持有一份副本，调用方可以传栈上变量。 */
    模块服务描述 描述;
    uint64_t     调用数;
    uint32_t     在线;
    /* 【能力强制】该模块被授予的能力位。方法表项声明自己需要
       哪个能力位；调用时核对"调用方"是否真的有这一位。
       调用方 = 当前执行上下文所属模块；内核核心（无模块身份）视为全权。 */
    uint64_t     授予能力;
    /* 异步端口：目标模块的消息队列（环）。投递只入队，执行在模块自己的上下文。 */
    总线消息     队列[总线_队列深度];
    uint32_t     队头, 队尾, 队数;
    aura_spinlock_t 队列锁;              /* 保护消息队列及头尾计数（中断/多核共享） */
} 总线槽位;

static 总线槽位 g_总线槽[总线_最大模块数];
static void (*g_唤醒钩子)(uint16_t 模块号);
static uint32_t g_总线模块数;
static aura_spinlock_t g_注册锁;

static 总线槽位 *总线_查槽(uint16_t 模块号);

/* 【调用方身份】"当前正在代表哪个模块执行"。由模块任务在进入
   消息循环时设置；内核核心代码不设置 → 视为 0（全权）。
   每核一份，避免多核同时调用时互相覆盖。 */
#define 总线_最大核数 8
static uint16_t g_当前模块[总线_最大核数];
static int 总线_本核(void)
{
    extern uint32_t 平台_当前核(void);
    uint32_t 核 = 平台_当前核();
    return (核 < 总线_最大核数) ? (int)核 : -1;
}
void 模块总线_设当前模块(uint16_t 模块号)
{
    int 核 = 总线_本核();
    if (核 >= 0) g_当前模块[核] = 模块号;
}
uint16_t 模块总线_当前模块(void)
{
    int 核 = 总线_本核();
    return 核 >= 0 ? g_当前模块[核] : 0xFFFFu;
}

int 模块总线_授能力(uint16_t 模块号, uint64_t 位)
{
    总线槽位 *槽 = 总线_查槽(模块号);
    if (!槽) return -1;
    unsigned long 旗标 = aura_spin_lock_irqsave(&槽->队列锁);
    槽->授予能力 |= 位;
    aura_spin_unlock_irqrestore(&槽->队列锁, 旗标);
    return 0;
}
uint64_t 模块总线_查询能力(uint16_t 模块号)
{
    总线槽位 *槽 = 总线_查槽(模块号);
    if (!槽) return 0;
    unsigned long 旗标 = aura_spin_lock_irqsave(&槽->队列锁);
    uint64_t 值 = 槽->授予能力;
    aura_spin_unlock_irqrestore(&槽->队列锁, 旗标);
    return 值;
}

/* 判断"当前调用方"是否拥有某能力位。内核核心（身份 0）全权。 */
static int 总线_能力核对(uint16_t 模块号, uint16_t 能力位)
{
    int 核 = 总线_本核();
    if (核 < 0) return 0;                           /* 核号越界：拒绝，不能折回全权身份 0 */
    uint16_t 调用方 = g_当前模块[核];
    if (!调用方) return 1;                          /* 内核核心：全权 */
    if (调用方 == 模块号) return 1;                 /* 调用自己的方法：允许 */
    总线槽位 *槽 = 总线_查槽(调用方);
    if (!槽) return 0;                              /* 身份未登记：拒绝 */
    if ((槽->授予能力 & (uint64_t)能力位) == 0) return 0;
    return 1;
}

__attribute__((weak))
int 模块总线_能力允许(uint16_t 模块号, uint16_t 能力位)
{
    return 总线_能力核对(模块号, 能力位);   /* 默认走能力表，不再无条件放行 */
}

int 模块总线_注册(const 模块服务描述 *服务)
{
    /* 允许方法数为 0：表示"该模块已登记、服务面尚未接出"，用于全量登记。 */
    if (!服务 || !服务->名字 || !服务->名字[0] || 服务->模块号 == 0) return -1;
    if (服务->方法数 > 总线_最大方法数) return -1;
    if (服务->方法数 > 0 && !服务->方法表) return -1;
    for (uint32_t 项号 = 0; 项号 < 服务->方法数; 项号++) {
        if (!服务->方法表[项号].入口) return -1;
        for (uint32_t 前项 = 0; 前项 < 项号; 前项++)
            if (服务->方法表[前项].方法号 == 服务->方法表[项号].方法号) return -1;
    }
    unsigned long 旗标 = aura_spin_lock_irqsave(&g_注册锁);
    uint32_t 新号 = g_总线模块数;
    if (新号 >= 总线_最大模块数) {
        aura_spin_unlock_irqrestore(&g_注册锁, 旗标);
        return -1;
    }
    for (uint32_t i = 0; i < 新号; i++) {
        if (g_总线槽[i].在线 && g_总线槽[i].描述.模块号 == 服务->模块号) {
            aura_spin_unlock_irqrestore(&g_注册锁, 旗标);
            return -1;                  /* 重复登记 */
        }
    }
    总线槽位 *槽 = &g_总线槽[新号];
    槽->描述   = *服务;          /* 拷贝描述符；方法表仍由模块在自身生命周期内保持常量 */
    槽->调用数 = 0;
    槽->队头 = 槽->队尾 = 槽->队数 = 0;
    槽->队列锁.locked = 0;
    /* 所有字段就绪后再发布在线状态和计数，读者不会看到半初始化槽位。 */
    __atomic_store_n(&槽->在线, 1u, __ATOMIC_RELEASE);
    __atomic_store_n(&g_总线模块数, 新号 + 1u, __ATOMIC_RELEASE);
    unsigned int 已注册 = 新号 + 1u;
    aura_spin_unlock_irqrestore(&g_注册锁, 旗标);
    {
        extern int printk_impl(const char *, ...);
        printk_impl("[总线] 注册模块 %s (#%u, 模块号=0x%04x, 方法=%u)\n",
               服务->名字 ? 服务->名字 : "?",
               已注册,
               服务->模块号, 服务->方法数);
    }
    return 0;
}

static 总线槽位 *总线_查槽(uint16_t 模块号)
{
    uint32_t 数 = __atomic_load_n(&g_总线模块数, __ATOMIC_ACQUIRE);
    for (uint32_t i = 0; i < 数; i++) {
        if (__atomic_load_n(&g_总线槽[i].在线, __ATOMIC_ACQUIRE) &&
             g_总线槽[i].描述.模块号 == 模块号)
            return &g_总线槽[i];
    }
    return NULL;
}

static 总线槽位 * volatile g_最近槽 = NULL;

long 模块总线_调用(uint16_t 模块号, uint16_t 方法号,
                    void *参数, uint32_t 参数长,
                    void *返回, uint32_t 返回长)
{
    /* 热路径直达缓存：槽位静态分配、登记后不删除且模块号不变，命中时免去
       线性扫描 + 在线原子读（FAT 每扇区都会经总线调用块设备）。 */
    总线槽位 *槽 = g_最近槽;
    if (!槽 || 槽->描述.模块号 != 模块号) {
        槽 = 总线_查槽(模块号);
        if (!槽) return 总线_错_未注册;
        g_最近槽 = 槽;
    }

    const 模块服务描述 *服务 = &槽->描述;
    for (uint32_t i = 0; i < 服务->方法数 && i < 总线_最大方法数; i++) {
        const 模块方法表项 *项 = &服务->方法表[i];
        if (项->方法号 != 方法号) continue;
        if (!项->入口) return 总线_错_未实现;
        if (项->能力位 && !模块总线_能力允许(模块号, 项->能力位))
            return 总线_错_无能力;
        __atomic_fetch_add(&槽->调用数, 1ull, __ATOMIC_RELAXED);
        return 项->入口(参数, 参数长, 返回, 返回长);
    }
    return 总线_错_无方法;
}

long 模块总线_投递(uint16_t 模块号, uint16_t 方法号,
                    const void *参数, uint32_t 参数长)
{
    总线槽位 *槽 = 总线_查槽(模块号);
    if (!槽) return 总线_错_未注册;
    if (参数长 > 总线_参数上限) return 总线_错_参数;
    /* 方法必须存在：否则消息投进去也无人处理，等于静默丢弃。 */
    const 模块服务描述 *服务 = &槽->描述;
    int 有方法 = 0;
    for (uint32_t i = 0; i < 服务->方法数 && i < 总线_最大方法数; i++) {
        if (服务->方法表[i].方法号 == 方法号) { 有方法 = 1; break; }
    }
    if (!有方法) return 总线_错_无方法;
    /* 异步投递同样要过能力门：否则"投递"就成了绕过同步检查的后门。 */
    for (uint32_t i = 0; i < 服务->方法数 && i < 总线_最大方法数; i++) {
        if (服务->方法表[i].方法号 != 方法号) continue;
        if (服务->方法表[i].能力位 && !模块总线_能力允许(模块号, 服务->方法表[i].能力位))
            return 总线_错_无能力;
        break;
    }

    {
        /* 入队与出队共享队头/队尾/队数：必须用关中断的自旋锁串行化。
           时钟中断里的投递与模块任务里的取消息可以在同一核/多核并发。 */
        unsigned long 旗标 = aura_spin_lock_irqsave(&槽->队列锁);
        if (槽->队数 >= 总线_队列深度) {
            aura_spin_unlock_irqrestore(&槽->队列锁, 旗标);
            return 总线_错_无空间;
        }
        总线消息 *消息 = &槽->队列[槽->队尾];
        消息->模块号 = 模块号;
        消息->方法号 = 方法号;
        消息->参数长 = 参数长;
        for (uint32_t i = 0; i < 参数长; i++)
            消息->参数[i] = 参数 ? ((const uint8_t *)参数)[i] : 0;
        槽->队尾 = (槽->队尾 + 1u) % 总线_队列深度;
        槽->队数++;
        aura_spin_unlock_irqrestore(&槽->队列锁, 旗标);
    }

    /* 【投递即唤醒】目标模块若有自己的任务在阻塞等待，立刻唤醒它 ——
       这样模块任务空闲时不占 CPU，有新消息才运行。 */
    if (g_唤醒钩子) g_唤醒钩子(模块号);
    return 总线_成功;
}

int 模块总线_取消息(uint16_t 模块号, 总线消息 *出)
{
    总线槽位 *槽 = 总线_查槽(模块号);
    if (!槽 || !出) return 0;
    unsigned long 旗标 = aura_spin_lock_irqsave(&槽->队列锁);
    if (槽->队数 == 0) {
        aura_spin_unlock_irqrestore(&槽->队列锁, 旗标);
        return 0;
    }
    *出 = 槽->队列[槽->队头];
    槽->队头 = (槽->队头 + 1u) % 总线_队列深度;
    槽->队数--;
    aura_spin_unlock_irqrestore(&槽->队列锁, 旗标);
    return 1;
}

uint32_t 模块总线_待处理(uint16_t 模块号)
{
    总线槽位 *槽 = 总线_查槽(模块号);
    if (!槽) return 0;
    unsigned long 旗标 = aura_spin_lock_irqsave(&槽->队列锁);
    uint32_t 数 = 槽->队数;
    aura_spin_unlock_irqrestore(&槽->队列锁, 旗标);
    return 数;
}
void 模块总线_设唤醒钩子(void (*钩子)(uint16_t 模块号)) { g_唤醒钩子 = 钩子; }


int 模块总线_在线(uint16_t 模块号)
{
    总线槽位 *槽 = 总线_查槽(模块号);
    return 槽 ? 1 : 0;
}

const char *模块总线_名字(uint16_t 模块号)
{
    总线槽位 *槽 = 总线_查槽(模块号);
    return (槽 && 槽->描述.名字) ? 槽->描述.名字 : "未注册";
}

uint64_t 模块总线_调用计数(uint16_t 模块号)
{
    总线槽位 *槽 = 总线_查槽(模块号);
    return 槽 ? 槽->调用数 : 0;
}

uint32_t 模块总线_已注册数(void) { return __atomic_load_n(&g_总线模块数, __ATOMIC_ACQUIRE); }
