#!/usr/bin/env bash
# 调度器冒烟测试：在用户态编译 Aura调度引擎，验证 建任务/阻塞/唤醒/自检。
# 用法：bash 脚本工具/用户脚本/run_scheduler.sh
set -eu
ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
K="$ROOT/内核源码/Aura内核"

gcc -DUSERLAND_TEST -O1 \
    -I"$K" \
    "$K/Aura调度引擎.c" \
    "$ROOT/测试用例/scheduler_smoke.c" \
    -o /tmp/aura_sched_smoke

/tmp/aura_sched_smoke

# 定时睡眠路径探针：睡眠 → 唤醒堆到期 → 回到就绪并恢复执行。
# 与上面分开编译运行，两个探针都必须以 0 退出。
gcc -DUSERLAND_TEST -O1 \
    -I"$K" \
    "$K/Aura调度引擎.c" \
    "$ROOT/测试用例/scheduler_sleep.c" \
    -o /tmp/aura_sched_sleep

/tmp/aura_sched_sleep

# 任务退出回收 / 地址判定探针：正常退出任务必须摘哈希、归还派发引用并销毁 TCB；
# 高半区内核地址不得被 野指针判定 误判。
gcc -DUSERLAND_TEST -O1 \
    -I"$K" \
    "$K/Aura调度引擎.c" \
    "$ROOT/测试用例/scheduler_exit.c" \
    -o /tmp/aura_sched_exit

/tmp/aura_sched_exit

# 多任务长睡眠压力探针：96 个任务同时睡 100ms，强制走每核唤醒堆溢出链与
# 三色轮老化路径。全部任务必须至少运行一次，且无插入失败/唤醒丢弃。
gcc -DUSERLAND_TEST -O1 \
    -I"$K" \
    "$K/Aura调度引擎.c" \
    "$ROOT/测试用例/scheduler_stress.c" \
    -o /tmp/aura_sched_stress

/tmp/aura_sched_stress
