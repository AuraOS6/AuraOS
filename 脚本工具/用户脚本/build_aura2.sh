#!/bin/sh
# ============================================================================
# 构建 Aura 图形引擎 2.0（Rust 桌面）→ Aura图形引擎2.0.aua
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

SCRIPT_DIR="$(cd "$(dirname "$0")" && pwd)"
REPO_ROOT="$(cd "$SCRIPT_DIR/../.." && pwd)"
ROOT="$REPO_ROOT/用户源码"
OUT_ROOT="$REPO_ROOT/编译产物"
BUILD_OUT="$OUT_ROOT/用户构建"
APP_OUT="$OUT_ROOT/应用产物"
CARGO="${CARGO:-$HOME/.cargo/bin/cargo}"
TARGET=x86_64-unknown-linux-gnu
# 加载器把 .aua 镜像窗分配到 pt_app_arena（实测 [0x1a00000,0x5800000)，即 26~88MB），
# 再取 lbase = 窗起点 - ELF 最低 vaddr。BASE 必须 <= 窗起点，否则 lbase 回绕成巨大值。
BASE=0x1800000
OUT_ELF="$BUILD_OUT/Aura图形引擎2.0.elf"
# 桌面与图形引擎解耦：两套桌面各自一个独立目录，共用同一份 Aura图形引擎2.0 crate。
#   run/Aura桌面2.0/Aura桌面2.0.aua      —— 默认桌面（gui -1）
#   run/Material桌面/Material桌面.aua    —— Material 桌面（gui -2）
# 每个应用在自己的子目录：编译产物/应用产物/<应用名>/<应用名>.aua。
OUT_AUA="$APP_OUT/Aura桌面2.0/Aura桌面2.0.aua"
RUST_OUT="$BUILD_OUT/Rust"
LINK_SCRIPT=link_user.ld
WORKSPACE="$ROOT"
MATERIAL_DIR="$REPO_ROOT/可选源码/Material桌面"
HEAP_SIZE=0x04000000
if [ "${1:-}" = --material ]; then
    # 单独链接原型，复用主线的 crt0 与图像解码服务，不替换默认桌面包。
    LINK_SCRIPT="$MATERIAL_DIR/link.ld"
    WORKSPACE="$OUT_ROOT/Material"
    RUST_OUT="$OUT_ROOT/Material/Rust"
    OUT_ELF="$OUT_ROOT/Material/桌面.elf"
    OUT_AUA="$OUT_ROOT/Material/Material桌面/Material桌面.aua"
    # 为窗口动效快照和图库大图留出空间。
    HEAP_SIZE=0x08000000
fi
STATIC_LIB="$RUST_OUT/$TARGET/release/libaura_desktop_2_entry.a"
mkdir -p "$BUILD_OUT" "$RUST_OUT"
# [共享服务库] PNG/BMP 解码由 /run/aura系统服务/ 下的用户态共享服务库（用户源码/Makefile
# 的 图像解码服务/视频解码服务 目标，位于 媒体解码服务/ 子目录）提供；桌面不再静态链接 服务/媒体解码服务/图像解码器.c 与 服务/媒体解码服务/解压.c，
# 运行时直调 aura_img_decode（同一 CPL3/CR3 普通函数调用，不经内核）；服务/媒体/ 源文件与内存缓冲区逻辑保留不动。
# [独立图形引擎] 液态玻璃与核心光栅下沉到 Aura图形引擎2.0.aua，先构建它再编桌面。
bash "$SCRIPT_DIR/build_engine.sh"

cd "$WORKSPACE"
RUSTFLAGS="-C relocation-model=static -C code-model=large" \
CARGO_PROFILE_RELEASE_LTO=false \
CARGO_TARGET_DIR="$RUST_OUT" \
    "$CARGO" +nightly build -Z build-std=core \
    --target "$TARGET" --release -p aura-desktop-2-entry

cd "$ROOT"
ld -nostdlib -static -T "$LINK_SCRIPT" -z max-page-size=0x1000 -e _start \
    --unresolved-symbols=ignore-all -q --emit-relocs --gc-sections --defsym=BASE=$BASE \
    -o "$OUT_ELF" "$BUILD_OUT/crt0.o" "$STATIC_LIB"

# 保险：加载器只认 64/PC32/PLT32/RELATIVE/IRELATIVE/GLOB_DAT/JUMP_SLOT。
if readelf -rW "$OUT_ELF" | grep -qE 'R_X86_64_(GOTPCREL|GOTPCRELX|32S?)'; then
    echo "[aura2] 错误: ELF 里还有加载器不支持的重定位类型" >&2
    readelf -rW "$OUT_ELF" | grep -E 'R_X86_64_(GOTPCREL|GOTPCRELX|32S?)' | head -5 >&2
    exit 1
fi

mkdir -p "$(dirname "$OUT_AUA")"
# heap_size 从 128MB 降到 64MB：解码器与 44MB 媒体缓冲之外的大块（单轮峰值 60+MB）
# 已迁到 图像解码服务（heap_size=80MB）；桌面只保留输入/输出媒体缓冲（共 <=44MB）。
# 桌面本体不是用户应用：hidden=1 让桌面自己不出现在开始菜单/桌面图标/搜索里。
if [ "${1:-}" = --material ]; then
    _meta="name=MATERIAL;display=Material桌面;icon=0;color=0xFF4FC3F7;version=2.0;hidden=1;heap_size=$HEAP_SIZE"
else
    _meta="name=AURA2;display=Aura桌面2.0;icon=0;color=0xFF4FC3F7;version=2.0;hidden=1;heap_size=$HEAP_SIZE"
fi
"$SCRIPT_DIR/pack_aura.sh" "$OUT_ELF" "$OUT_AUA" "$_meta"
echo "[aura2] 完成: $OUT_AUA"
