#!/bin/sh
# ============================================================================
# 构建整屏应用入口 → 编译产物/应用产物/<名>/<名>.aua
# ----------------------------------------------------------------------------
# 计算器 / 记事本共用一套 Rust 工具链开关（与 build_aura2.sh 相同）：
#   -C relocation-model=static  不要 GOT/PLT（加载器不支持 GOTPCREL）
#   -C code-model=large         绝对地址一律 64 位（加载器不支持 R_X86_64_32）
#   -Z build-std=core           rustup 自带的 core 是 PIC 的，必须重编
# 链接 BASE=0x1800000，保留 .rela.*（--emit-relocs）供加载器重定位。
# 【2026-01-01】任务管理器 / 设置 / 文件管理器 的独立源码已删除（实际运行的是桌面
#   进程内置窗口），这里不再编译/封包它们，只保留它们在 系统应用/<名>2.0/图标/ 下的图标。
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
mkdir -p "$BUILD_OUT" "$RUST_OUT"

echo "[zm] rustc: $($CARGO --version 2>/dev/null || echo missing)"

cd "$ROOT"
RUSTFLAGS="-C relocation-model=static -C code-model=large" \
CARGO_PROFILE_RELEASE_LTO=false \
CARGO_TARGET_DIR="$RUST_OUT" \
    "$CARGO" +nightly build -Z build-std=core \
    --target "$TARGET" --release \
    -p aura-calculator-2-entry -p aura-notepad-2-entry

cd "$ROOT"

# pack <入口静态库名> <ELF 名> <aua 相对路径> <包元信息> [图标.bgra]
pack() {
    OUT_ELF="$BUILD_OUT/$2"
    OUT_AUA="$APP_OUT/$3.aua"
    ld -nostdlib -static -T link_user.ld -z max-page-size=0x1000 -e _start \
        --unresolved-symbols=ignore-all -q --emit-relocs --gc-sections --defsym=BASE=$BASE \
        -o "$OUT_ELF" "$BUILD_OUT/crt0.o" "$LIBDIR/$1"
    # 保险：加载器只认 64/PC32/PLT32/RELATIVE/IRELATIVE/GLOB_DAT/JUMP_SLOT。
    if readelf -rW "$OUT_ELF" | grep -qE 'R_X86_64_(GOTPCREL|GOTPCRELX|32S?)'; then
        echo "[zm] 错误: $OUT_ELF 里还有加载器不支持的重定位类型" >&2
        exit 1
    fi
    mkdir -p "$(dirname "$OUT_AUA")"
    # 第 5 参数 = 图标素材：pack_aura.sh 把它追加到包尾并把 icon 改写为 "宽,高"。
    "$SCRIPT_DIR/pack_aura.sh" "$OUT_ELF" "$OUT_AUA" "$4" "$5"
    echo "[zm] 完成: $OUT_AUA"
}

# 图标素材属于各自应用：路径就是该应用源码目录下的 图标/，不再集中放 用户源码/icons/。
# （任务管理器 / 设置 / 文件管理器 独立应用已删除，它们的图标仍留在 系统应用/<名>2.0/图标/ 供桌面内置窗口和快捷方式使用。）

# 计算器：预置安装包（AURP 归档），负载目录含应用本体与图标，安装时整目录解压到 /run/计算器/。
# 未安装前镜像里没有 run/计算器；图标只随安装包解压后落到 /run/计算器/图标/。
CALC_ELF="$BUILD_OUT/计算器2.0.elf"
CALC_STAGE="$BUILD_OUT/计算器安装负载"
CALC_AUA="$APP_OUT/计算器/计算器.aua"
ld -nostdlib -static -T link_user.ld -z max-page-size=0x1000 -e _start \
    --unresolved-symbols=ignore-all -q --emit-relocs --gc-sections --defsym=BASE=$BASE \
    -o "$CALC_ELF" "$BUILD_OUT/crt0.o" "$LIBDIR/libaura_calculator_2_entry.a"
if readelf -rW "$CALC_ELF" | grep -qE 'R_X86_64_(GOTPCREL|GOTPCRELX|32S?)'; then
    echo "[zm] 错误: $CALC_ELF 里还有加载器不支持的重定位类型" >&2
    exit 1
fi
rm -rf "$CALC_STAGE"
mkdir -p "$CALC_STAGE/图标"
"$SCRIPT_DIR/pack_aura.sh" "$CALC_ELF" "$CALC_STAGE/计算器.aua" \
    "name=计算器;display=计算器;icon=0;color=0xFF2F8BFF;version=2.0" \
    "系统应用/Aura计算器2.0/图标/计算器.bgra"
cp "系统应用/Aura计算器2.0/图标/计算器.png" "$CALC_STAGE/图标/计算器.png"
mkdir -p "$(dirname "$CALC_AUA")"
"$SCRIPT_DIR/pack_installer.sh" "$CALC_STAGE" "$CALC_AUA" \
    "name=计算器;display=计算器;icon=0;color=0xFF2F8BFF;version=2.0;description=轻量计算器，支持四则运算、百分比换算与键盘直接输入，预置安装后即可使用。" \
    "系统应用/Aura计算器2.0/图标/计算器.bgra"
echo "[zm] 完成安装包: $CALC_AUA"

# 记事本：预置安装包（AURP 归档），与计算器一致。负载目录含应用本体与图标，安装时整目录解压到 /run/记事本/。
# 未安装前镜像里没有 run/记事本；图标只随安装包解压后落到 /run/记事本/图标/。
NOTE_ELF="$BUILD_OUT/记事本2.0.elf"
NOTE_STAGE="$BUILD_OUT/记事本安装负载"
NOTE_AUA="$APP_OUT/记事本/记事本.aua"
ld -nostdlib -static -T link_user.ld -z max-page-size=0x1000 -e _start \
    --unresolved-symbols=ignore-all -q --emit-relocs --gc-sections --defsym=BASE=$BASE \
    -o "$NOTE_ELF" "$BUILD_OUT/crt0.o" "$LIBDIR/libaura_notepad_2_entry.a"
if readelf -rW "$NOTE_ELF" | grep -qE 'R_X86_64_(GOTPCREL|GOTPCRELX|32S?)'; then
    echo "[zm] 错误: $NOTE_ELF 里还有加载器不支持的重定位类型" >&2
    readelf -rW "$NOTE_ELF" | grep -E 'R_X86_64_(GOTPCREL|GOTPCRELX|32S?)' | head -5 >&2
    exit 1
fi
rm -rf "$NOTE_STAGE"
mkdir -p "$NOTE_STAGE/图标"
"$SCRIPT_DIR/pack_aura.sh" "$NOTE_ELF" "$NOTE_STAGE/记事本.aua" \
    "name=记事本;display=记事本;icon=0;color=0xFF122F4C;version=2.0" \
    "系统应用/Aura记事本2.0/图标/记事本.bgra"
cp "系统应用/Aura记事本2.0/图标/记事本.png" "$NOTE_STAGE/图标/记事本.png"
mkdir -p "$(dirname "$NOTE_AUA")"
"$SCRIPT_DIR/pack_installer.sh" "$NOTE_STAGE" "$NOTE_AUA" \
    "name=记事本;display=记事本;icon=0;color=0xFF122F4C;version=2.0;description=轻量文本编辑器，支持新建、打开与保存文本文件，预置安装后即可使用。" \
    "系统应用/Aura记事本2.0/图标/记事本.bgra"
echo "[zm] 完成安装包: $NOTE_AUA"
