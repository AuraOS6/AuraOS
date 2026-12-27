#!/bin/sh
# ============================================================================
# 构建 Aura 桌面 2.0 或可选双桌面会话，共用独立的 Aura 图形引擎 2.0
# ----------------------------------------------------------------------------
# Rust 桌面是 no_std + staticlib，需要三个非默认开关才能被内核加载器接受：
#
#   -C relocation-model=static  不要 GOT/PLT（加载器不支持 GOTPCREL）
#   -C code-model=large         绝对地址一律 64 位（加载器不支持 R_X86_64_32）
#   -Z build-std=core           rustup 自带的 core 是 PIC 的，必须重编
#
# 最后用 link_user.ld 链到 BASE=0x1800000（24MB，在镜像区下界 26MB 之下），
# 保留 .rela.*（--emit-relocs）供加载器按内核导出符号重定位。
# ============================================================================
set -e

ROOT="$(cd "$(dirname "$0")" && pwd)"
REPO_ROOT="$(cd "$ROOT/.." && pwd)"
OUT_ROOT="$REPO_ROOT/编译产物"
BUILD_OUT="$OUT_ROOT/用户构建"
APP_OUT="$OUT_ROOT/应用产物"
CARGO="${CARGO:-$HOME/.cargo/bin/cargo}"
TARGET=x86_64-unknown-linux-gnu
# 加载器把 .aua 镜像窗分配到 pt_app_arena（实测 [0x1a00000,0x5800000)，即 26~88MB），
# 再取 lbase = 窗起点 - ELF 最低 vaddr。BASE 必须 <= 窗起点，否则 lbase 回绕成巨大值。
BASE=0x1800000
OUT_ELF="$BUILD_OUT/Aura图形引擎2.0.elf"
# 每个应用在自己的子目录：编译产物/应用产物/<应用名>/<应用名>.aua。
OUT_AUA="$APP_OUT/Aura桌面2.0/Aura桌面2.0.aua"
RUST_OUT="$BUILD_OUT/Rust"
LINK_SCRIPT=link_user.ld
WORKSPACE="$ROOT/Aura桌面2.0"
# 单桌面也需要同时容纳 40 MiB 媒体缓冲和物理、逻辑画布（各 2560×1600×4）。
# 64 MiB 堆在加载壁纸后无法再创建缩放画布，切换到 125% 时会退回 100%。
HEAP_SIZE=0x06000000
MATERIAL_DIR="$REPO_ROOT/可选源码/Material桌面"
MODE="${1:-}"
if [ "$MODE" = --session-glass ]; then
    OUT_ELF="$OUT_ROOT/Material/原版桌面.elf"
    OUT_AUA="$OUT_ROOT/Material/Aura桌面2.0/Aura桌面2.0.aua"
    LINK_SCRIPT="$MATERIAL_DIR/link.ld"
elif [ "$MODE" = --material ]; then
    # 覆盖工作区与原版使用相同的 crate 名，必须分开 Cargo 缓存和静态库。
    LINK_SCRIPT="$MATERIAL_DIR/link.ld"
    WORKSPACE="$OUT_ROOT/Material/Aura桌面2.0"
    RUST_OUT="$OUT_ROOT/Material/Rust"
    OUT_ELF="$OUT_ROOT/Material/桌面.elf"
    OUT_AUA="$OUT_ROOT/Material/Material桌面/Material桌面.aua"
fi
set --
if [ "$LINK_SCRIPT" = "$MATERIAL_DIR/link.ld" ]; then
    # 两桌面使用相同堆窗大小，保留用户态导出的公共暂存页位置。
    mkdir -p "$OUT_ROOT/Material"
    gcc -ffreestanding -fno-builtin -fno-stack-protector -O2 -fno-pie -fno-PIC \
        -mno-red-zone -m64 -mcmodel=large -mgeneral-regs-only \
        -c "$MATERIAL_DIR/桌面内存.c" -o "$OUT_ROOT/Material/buffers.o"
    set -- "$OUT_ROOT/Material/buffers.o"
    HEAP_SIZE=0x08000000
fi
STATIC_LIB="$RUST_OUT/$TARGET/release/libaura_desktop_2_entry.a"
mkdir -p "$BUILD_OUT" "$RUST_OUT"
# [共享服务库] PNG/BMP 解码由 /run/aura服务/ 下的用户态共享服务库（用户源码/Makefile
# 的 图像解码服务/视频解码服务 目标）提供；桌面不再静态链接 媒体/图像解码器.c 与 媒体/解压.c，
# 运行时直调 aura_img_decode（同一 CPL3/CR3 普通函数调用，不经内核）；媒体/ 源文件与内存缓冲区逻辑保留不动。

# 桌面运行时从主线的独立引擎获取光栅与液态玻璃服务。
if [ "$MODE" != --material ] || [ ! -f "$APP_OUT/Aura图形引擎2.0/Aura图形引擎2.0.aua" ]; then
    bash "$ROOT/build_engine.sh"
fi
cd "$WORKSPACE"
RUSTFLAGS="-C relocation-model=static -C code-model=large" \
CARGO_PROFILE_RELEASE_LTO=false \
CARGO_BUILD_BUILD_DIR="$RUST_OUT" CARGO_TARGET_DIR="$RUST_OUT" \
    "$CARGO" +nightly build -Z build-std=core \
    --target "$TARGET" --release -p aura-desktop-2-entry

cd "$ROOT"
ld -nostdlib -static -T "$LINK_SCRIPT" -z max-page-size=0x1000 -e _start \
    --unresolved-symbols=ignore-all -q --emit-relocs --defsym=BASE=$BASE \
    -o "$OUT_ELF" "$BUILD_OUT/crt0.o" "$STATIC_LIB" "$@"

# 保险：加载器只认 64/PC32/PLT32/RELATIVE/IRELATIVE/GLOB_DAT/JUMP_SLOT。
if readelf -rW "$OUT_ELF" | grep -qE 'R_X86_64_(GOTPCREL|GOTPCRELX|32S?)'; then
    echo "[aura2] 错误: ELF 里还有加载器不支持的重定位类型" >&2
    readelf -rW "$OUT_ELF" | grep -E 'R_X86_64_(GOTPCREL|GOTPCRELX|32S?)' | head -5 >&2
    exit 1
fi

mkdir -p "$(dirname "$OUT_AUA")"
if [ "$MODE" = --material ]; then
    _style=material-3
    _meta="name=MATERIAL;display=Material桌面;icon=0;color=0xFF4FC3F7;version=2.0;hidden=1;heap_size=$HEAP_SIZE"
else
    _style=aura-glass
    _meta="name=AURA2;display=Aura桌面2.0;icon=0;color=0xFF4FC3F7;version=2.0;hidden=1;heap_size=$HEAP_SIZE"
fi
# 两个工作区有同名的 Rust 静态库。由桌面自己提供标记，不能只检查包名。
if ! LC_ALL=C grep -aFq "[desktop] $_style" "$OUT_ELF"; then
    echo "[aura2] 桌面类型错误，期望 $_style，拒绝打包 $OUT_ELF" >&2
    exit 1
fi
./pack_aura.sh "$OUT_ELF" "$OUT_AUA" "$_meta"
if [ "$MODE" = --material ]; then
    SESSION="$OUT_ROOT/Material"
    build_launcher() {
        mkdir -p "$SESSION/$2"
        gcc -ffreestanding -fno-builtin -fno-stack-protector -O2 -fno-pie -fno-PIC \
            -mno-red-zone -m64 -mcmodel=large -mgeneral-regs-only -DDESKTOP_MODE="$1" \
            -c "$MATERIAL_DIR/桌面会话.c" -o "$SESSION/$3.o"
        ld -nostdlib -static -T "$LINK_SCRIPT" -z max-page-size=0x1000 -e _start \
            --unresolved-symbols=ignore-all --emit-relocs --defsym=BASE=$BASE \
            -o "$SESSION/$3.elf" "$BUILD_OUT/crt0.o" "$SESSION/$3.o"
        ./pack_aura.sh "$SESSION/$3.elf" "$SESSION/$2/$3.aua" \
            "name=$4;display=$2;icon=0;version=2.0;hidden=1;heap_size=0x00400000"
    }
    build_launcher 0 Aura桌面2.0 session AuraSession
    build_launcher 1 Aura桌面2.0 start-glass AuraStart
    build_launcher 2 Material桌面 start-material MaterialStart
fi
echo "[aura2] 完成: $OUT_AUA"
