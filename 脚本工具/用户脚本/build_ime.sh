#!/bin/sh
# ============================================================================
# 构建 Aura 输入法安装包 → 编译产物/应用产物/Aura输入法/Aura输入法.aua
# ----------------------------------------------------------------------------
# 源码在 可选源码/Aura输入法/（来自 PR #3 的离线拼音输入法，已魔改适配 AuraOS）：
#   Aura输入法      —— 拼音状态机 + 内联词典 + 候选栏几何
#   Aura输入法入口  —— 输入法应用入口（安装包本体）
# 安装包为 AURP 归档（pack_installer.sh），负载目录含：
#   Aura输入法.aua（应用本体，hidden=1：不进开始菜单/不生成快捷方式）
# 元数据带 description（安装向导简介）与包尾图标（键盘图标 96×96 BGRA）。
# 解压安装到 /run/Aura输入法/ 后，桌面托盘输入法列表按目录扫描自动收录，
# 选中"Aura输入法"即可在桌面各输入框用拼音打字。
# 与其余 Rust 应用共用工具链开关和 crt0.o，链接 BASE=0x1800000。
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
BASE=0x1800000
RUST_OUT="$BUILD_OUT/Rust"
LIBDIR="$RUST_OUT/$TARGET/release"
OUT_ELF="$BUILD_OUT/Aura输入法.elf"
OUT_AUA="$APP_OUT/Aura输入法/Aura输入法.aua"
IME_ICON="$REPO_ROOT/可选源码/Aura输入法/图标/Aura输入法.png"
mkdir -p "$BUILD_OUT" "$RUST_OUT"

cd "$REPO_ROOT/可选源码/Aura输入法/Aura输入法入口"
RUSTFLAGS="-C relocation-model=static -C code-model=large" \
CARGO_PROFILE_RELEASE_LTO=false \
CARGO_TARGET_DIR="$RUST_OUT" \
    "$CARGO" +nightly build -Z build-std=core \
    --target "$TARGET" --release

cd "$ROOT"
ld -nostdlib -static -T link_user.ld -z max-page-size=0x1000 -e _start \
    --unresolved-symbols=ignore-all -q --emit-relocs --gc-sections --defsym=BASE=$BASE \
    -o "$OUT_ELF" "$BUILD_OUT/crt0.o" "$LIBDIR/libaura_ime_entry.a"
if readelf -rW "$OUT_ELF" | grep -qE 'R_X86_64_(GOTPCREL|GOTPCRELX|32S?)'; then
    echo "[ime] 错误: $OUT_ELF 里还有加载器不支持的重定位类型" >&2
    readelf -rW "$OUT_ELF" | grep -E 'R_X86_64_(GOTPCREL|GOTPCRELX|32S?)' | head -5 >&2
    exit 1
fi

# 安装负载目录：安装包会被整目录解压到 /run/Aura输入法/。
STAGE="$BUILD_OUT/Aura输入法安装负载"
rm -rf "$STAGE"
mkdir -p "$STAGE"
"$SCRIPT_DIR/pack_aura.sh" "$OUT_ELF" "$STAGE/Aura输入法.aua" \
    "name=Aura输入法;display=Aura输入法;icon=0;color=0xFF4CC2FF;version=2.0;hidden=1;heap_size=0x02000000" \
    "$IME_ICON"

mkdir -p "$(dirname "$OUT_AUA")"
"$SCRIPT_DIR/pack_installer.sh" "$STAGE" "$OUT_AUA" \
    "name=Aura输入法;display=Aura输入法;icon=0;color=0xFF4CC2FF;version=2.0;hidden=1;description=离线拼音输入法，候选栏停靠 Dock 上方，支持中英文切换、翻页选词与桌面输入框上屏。" \
    "$IME_ICON"
echo "[ime] 完成: $OUT_AUA"
