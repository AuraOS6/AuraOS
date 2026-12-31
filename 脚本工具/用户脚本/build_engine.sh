#!/bin/sh
# ============================================================================
# 构建 Aura 图形引擎 2.0 共享服务库 → 编译产物/应用产物/aura系统服务/Aura图形引擎2.0/Aura图形引擎2.0.aua
# ----------------------------------------------------------------------------
# 两套桌面（Aura桌面2.0 / Material桌面）不各自携带液态玻璃与核心光栅实现，
# 而是加载期由内核 ELF 加载器直接绑定本服务导出的 aura_gfx_* 符号。
# 与桌面一样使用 no_std + staticlib + -Z build-std=core，保持加载器兼容的
# 静态重定位模型。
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
OUT_ELF="$BUILD_OUT/Aura图形引擎服务.elf"
# 图形引擎属于系统服务：产物统一放 应用产物/aura系统服务/，并保留 服务/ 下的目录名，
# 即 服务/Aura图形引擎2.0/ → 应用产物/aura系统服务/Aura图形引擎2.0/Aura图形引擎2.0.aua。
OUT_AUA="$APP_OUT/aura系统服务/Aura图形引擎2.0/Aura图形引擎2.0.aua"
RUST_OUT="$BUILD_OUT/Rust"
WORKSPACE="$ROOT"
STATIC_LIB="$RUST_OUT/$TARGET/release/libaura_graphics_engine_2_service.a"
mkdir -p "$BUILD_OUT" "$RUST_OUT"

cd "$WORKSPACE"
RUSTFLAGS="-C relocation-model=static -C code-model=large" \
CARGO_PROFILE_RELEASE_LTO=false \
CARGO_TARGET_DIR="$RUST_OUT" \
    "$CARGO" +nightly build -Z build-std=core \
    --target "$TARGET" --release -p aura-graphics-engine-2-service

cd "$ROOT"
# 共享服务导出符号以 aura_ 开头，由内核 服务共享.c 扫描 .symtab 收集；
# 它们在本 ELF 内没有引用者，--gc-sections 会当死代码删掉，必须用 -u 逐个保活。
KEEP_SYMS="-u aura_gfx_version -u aura_gfx_fill_rect -u aura_gfx_liquid_glass \
-u aura_gfx_fill_round_rect -u aura_gfx_stroke_round_rect -u aura_gfx_frosted_glass \
-u aura_gfx_text -u aura_gfx_bitmap -u aura_gfx_color_glyph -u aura_gfx_raster_scratch_bytes \
-u aura_gfx_shadow -u aura_gfx_acrylic -u aura_gfx_gradient_round_rect \
-u aura_gfx_gradient_stroke_round_rect -u aura_gfx_filter -u aura_gfx_blend_rect \
-u aura_gfx_noise -u aura_gfx_fill_shape -u aura_gfx_stroke_shape -u aura_gfx_pattern \
-u aura_gfx_bitmap_transform -u aura_gfx_layer_blit \
-u aura_win_share_region -u aura_win_pixel_pool"
ld -nostdlib -static -T link_user.ld -z max-page-size=0x1000 -e aura_gfx_version \
    --unresolved-symbols=ignore-all -q --emit-relocs --gc-sections $KEEP_SYMS \
    --defsym=BASE=0x1800000 \
    -o "$OUT_ELF" "$STATIC_LIB"

# 共享服务由 elf_relocate_shared 重定位（无蹦床），要求自包含：
# 不得含不支持的重定位类型，也不得有未解析符号。
if readelf -rW "$OUT_ELF" | grep -qE 'R_X86_64_(GOTPCREL|GOTPCRELX|32S?)'; then
    echo "[engine] 错误: ELF 含加载器不支持的重定位类型" >&2
    readelf -rW "$OUT_ELF" | grep -E 'R_X86_64_(GOTPCREL|GOTPCRELX|32S?)' | head -5 >&2
    exit 1
fi
# 符号表第 0 项恒为空名 UND，不计入未解析符号。
UND=$(readelf -sW "$OUT_ELF" | grep ' UND ' | grep -vc ' UND $' || true)
if [ "$UND" -ne 0 ]; then
    echo "[engine] 错误: 共享服务 ELF 有 $UND 个未解析符号" >&2
    readelf -sW "$OUT_ELF" | grep ' UND ' | head -10 >&2
    exit 1
fi
readelf -sW "$OUT_ELF" | grep -E ' aura_gfx_' | head -10

mkdir -p "$(dirname "$OUT_AUA")"
"$SCRIPT_DIR/pack_aura.sh" "$OUT_ELF" "$OUT_AUA" \
    "name=AURAGFX;display=Aura图形引擎2.0;icon=0;color=0xFF4FC3F7;version=2.0;hidden=1"
# 清理旧布局产物（aura服务/ 与更早的 Aura图形引擎2.0/），避免被 build_iso 扫描重打。
rm -rf "$APP_OUT/Aura图形引擎2.0" "$APP_OUT/aura服务"
echo "[engine] 完成: $OUT_AUA"
