#!/bin/sh
# ============================================================================
# 构建六个应用入口 → 编译产物/应用产物/<名>/<名>.aua
# ----------------------------------------------------------------------------
# 任务管理器 / 设置 / 文件管理器 / 计算器 / 记事本 / 输入法共用一套 Rust 工具链开关（与 build_aura2.sh 相同）：
#   -C relocation-model=static  不要 GOT/PLT（加载器不支持 GOTPCREL）
#   -C code-model=large         绝对地址一律 64 位（加载器不支持 R_X86_64_32）
#   -Z build-std=core           rustup 自带的 core 是 PIC 的，必须重编
# 链接 BASE=0x1800000，保留 .rela.*（--emit-relocs）供加载器重定位。
# ============================================================================
set -e

ROOT="$(cd "$(dirname "$0")" && pwd)"
REPO_ROOT="$(cd "$ROOT/.." && pwd)"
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

cd "$ROOT/Aura桌面2.0"
RUSTFLAGS="-C relocation-model=static -C code-model=large" \
CARGO_PROFILE_RELEASE_LTO=false \
CARGO_TARGET_DIR="$RUST_OUT" \
    "$CARGO" +nightly build -Z build-std=core \
    --target "$TARGET" --release \
    -p aura-taskman-2-entry -p aura-settings-2-entry -p aura-files-2-entry -p aura-calculator-2-entry -p aura-notepad-2-entry -p aura-ime-2-entry -p aura-ime-service

cd "$ROOT"

# 服务仅导出只读查词接口，无应用启动桩；与图形引擎使用相同的共享窗链接模型。
SVC_ELF="$BUILD_OUT/拼音服务.elf"
ld -nostdlib -static -T link_user.ld -z max-page-size=0x1000 --gc-sections -e aura_ime_lookup \
    -q --emit-relocs --defsym=BASE=$BASE -o "$SVC_ELF" "$LIBDIR/libaura_ime_service.a"
if readelf -rW "$SVC_ELF" | grep -qE 'R_X86_64_(GOTPCREL|GOTPCRELX|32S?)'; then
    echo "[zm] 拼音服务含不支持的重定位" >&2
    exit 1
fi
mkdir -p "$APP_OUT/aura服务"
./pack_aura.sh "$SVC_ELF" "$APP_OUT/aura服务/拼音服务.aua" \
    "name=PINYIN;display=拼音服务;icon=0;color=0xFF6750A4;version=1.0;hidden=1"

# pack <入口静态库名> <ELF 名> <aua 相对路径> <包元信息> [图标.bgra]
pack() {
    OUT_ELF="$BUILD_OUT/$2"
    OUT_AUA="$APP_OUT/$3.aua"
    ld -nostdlib -static -T link_user.ld -z max-page-size=0x1000 -e _start \
        --unresolved-symbols=ignore-all -q --emit-relocs --defsym=BASE=$BASE \
        -o "$OUT_ELF" "$BUILD_OUT/crt0.o" "$LIBDIR/$1"
    # 保险：加载器只认 64/PC32/PLT32/RELATIVE/IRELATIVE/GLOB_DAT/JUMP_SLOT。
    if readelf -rW "$OUT_ELF" | grep -qE 'R_X86_64_(GOTPCREL|GOTPCRELX|32S?)'; then
        echo "[zm] 错误: $OUT_ELF 里还有加载器不支持的重定位类型" >&2
        exit 1
    fi
    mkdir -p "$(dirname "$OUT_AUA")"
    # 第 5 参数 = 图标素材：pack_aura.sh 把它追加到包尾并把 icon 改写为 "宽,高"。
    ./pack_aura.sh "$OUT_ELF" "$OUT_AUA" "$4" "$5"
    echo "[zm] 完成: $OUT_AUA"
}

pack libaura_taskman_2_entry.a \
    Aura任务管理器2.0.elf "Aura任务管理器/Aura任务管理器" \
    "name=Aura任务管理器;display=任务管理器;icon=0;color=0xFFE95420;version=2.0" \
    "icons/任务管理器.bgra"

pack libaura_settings_2_entry.a \
    设置2.0.elf "设置/设置" \
    "name=设置;display=设置;icon=0;color=0xFF3584E4;version=2.0;heap_size=0x04000000" \
    "icons/设置.bgra"

pack libaura_files_2_entry.a \
    文件管理器2.0.elf "文件管理器/文件管理器" \
    "name=文件管理器;display=文件管理器;icon=0;color=0xFFFFC94A;version=2.0" \
    "icons/文件管理器.bgra"

pack libaura_calculator_2_entry.a \
    计算器2.0.elf "计算器/计算器" \
    "name=计算器;display=计算器;icon=0;color=0xFF2F8BFF;version=2.0" \
    "icons/计算器.bgra"

pack libaura_notepad_2_entry.a \
    记事本2.0.elf "记事本/记事本" \
    "name=记事本;display=记事本;icon=0;color=0xFF122F4C;version=2.0" \
    "icons/记事本.bgra"

pack libaura_ime_2_entry.a \
    输入法2.0.elf "输入法/输入法" \
    "name=输入法;display=输入法;icon=0;color=0xFF6750A4;version=2.0" \
    ""
