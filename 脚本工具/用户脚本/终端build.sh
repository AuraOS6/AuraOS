#!/bin/bash
# ============================================================================
# 脚本工具/用户脚本/终端build.sh — 构建命令行(Aura终端tty) .aua
# ----------------------------------------------------------------------------
# 源码: 终端源码/终端模块/Aura终端tty.c   (单一编译单元; 2026-11-09 已并入原 Aura终端tty外壳.c)
# 依赖: 用户源码/ 的 crt0.c / libc(ulib, term_kernel_stub) /
#       link_user.ld / pack_aura.sh / app_framework.h / uextra.h
# 产物: 编译产物/应用产物/Aura终端tty/Aura终端tty.aua
#
# K66b: Aura终端tty 用独立基址(与其它命令包不同, 避免相互覆盖)。
# K142: 基址必须落在内核【保留区】内的 32MB 空洞 __mb2_stage(24~55.83MB)。
#   禁止搬到"内核镜像之上"(58MB+): 伙伴系统只接管【未被位图标记占用】的页,
#   BOOT 区 1~16MB 与内核本体 16~55.83MB 被标记占用 ⇒ 55.83MB 以上全进空闲池,
#   且 mem_map(≈26MB)紧随 kernel_end 落在 55.8~82MB, 应用会覆盖它 →
#   alloc_pages_from_buddy 取到垃圾指针 → 内核 #GP(实测搬 58MB 后敲 gui 必崩)。
#   __mb2_stage 是引导暂存区, 内核入口.c 已把模块转拷到 kmalloc, 之后不再引用。
#   故本表统一取 0x01E00000(30MB), 与 用户源码/Makefile 的 BASE_Aura终端tty 对齐。
# ============================================================================
set -e
SCRIPT_DIR="$(cd "$(dirname "$0")" && pwd)"
REPO_ROOT="$(cd "$SCRIPT_DIR/../.." && pwd)"
export LC_ALL=zh_CN.UTF-8 LANG=zh_CN.UTF-8

AS_DIR="$REPO_ROOT/用户源码"
TTY_DIR="$REPO_ROOT/终端源码"
KRN_DIR="$REPO_ROOT/内核源码"
OUT_ROOT="$REPO_ROOT/编译产物"
BUILD_OUT="$OUT_ROOT/用户构建/终端"
RUN_DIR="$OUT_ROOT/应用产物/Aura终端tty"
mkdir -p "$BUILD_OUT" "$RUN_DIR"
CC=gcc
LD=ld

# K140: -mcmodel=large —— 见 ../用户源码/Makefile 同名注释。用户态对内核高半区导出
#   符号的引用必须编成 64 位绝对寻址(R_X86_64_64), 因为加载器对 PC32/PLT32 只写
#   32 位补丁, 只有补丁点 < 内核符号偏移(≈16MB)时符号扩展才落得回高半区。
#
# 【2026-11-05 动态地址】BASE 不再是"终端模块住在哪": 运行地址由内核地址空间
#   分配器在装载时给出（镜像窗 + lbase 重定位）。这里统一用 0x1000 作为
#   重定位基准, 与 ../用户源码/Makefile 的 BASE_LINK 保持一致。
CFLAGS="-ffreestanding -fno-builtin -fno-stack-protector -mno-red-zone -m64 \
-fno-pic -fno-pie -fno-exceptions -fno-asynchronous-unwind-tables \
-mno-sse -mno-mmx -mno-avx -mno-avx2 -mno-avx512f -mno-avx512vl -mno-avx512bw \
-mno-avx512dq -mno-avx512cd -msoft-float -mno-80387 -mno-fp-ret-in-387 \
-mcmodel=large \
-Wall -Wextra -Wno-unused-function -Wno-unused-variable -Wno-format \
-Wno-int-conversion -Wno-implicit-function-declaration -Wno-builtin-declaration-mismatch \
-Wno-missing-field-initializers \
-O1 -I$AS_DIR -I$AS_DIR/libc -I$TTY_DIR/终端模块 -I$KRN_DIR -I$KRN_DIR/Aura内核/Aura头文件"
# ↑ -Wno-missing-field-initializers: 命令表 185 项只有每类【首项】写 .cat(类别标记),
#   其余按 C 语义零初始化 —— 这是"一个事实一个真值源"的设计使然(类别不该复制 185 份),
#   不是漏写字段。若改成 185 项全写, 反而制造 185 份需要同步的类别副本。

LDFLAGS="-nostdlib -static -T $AS_DIR/link_user.ld -z max-page-size=0x1000 \
-e _start --unresolved-symbols=ignore-all -q --emit-relocs"

echo "[1/5] crt0.o"
$CC $CFLAGS -c $AS_DIR/crt0.c -o "$BUILD_OUT/crt0.o"
echo "[2/5] ulib.o"
$CC $CFLAGS -c $AS_DIR/libc/ulib.c -o "$BUILD_OUT/ulib.o"
echo "[3/5] term_kernel_stub.o (Aura终端tty 未解析符号桩)"
$CC $CFLAGS -c $AS_DIR/libc/term_kernel_stub.c -o "$BUILD_OUT/term_kernel_stub.o"
echo "[4/5] Aura终端tty.o (含外壳绘制, 单一编译单元)"
$CC $CFLAGS -c "$TTY_DIR/终端模块/Aura终端tty.c" -o "$BUILD_OUT/Aura终端tty.o"
echo "[5/5] link + pack"
$LD $LDFLAGS --defsym=BASE=0x1000 -o "$BUILD_OUT/Aura终端tty.elf" \
    "$BUILD_OUT/Aura终端tty.o" \
    "$BUILD_OUT/crt0.o" "$BUILD_OUT/ulib.o" "$BUILD_OUT/term_kernel_stub.o"
# 每个应用在自己的子目录：编译产物/应用产物/<应用名>/<应用名>.aua。
bash "$SCRIPT_DIR/pack_aura.sh" "$BUILD_OUT/Aura终端tty.elf" "$RUN_DIR/Aura终端tty.aua" \
    "name=AURATTY;display=Aura终端tty;icon=1;color=0xFF2C2C2C;version=1.0"
echo "DONE: $RUN_DIR/Aura终端tty.aua $(stat -c%s "$RUN_DIR/Aura终端tty.aua") bytes"
