#!/bin/bash
# ============================================================================
# 一键构建：用户态应用(.aua) → 终端 → 桌面 → Material 桌面 → 内核 → ISO
# ----------------------------------------------------------------------------
# 用法：
#   bash 脚本工具/build_all.sh          完整构建
#   bash 脚本工具/build_all.sh --help   显示帮助
#
# 依赖：gcc / ld / make / bash
#       打包 ISO 另需：xorriso、mtools、grub-mkrescue
#       构建 Rust 桌面对需：cargo / rustc（缺失时自动跳过，不阻断 ISO）
# 原则：每一步用**退出码**判定成败；失败立即打印日志尾部并退出，
#       绝不在失败后继续打包（否则 ISO 里会是上一次的旧内核）。
# ============================================================================
set -u

if [ "${1:-}" = "--help" ] || [ "${1:-}" = "-h" ]; then
    sed -n '2,14p' "$0" | sed 's/^# \{0,1\}//'
    exit 0
fi

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
APP="$ROOT/用户源码"
KRN="$ROOT/内核源码"
USR_SCRIPTS="$ROOT/脚本工具/用户脚本"
OUT_ROOT="$ROOT/编译产物"
LOG_DIR="$OUT_ROOT/构建日志"
mkdir -p "$LOG_DIR"

# ---------- 依赖自检（缺什么直接说清楚，而不是让 make 报天书）----------
need() {
    command -v "$1" > /dev/null 2>&1 && return 0
    echo "!! 缺少依赖：$1   （$2）" >&2
    MISSING=1
}
MISSING=0
need gcc     "安装 build-essential"
need ld      "binutils"
need make    "make"
need xorriso "apt install xorriso"
need mcopy   "apt install mtools"
if [ "$MISSING" != 0 ]; then
    echo "   请先安装缺失依赖后重试。" >&2
    exit 1
fi

step() {   # step <描述> <日志> <命令...>
    local desc="$1"; shift
    local log="$1"; shift
    echo "=== $desc ==="
    if "$@" > "$log" 2>&1; then
        echo "  OK (${log})"
        return 0
    fi
    echo "  !! 失败 —— 日志尾部（${log}）："
    tail -20 "$log"
    exit 1
}

step "1) 用户态应用：构建全部 .aua" "$LOG_DIR/用户态应用.log" make -C "$APP"

step "2) 终端：构建 Aura终端tty.aua" "$LOG_DIR/终端.log" bash "$USR_SCRIPTS/终端build.sh"

# 2b) Rust 桌面（可选）：ISO 需要 编译产物/应用产物/Aura桌面2.0/Aura桌面2.0.aua，
#     由命令行 `gui -1` 启动；缺它会少一个应用包。
if command -v cargo > /dev/null 2>&1; then
    step "2b) Rust 桌面：构建 Aura桌面2.0.aua" "$LOG_DIR/桌面.log" \
         bash "$USR_SCRIPTS/build_aura2.sh"
else
    echo "=== 2b) 跳过 Rust 桌面（未找到 cargo）==="
    echo "  提示：没有 Rust 工具链时 ISO 仍可生成，但桌面包缺失。"
fi

# 2c) Rust 内置应用：任务管理器 / 设置 / 文件管理器 / 计算器 / 记事本。
# ISO 的快捷方式目录 /usr/root/zm 直接收录这些包；不打包则桌面只有壁纸和 Dock，
# 开始菜单/桌面图标/快捷键找不到任何 Aura 应用。
if command -v cargo > /dev/null 2>&1; then
    step "2c) Rust 内置应用：任务管理器 / 设置 / 文件管理器 / 计算器 / 记事本" "$LOG_DIR/内置应用.log" \
         bash "$USR_SCRIPTS/build_zm.sh"
else
    echo "=== 2c) 跳过 Rust 内置应用（未找到 cargo）==="
fi

# 2c2) Aura输入法安装包（可选源码/Aura输入法 → run/安装包/Aura输入法.aua，由安装向导/包管理器安装）。
if command -v cargo > /dev/null 2>&1; then
    step "2c2) Aura输入法安装包：Aura输入法.aua" "$LOG_DIR/Aura输入法.log" \
         bash "$USR_SCRIPTS/build_ime.sh"
else
    echo "=== 2c2) 跳过 Aura输入法安装包（未找到 cargo）==="
fi

# 2d) Material 桌面（可选源码）默认不再参与构建：一次 make 只产出 Aura桌面2.0 单桌面 ISO。
#     仍可选单独构建：make material-iso（见 项目文档/入门指南/构建与运行.md）。
MATERIAL=0

step "3) 内核：编译" "$LOG_DIR/内核.log" make -C "$KRN"

echo "=== 4) 打包 ISO ==="
if ! env MINI_GUI=1 MINI_GUI_EXTRA= make -C "$KRN" iso > "$LOG_DIR/镜像.log" 2>&1; then
    echo "  !! ISO 构建失败 —— 日志尾部："
    tail -20 "$LOG_DIR/镜像.log"
    exit 1
fi
echo "  OK"
grep -aE 'ISO 镜像生成完成' "$LOG_DIR/镜像.log" | head -3

echo
echo "=== 全部完成 ==="
ls -lh "$OUT_ROOT/AuraOS.iso" 2>/dev/null
