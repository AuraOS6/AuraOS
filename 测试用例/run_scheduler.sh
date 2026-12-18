#!/usr/bin/env bash
# 调度器冒烟测试：在用户态编译 Aura调度引擎，验证 建任务/阻塞/唤醒/自检。
# 用法：bash 测试用例/run_scheduler.sh
set -eu
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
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
