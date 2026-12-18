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
OUT_AUA="$APP_OUT/Aura图形引擎2.0/Aura图形引擎2.0.aua"
RUST_OUT="$BUILD_OUT/Rust"
STATIC_LIB="$RUST_OUT/$TARGET/release/libaura_desktop_2_entry.a"
mkdir -p "$BUILD_OUT" "$RUST_OUT"

echo "[aura2] rustc: $($CARGO --version 2>/dev/null || echo missing)"

cd "$ROOT/Aura桌面2.0"
RUSTFLAGS="-C relocation-model=static -C code-model=large" \
CARGO_PROFILE_RELEASE_LTO=false \
CARGO_TARGET_DIR="$RUST_OUT" \
    "$CARGO" +nightly build -Z build-std=core \
    --target "$TARGET" --release -p aura-desktop-2-entry

cd "$ROOT"
ld -nostdlib -static -T link_user.ld -z max-page-size=0x1000 -e _start \
    --unresolved-symbols=ignore-all -q --emit-relocs --defsym=BASE=$BASE \
    -o "$OUT_ELF" "$BUILD_OUT/crt0.o" "$STATIC_LIB"

# 保险：加载器只认 64/PC32/PLT32/RELATIVE/IRELATIVE/GLOB_DAT/JUMP_SLOT。
if readelf -rW "$OUT_ELF" | grep -qE 'R_X86_64_(GOTPCREL|GOTPCRELX|32S?)'; then
    echo "[aura2] 错误: ELF 里还有加载器不支持的重定位类型" >&2
    readelf -rW "$OUT_ELF" | grep -E 'R_X86_64_(GOTPCREL|GOTPCRELX|32S?)' | head -5 >&2
    exit 1
fi

mkdir -p "$(dirname "$OUT_AUA")"
./pack_aura.sh "$OUT_ELF" "$OUT_AUA" \
    "name=AURA2;display=Aura图形引擎2.0;icon=0;color=0xFF4FC3F7;version=2.0"
echo "[aura2] 完成: $OUT_AUA"
