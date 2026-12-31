#!/bin/bash
# ============================================================================
# AuraOS ISO 构建脚本
# 产出: 编译产物/AuraOS.iso          (桌面版, 含 Desktop 菜单项)
#       编译产物/AuraOS-console.iso  (CONSOLE_ONLY=1, 纯命令行)
# 引导: GRUB2 (grub-mkrescue, 同时产出 BIOS + UEFI 两条引导链)
#   - boot/AuraOS-kernel.elf   完整内核 (multiboot2)
#   - boot/grub/grub.cfg       菜单(multiboot2 + module2 逐个挂载用户态模块)
#   - run/ rootfs/          与内核 VFS 目录树一模一样的真实文件布局
#     (VFS 根下的一切由 rootfs/rootfs.pack 决定: 目录/账户/模块 .bin/配置,
#      内核不再有任何目录名硬编码 —— 树是什么, 取决于包里有什么)
# ============================================================================

set -e

# K62d: 强制 UTF-8 locale——中文 .aua 文件名(basename/cp/环境变量)在 C locale 下
#   会乱码, 导致 grub.cfg 的 module_string 丢中文 → 内核 VFS 注册失败。
export LC_ALL=zh_CN.UTF-8 LANG=zh_CN.UTF-8

SCRIPT_DIR="$(cd "$(dirname "$0")" && pwd)"
REPO_ROOT="$(cd "$SCRIPT_DIR/../.." && pwd)"
cd "$REPO_ROOT"
OUT_ROOT="$REPO_ROOT/编译产物"
KERNEL="$OUT_ROOT/内核构建/AuraOS-kernel.elf"
ISO_DIR="$OUT_ROOT/镜像暂存"
ISO="${ISO_OUT:-$OUT_ROOT/AuraOS.iso}"
MANIFEST="$OUT_ROOT/内核构建/fs_manifest.h"

# [瘦身] 纯命令行版开关: 设为 1 时, ISO 只含 内核 + 终端 tty(含命令包等),
#   不收集桌面应用、grub.cfg 只保留终端与关机等条目、不进桌面。
#   用法: make iso-console   (等价 CONSOLE_ONLY=1 bash 脚本工具/内核脚本/build_iso.sh)
CONSOLE_ONLY="${CONSOLE_ONLY:-0}"
export CONSOLE_ONLY          # python 段(grub.cfg 生成)也要读它

# 【2026-11-07】第 1 代 dt HTML 桌面（C 引擎 + Aura桌面.html + 图标/壁纸）已彻底退休。
#   桌面由 Rust 的 run/Aura桌面2.0/ 承担（共享图形引擎在 run/aura系统服务/）。旧 dt 渲染引擎**既不编译、也不进镜像**：
#     · Aura渲染引擎.aua（旧 HTML 桌面宿主）—— 见下方 run/ 收集循环的硬排除
#     · dt 素材（HTML/图标/壁纸/软件页/引导壁纸）默认不进 ISO，DT_ASSETS=1 才拷素材
#   dt/ 源码保留在工作区供查阅，但 Makefile 不再有任何生成旧引擎 ELF/.aua 的规则。
DT_ASSETS="${DT_ASSETS:-0}"

# 【产物隔离 2026-11-05】console 版不再覆盖桌面版。
#   以前 make iso 与 make iso-console 都写 编译产物/AuraOS.iso, 谁后构建谁生效 ——
#   症状是"同一个 ISO 一会儿有 Desktop 一会儿只有 Console", 排查很久才发现是被
#   上一次 iso-console 覆盖了。现在按用途分名, 挂载时不会再张冠李戴。
if [ "$CONSOLE_ONLY" = "1" ]; then
    ISO="${ISO_OUT:-$OUT_ROOT/AuraOS-console.iso}"
fi

if [ ! -f "$KERNEL" ]; then
    echo "!! 内核不存在: $KERNEL，请先 make"
    exit 1
fi
if [ ! -f "$MANIFEST" ]; then
    echo "!! 清单不存在: $MANIFEST，请先 make (生成 fs_manifest.h)"
    exit 1
fi

echo "=== 正在生成 ISO 镜像 (含 VFS 目录树) ==="

rm -rf "$ISO_DIR"

# ---------- 1. boot/ (GRUB2 引导) ----------
# 【2026-11-13 引导器切换】原 Limine 已完全移除, 改为 GRUB2:
#   · 配置为 boot/grub/grub.cfg (GRUB 标准位置), 内核用 multiboot2 协议加载,
#     用户态模块用 module2 逐个挂上 (MB2 module tag 的字符串 = VFS 路径, 与
#     内核 install_iso_apps 的约定完全一致, 内核侧无需任何改动);
#   · ISO 由 grub-mkrescue 生成, 同时带 i386-pc(BIOS) 与 x86_64-efi(UEFI)
#     两条引导链 —— 不再依赖任何外部引导器二进制;
#   · 依赖包 (Ubuntu/WSL): grub-pc-bin grub-efi-amd64-bin grub-common mtools xorriso
mkdir -p "$ISO_DIR/boot/grub" "$ISO_DIR/EFI/BOOT"
cp "$KERNEL" "$ISO_DIR/boot/AuraOS-kernel.elf"

GRUB_MKRESCUE="$(command -v grub-mkrescue || command -v grub2-mkrescue || true)"
if [ -z "$GRUB_MKRESCUE" ]; then
    echo "!! 未找到 grub-mkrescue —— 请安装: apt install grub-pc-bin grub-efi-amd64-bin mtools xorriso"
    exit 1
fi

# ---------- 6x. 预收集 用户源码/ 终端源码/ 下 .aua 包（供 GRUB 模块行 + ISO 拷贝共用） ----------
# 2026-09-22 目录重组: 原 as/ → 用户源码/, 原 cm/ → 终端源码/ (内为终端模块)。
AS_SRC_ROOT=""
for _c in "$REPO_ROOT/用户源码"; do
    [ -d "$_c" ] && { AS_SRC_ROOT="$_c"; break; }
done
if [ -z "$AS_SRC_ROOT" ]; then
    echo "!! 找不到用户源码目录: $REPO_ROOT/用户源码" >&2
    exit 1
fi
CMD_SRC_ROOT="$REPO_ROOT/终端源码"   # 命令包(终端模块)
# 英文名中转目录 (避免中文名 cp 乱码)
STAGE_DIR="$(mktemp -d "${TMPDIR:-/tmp}/aura_stage.XXXXXX")"
cleanup_stage() { rm -rf "$STAGE_DIR"; }
trap cleanup_stage EXIT
# 中文名 → 英文名 映射 (仅中转用英文名, 内核按原中文名加载)
declare -A AURA_RENAME=(
    ["任务管理器.aua"]="taskmgr.aua"
    ["文件管理器.aua"]="filemgr.aua"
    ["浏览器.aua"]="browser.aua"
    ["Aura终端tty.aua"]="auratty.aua"
    ["视频播放器.aua"]="videoplayer.aua"
    ["设置.aua"]="settings.aua"
    ["图像解码服务.aua"]="svc_imgdecode.aua"
    ["视频解码服务.aua"]="svc_viddecode.aua"
    ["Aura图形引擎2.0.aua"]="auragfx.aua"
)
shopt -s nullglob
# 【用途分类 · 2026-10-04】不是所有 .aua 都该进桌面 as/。
#   原实现 `aura_files=("$AS_SRC_ROOT"/*.aua)` 一律打包，于是：
#     · 测试程序 hello_usr(ring3 验证) / debin(ABI 验证) 出现在桌面图标里；
#     · 已弃用的 浏览器/视频播放器/终端 仍被打包，白占 ISO 体积。
#   这里按"用途"排除，而不是靠"改了 Makefile 就当它不存在"—— 残留的 .aua
#   文件仍在源码树里，不显式排除就会被重新打进镜像。
#   需要某个包时：EXCLUDE_AS 覆盖，或把它从本列表移走。
# 【架构合并 2026-10-09】窗口管理服务.aua 也排除: 其实现体(Aura图形渲染引擎/窗口管理模块.o)
#   已链进 桌面.aua, 独立服务不再启动; 但源码树里可能残留旧的 .aua 文件,
#   不显式排除就会被打进 as/ 并出现在开始菜单里。
# 【同一批】文件管理器/任务管理器/设置 三个原生 GUI 应用已退休(源码删除),
#   功能改由 dt/Aura桌面/Aura桌面.html 内的 HTML 应用承担 —— 同样排除残留包。
# 【2026-11-07】Aura渲染引擎.aua 也排除：第 1 代 dt HTML 桌面宿主，源码树里
#   还留着旧产物 run/Aura渲染引擎/Aura渲染引擎.aua，不排除就会被 glob 重新打进镜像。
EXCLUDE_AS_DEFAULT="hello_usr.aua debin.aua 浏览器.aua 视频播放器.aua 终端.aua 窗口管理服务.aua 文件管理器.aua 任务管理器.aua 设置.aua Aura任务管理器.aua 文件管理器2.0.aua Aura渲染引擎.aua 计算器.aua 记事本.aua 输入法.aua Aura输入法.aua Wine兼容层.aua"
EXCLUDE_AS="${EXCLUDE_AS:-$EXCLUDE_AS_DEFAULT}"
# 2026-11-06 应用分包：产物统一落在 编译产物/应用产物/<应用名>/<应用名>.aua，
#   本脚本只从这里收集；旧的 用户源码/*.aua、终端源码/*.aua 扁平产物不再读取。
APP_RUN_ROOT="$OUT_ROOT/应用产物"
# [系统服务] 用户源码/服务/ 下各项目的产物根：安装到 /run/aura系统服务/ 并保持子目录结构。
SVC_RUN_ROOT="$APP_RUN_ROOT/aura系统服务"
aura_files=()
for _f in "$APP_RUN_ROOT"/*/*.aua; do
    _b=$(basename "$_f")
    _d=$(basename "$(dirname "$_f")")
    # 【2026-11-07 硬排除】第 1 代 dt 渲染引擎：按**目录名**拦，
    #   不受 EXCLUDE_AS 环境变量覆盖影响，也不受将来产物改名影响。
    #   源码保留在 用户源码/dt/，但本编译链不再产出、不再装载它。
    if [ "$_d" = "Aura渲染引擎" ]; then
        echo "  [跳过 run/] $_d/$_b  (第 1 代 dt 渲染引擎，已退休)"
        continue
    fi
    # 旧服务布局残留（已迁到 aura系统服务/）：避免旧产物被重新打进 run/ 造成重复。
    if [ "$_d" = "aura服务" ] || [ "$_d" = "软件包服务" ] || [ "$_d" = "包管理器" ]; then
        echo "  [跳过 run/] $_d/$_b  (旧服务布局残留，已迁至 aura系统服务/)"
        continue
    fi
    case " $EXCLUDE_AS " in
        *" $_b "*) echo "  [跳过 run/] $_b  (测试程序或已弃用)"; continue;;
    esac
    aura_files+=("$_f")
done
# [系统服务] 递归收集 aura系统服务/ 下的嵌套服务包（媒体解码服务/…），保持源码子目录结构。
if [ -d "$SVC_RUN_ROOT" ]; then
    while IFS= read -r -d '' _f; do
        _b=$(basename "$_f")
        case " $EXCLUDE_AS " in
            *" $_b "*) echo "  [跳过 run/] $_b  (测试程序或已弃用)"; continue;;
        esac
        _have=0
        for _g in "${aura_files[@]}"; do
            [ "$_g" = "$_f" ] && _have=1
        done
        [ "$_have" = 1 ] || aura_files+=("$_f")
    done < <(find "$SVC_RUN_ROOT" -mindepth 2 -type f -name '*.aua' -print0 2>/dev/null | sort -z)
fi
# K71/K74: cm/命令/ 下的独立命令包(通用惯例: 一命令一文件, 执行包后缀 .ml)
cmd_dir_aura_files=("$CMD_SRC_ROOT"/命令/*.ml)
shopt -u nullglob
# [瘦身] 纯命令行版: 不收集 as/ 桌面应用(空数组 → 下方 module 行/as 拷贝循环自然为空)
if [ "$CONSOLE_ONLY" = 1 ]; then
    # [2026-10-02 修复] 原数组含 "$AS_SRC_ROOT/bb.aua", 但 bb.aua 在源码树中
#   【不存在】(旧布局里残留过测试产物), 数组里的它会让下方拷贝循环
    #   在 `set -e` 下立即中止 ⇒ `make iso-console` 必然失败。
    #   软件包服务是用户态服务, 与"纯命令行版"无冲突, 故仅保留它。
    aura_files=()
    [ -f "$SVC_RUN_ROOT/软件包服务.aua" ] \
        && aura_files+=("$SVC_RUN_ROOT/软件包服务.aua")
    # 【2026-11-09 修复】Console 菜单项的 init= 就是终端 tty，精简集必须无条件带上；
    #   否则开机即刷 "[AURA] 读取失败: run/Aura终端tty/Aura终端tty.aua"。
    TTY_APP="$APP_RUN_ROOT/Aura终端tty/Aura终端tty.aua"
    if [ -f "$TTY_APP" ]; then
        aura_files+=("$TTY_APP")
    else
        echo "  [CONSOLE_ONLY] 警告: 缺少 $TTY_APP —— Console 菜单项将无法启动" >&2
    fi
    # [B 阶段] CONSOLE_EXTRA="名字1 名字2" 可把 run/ 下的额外应用打进命令行 ISO。
    #   用途：把 ring3 迁移的验证应用（如 hello_usr）单独放进精简镜像做实测，
    #   而不必打包整个桌面 —— 保持测试镜像小、启动快。
    for _x in ${CONSOLE_EXTRA:-}; do
        [ -f "$APP_RUN_ROOT/$_x/$_x.aua" ] && aura_files+=("$APP_RUN_ROOT/$_x/$_x.aua") \
            && echo "  [CONSOLE_EXTRA] 追加应用: $_x/$_x.aua"
    done
fi

# MINI_GUI: 最小 GUI 组合 —— 只收集 桌面(图形栈/gc_* 已并入桌面, 见 2026-10-09 架构合并)(其余 as/ 应用不参与
#   module 行与 ISO 拷贝), 用于"内核 + 终端 + 桌面 + 窗口管理服务"的极简桌面验证。
#   用法: MINI_GUI=1 bash 脚本工具/内核脚本/build_iso.sh
#         MINI_GUI=1 MINI_GUI_EXTRA="视频播放器" bash 脚本工具/内核脚本/build_iso.sh   # 按需追加应用(空格分隔)
if [ "${MINI_GUI:-0}" = 1 ]; then
    # 【2026-11-06】桌面换代为 Aura图形引擎2.0（Rust）。旧 dt HTML 引擎
    #   (Aura渲染引擎.aua) 不再参与构建与打包。
    # 桌面与图形引擎解耦：两套桌面共用 Aura图形引擎2.0 crate，各自独立打包进
    # run/Aura桌面2.0/ 与 run/Material桌面/，由命令行 `gui -1` / `gui -2` 选择启动。
    aura_files=()
    DESKTOP_APP="$APP_RUN_ROOT/Aura桌面2.0/Aura桌面2.0.aua"
    if [ -f "$DESKTOP_APP" ]; then
        aura_files+=("$DESKTOP_APP")
    else
        echo "  [MINI_GUI] 未找到 $DESKTOP_APP —— 本次镜像不带桌面（只出终端）"
    fi
    # 独立图形引擎共享服务包：内核引导期装载为共享窗，两套桌面加载期绑定 aura_gfx_*。
    ENGINE_APP="$SVC_RUN_ROOT/Aura图形引擎2.0/Aura图形引擎2.0.aua"
    if [ -f "$ENGINE_APP" ]; then
        aura_files+=("$ENGINE_APP")
    else
        echo "  [MINI_GUI] 缺少 $ENGINE_APP —— 桌面将无法绑定共享图形引擎" >&2
    fi
    # 包管理器（pkg 命令前端）：/run/aura系统服务/包管理器/包管理器.aua。
    PKG_APP="$SVC_RUN_ROOT/包管理器/包管理器.aua"
    if [ -f "$PKG_APP" ]; then
        aura_files+=("$PKG_APP")
    fi
    if [ "${AURA_MATERIAL:-0}" = 1 ]; then
        MATERIAL_APP="$OUT_ROOT/Material/Material桌面/Material桌面.aua"
        [ -f "$MATERIAL_APP" ] || { echo "缺少 Material 桌面包" >&2; exit 1; }
        aura_files+=("$MATERIAL_APP")
    fi
    # 【2026-11-07 修复】终端 tty 必须常驻精简集：
    #   · GRUB 的终端菜单项 cmdline 是 init=run/Aura终端tty/Aura终端tty.aua；
    #   · 桌面里的"终端"应用也从同一个包加载。
    #   精简集漏掉它的表现（实测）：进 Console 后无限刷
    #     "[AURA] 读取失败: run/Aura终端tty/Aura终端tty.aua"
    #     "[应用层] ... 异常(码 -1), 已重载 1330 次"
    #   所以不能只靠 MINI_GUI_EXTRA 追加，必须无条件带上。
    TTY_APP="$APP_RUN_ROOT/Aura终端tty/Aura终端tty.aua"
    if [ -f "$TTY_APP" ]; then
        aura_files+=("$TTY_APP")
    else
        echo "  [MINI_GUI] 警告: 缺少 $TTY_APP —— Console 菜单项将无法启动" >&2
    fi
    for extra in ${MINI_GUI_EXTRA:-}; do
        [ -f "$APP_RUN_ROOT/${extra}/${extra}.aua" ] && aura_files+=("$APP_RUN_ROOT/${extra}/${extra}.aua")
    done
    echo "[MINI_GUI] 精简应用集: ${aura_files[*]##*/}"
fi

# 【R15】BRIDGE_TEST=1：交界层严格自检 B8 要真跑一个"main 直接返回"的既有包，
#   run/aura系统服务/deb软件兼容层/debin.aua 是唯一满足条件的（tty/图形引擎/软件包服务都是常驻主循环）。
#   它在默认 EXCLUDE_AS 里，这里按需追加，不污染日常镜像。
if [ "${BRIDGE_TEST:-0}" = 1 ] && [ -f "$SVC_RUN_ROOT/deb软件兼容层/debin.aua" ]; then
    _have=0
    for _f in "${aura_files[@]}"; do
        [ "$(basename "$_f")" = "debin.aua" ] && _have=1
    done
    if [ "$_have" = 0 ]; then
        aura_files+=("$SVC_RUN_ROOT/deb软件兼容层/debin.aua")
        echo "  [BRIDGE_TEST] 追加 run/aura系统服务/deb软件兼容层/debin.aua (完整加载链路用)"
    fi
fi

# 【系统服务】/run/aura系统服务/*：图像/视频解码与图形引擎等用户态共享服务库。
#   MINI_GUI / CONSOLE_ONLY 会清空 aura_files，故在两段之后、MODULE_LINES 之前
#   统一追加（带去重，默认模式收集循环已包含时不重复）。
for _svc in 图像解码服务 视频解码服务; do
    _f="$SVC_RUN_ROOT/媒体解码服务/$_svc.aua"
    [ -f "$_f" ] || continue
    _have=0
    for _g in "${aura_files[@]}"; do
        [ "$_g" = "$_f" ] && _have=1
    done
    [ "$_have" = 1 ] || aura_files+=("$_f")
done

# 引导配置模块行收集（最终写成 grub.cfg 的 module2 行）
#   MODULE_LINES 仍沿用"module_path / module_string"两行的中间格式:
#   生成 grub.cfg 时只取 module_string 作为路径, 输出
#       module2 /<路径> <路径>
# 2026-10-31 系统目录树改造：ISO 内程序统一放 run/（原 as/ + cm/ 合并），
#   module_string 统一带 "run/" 前缀，install_iso_apps 据此注册到 VFS run/。
SW_DIR_NAME="run"
AURA_SVC_DIR_NAME="aura系统服务"
AURA_FONT_DIR_NAME="aura字库"
USER_DIR_NAME="usr"
MODULE_LINES=""
if [ ${#aura_files[@]} -gt 0 ]; then
    for hf in "${aura_files[@]}"; do
        bn="$(basename "$hf")"
        # 相对 应用产物/ 的目录即 run/ 下的子目录：普通应用 <应用名>/，服务保留
        # aura系统服务/<子目录>/ 结构（与 用户源码/服务/ 一致）；例外路径退回单层目录名。
        _rel="${hf#$APP_RUN_ROOT/}"
        if [ "$_rel" != "$hf" ]; then
            sub="$(dirname "$_rel")"
        else
            sub="$(basename "$(dirname "$hf")")"
        fi
        MODULE_LINES="${MODULE_LINES}    module_path: odd(1:):/${SW_DIR_NAME}/${sub}/${bn}"$'\n'
        MODULE_LINES="${MODULE_LINES}    module_string: ${SW_DIR_NAME}/${sub}/${bn}"$'\n'
    done
fi

# ---------- 6x2. 应用真实安装目录 /run/<应用名>/ ----------
# 桌面启动时扫描 /run 下每个应用自己的目录并读取 <应用名>.aua。
# 不再往 /usr/root/zm 复制整套应用包；那里只保留用户普通桌面文件。
# GRUB 模块上限61，五个应用各一个模块，总计54。
# 【2026-12-28 包管理器】计算器不再预装 —— 改为"预置安装包"放 run/安装包/，
#   由终端 `pkg install /run/安装包/计算器.aua` 装到 run/计算器/（见下方 6x2b）。
# 【2027-01-01】记事本同样改为预置安装包（run/安装包/记事本.aua），不再预装。
if [ "$CONSOLE_ONLY" != 1 ]; then
    _zm_n=0
    # 任务管理器/设置/文件管理器已改为桌面内置窗口；计算器/记事本改为预置安装包。
    for _z in; do
        # 清掉旧版构建留在暂存区的快捷方式副本，应用只在 /run 存一份真实文件。
        rm -f "$ISO_DIR/usr/root/zm/$_z.aua"
        _src="$APP_RUN_ROOT/$_z/$_z.aua"
        if [ ! -f "$_src" ]; then
            echo "  [/run] 缺少 $_src —— 桌面不会显示该应用"
            continue
        fi
        _zm_n=$((_zm_n + 1))
        _stage="zm_${_zm_n}.aua"
        cp "$_src" "$STAGE_DIR/$_stage"
        mkdir -p "$ISO_DIR/run/$_z"
        cp "$STAGE_DIR/$_stage" "$ISO_DIR/run/$_z/$_z.aua"
        MODULE_LINES="${MODULE_LINES}    module_path: odd(1:):/run/${_z}/${_z}.aua"$'\n'
        MODULE_LINES="${MODULE_LINES}    module_string: run/${_z}/${_z}.aua"$'\n'
        echo "  安装目录: run/$_z/$_z.aua"
    done
fi

# ---------- 6x2b. 预置安装包 run/安装包/*.aua ----------
# 包管理器已迁到 aura系统服务/包管理器/包管理器.aua（终端 pkg 命令按该路径加载），
# 不再作为 run/命令/pkg.ml 或桌面可见应用安装；安装包目录 run/安装包/ 里放的是
# 【未被安装的安装包】：用户不输入 pkg install 就不会落到 run/<应用名>/。
if [ "$CONSOLE_ONLY" != 1 ]; then
    _pkgdir="$ISO_DIR/${SW_DIR_NAME}/安装包"
    mkdir -p "$_pkgdir"
    _calc="$APP_RUN_ROOT/计算器/计算器.aua"
    if [ -f "$_calc" ]; then
        cp "$_calc" "$STAGE_DIR/pkg_calc.aua"
        cp "$STAGE_DIR/pkg_calc.aua" "$_pkgdir/计算器.aua"
        MODULE_LINES="${MODULE_LINES}    module_path: odd(1:):/${SW_DIR_NAME}/安装包/计算器.aua"$'\n'
        MODULE_LINES="${MODULE_LINES}    module_string: ${SW_DIR_NAME}/安装包/计算器.aua"$'\n'
        echo "  预置安装包: run/安装包/计算器.aua"
    else
        echo "  !! 缺少 $_calc —— 计算器安装包未预置" >&2
    fi
    # 记事本安装包：装到 /run/记事本/ 后桌面/开始菜单出现"记事本"应用与图标；未安装前无目录无图标。
    _note="$APP_RUN_ROOT/记事本/记事本.aua"
    if [ -f "$_note" ]; then
        cp "$_note" "$STAGE_DIR/pkg_note.aua"
        cp "$STAGE_DIR/pkg_note.aua" "$_pkgdir/记事本.aua"
        MODULE_LINES="${MODULE_LINES}    module_path: odd(1:):/${SW_DIR_NAME}/安装包/记事本.aua"$'\n'
        MODULE_LINES="${MODULE_LINES}    module_string: ${SW_DIR_NAME}/安装包/记事本.aua"$'\n'
        echo "  预置安装包: run/安装包/记事本.aua"
    else
        echo "  !! 缺少 $_note —— 记事本安装包未预置" >&2
    fi
    # 输入法安装包：装到 /run/Aura输入法/Aura输入法.aua 后托盘输入法列表收录，
    # 选中"Aura输入法"即可在桌面输入框用离线拼音打字。
    _ime="$APP_RUN_ROOT/Aura输入法/Aura输入法.aua"
    if [ -f "$_ime" ]; then
        cp "$_ime" "$STAGE_DIR/pkg_ime.aua"
        cp "$STAGE_DIR/pkg_ime.aua" "$_pkgdir/Aura输入法.aua"
        MODULE_LINES="${MODULE_LINES}    module_path: odd(1:):/${SW_DIR_NAME}/安装包/Aura输入法.aua"$'\n'
        MODULE_LINES="${MODULE_LINES}    module_string: ${SW_DIR_NAME}/安装包/Aura输入法.aua"$'\n'
        echo "  预置安装包: run/安装包/Aura输入法.aua"
    else
        echo "  !! 缺少 $_ime —— 输入法安装包未预置" >&2
    fi
fi

# 桌面菜单项只在桌面包真的进镜像时才生成 —— 否则 GRUB 会引导一个不存在的
# init=run/... 模块，内核只能报"读取失败"。
HAS_DESKTOP=0
for hf in "${aura_files[@]}"; do
    case "$(basename "$hf")" in
        Aura桌面2.0.aua|Material桌面.aua) HAS_DESKTOP=1 ;;
    esac
done
export HAS_DESKTOP
# HTML 桌面外壳源文件（第 1 代 dt 桌面已退休，仅在 DT_ASSETS=1 时保留）

DT_HTML_SRC="$AS_SRC_ROOT/dt/Aura桌面/Aura桌面.html"
if [ "$DT_ASSETS" = 1 ] && [ -f "$DT_HTML_SRC" ]; then
    MODULE_LINES="${MODULE_LINES}    module_path: odd(1:):/${SW_DIR_NAME}/Aura桌面.html"$'\n'
    MODULE_LINES="${MODULE_LINES}    module_string: ${SW_DIR_NAME}/Aura桌面.html"$'\n'
fi
# 终端模块(Aura终端tty)已并入 run/ 分包收集，不再单独列出。
# K93: 独立命令包打包为单个"命令包仓库" run/命令.pack ——
#   引导器(limine 时期发现)对单个菜单条目的模块解析存在截断(约第 30 个模块后丢弃),
#   129 个 .ml 逐个作模块会导致 ls/tar 等字典序靠后的命令包全部丢失
#   (终端报 "读取失败" 并回退内置实现)。改为打包成单个模块, 由内核
#   install_iso_apps 按内部目录解包注册到 VFS run/命令/。
#   包格式: "HDPK1\n" + 目录行("文件名 长度\n" × N) + 空行 + 数据区(顺序拼接)
if [ ${#cmd_dir_aura_files[@]} -gt 0 ]; then
    CMD_PACK="$ISO_DIR/${SW_DIR_NAME}/命令.pack"
    mkdir -p "$(dirname "$CMD_PACK")"
    python3 - "$CMD_PACK" "${cmd_dir_aura_files[@]}" << 'PKEOF'
import sys, os
out = sys.argv[1]
files = sys.argv[2:]
dirs = []
data = b''
for f in files:
    name = os.path.basename(f)
    with open(f, 'rb') as fh:
        c = fh.read()
    # 条目自带相对路径: 内核按路径解包到 run/ 之下(不再认识"命令"这种业务目录)
    dirs.append(('命令/%s %d' % (name, len(c))).encode())
    data += c
with open(out, 'wb') as fh:
    fh.write(b'HDPK1\n')
    fh.write(b'\n'.join(dirs))
    fh.write(b'\n\n')
    fh.write(data)
PKEOF
    MODULE_LINES="${MODULE_LINES}    module_path: odd(1:):/${SW_DIR_NAME}/命令.pack"$'\n'
    MODULE_LINES="${MODULE_LINES}    module_string: ${SW_DIR_NAME}/命令.pack"$'\n'
fi

# ---------- 5y. 全量 UTF-8 点阵字库 → run/aura系统服务/aura字库/GNU_Unifont字库_18.0.01.hdf ----------
#   来源 GNU Unifont 18.0.01（Unicode 18.0 全码点空间，126743 字形 16x16），由
#   脚本工具/make_utf8_font.py 转成 .hdf（4.8MB）。不编进内核，运行时由
#   install_iso_apps 作为全量字形来源装载。
FONT_SRC="$REPO_ROOT/内核源码/字库源/GNU_Unifont字库_18.0.01.hdf"
if [ -f "$FONT_SRC" ]; then
    MODULE_LINES="${MODULE_LINES}    module_path: odd(1:):/${SW_DIR_NAME}/${AURA_SVC_DIR_NAME}/${AURA_FONT_DIR_NAME}/GNU_Unifont字库_18.0.01.hdf"$'\n'
    MODULE_LINES="${MODULE_LINES}    module_string: ${SW_DIR_NAME}/${AURA_SVC_DIR_NAME}/${AURA_FONT_DIR_NAME}/GNU_Unifont字库_18.0.01.hdf"$'\n'
else
    echo "   (跳过字库: 未找到 字库源/GNU_Unifont字库_18.0.01.hdf，可用 脚本工具/make_utf8_font.py 生成)"
fi
# ---------- 5z. Aura 自有字库覆盖层 → run/aura系统服务/aura字库/Aura字体.hdf ----------
#   GNU Unifont 主库 GNU_Unifont字库_18.0.01.hdf 保持只读不改；个别自定义字形（如 U+262F 太极图）放这里，
#   内核 fbcon 按【覆盖层优先、GNU Unifont 主库兜底】查找。由 脚本工具/make_aura_font.py 生成。
AURA_FONT_SRC="$REPO_ROOT/内核源码/字库源/Aura字体.hdf"
if [ -f "$AURA_FONT_SRC" ]; then
    MODULE_LINES="${MODULE_LINES}    module_path: odd(1:):/${SW_DIR_NAME}/${AURA_SVC_DIR_NAME}/${AURA_FONT_DIR_NAME}/Aura字体.hdf"$'\n'
    MODULE_LINES="${MODULE_LINES}    module_string: ${SW_DIR_NAME}/${AURA_SVC_DIR_NAME}/${AURA_FONT_DIR_NAME}/Aura字体.hdf"$'\n'
else
    echo "   (跳过 Aura 覆盖字库: 未找到 字库源/Aura字体.hdf，可用 脚本工具/make_aura_font.py 生成)"
fi
# ---------- 5z2. Aura 彩色表情字库 → run/aura系统服务/aura字库/Aura表情.hdf ----------
#   HDFC1 彩色位图(ARGB8888)，内核按文件头魔数识别为彩色字库，与单色点阵并存：
#   文字仍走 GNU_Unifont字库_18.0.01.hdf，emoji 等彩色图标走这里(glyph 优先)。由 脚本工具/make_emoji_font.py 生成。
EMOJI_FONT_SRC="$REPO_ROOT/内核源码/字库源/Aura表情.hdf"
if [ -f "$EMOJI_FONT_SRC" ]; then
    MODULE_LINES="${MODULE_LINES}    module_path: odd(1:):/${SW_DIR_NAME}/${AURA_SVC_DIR_NAME}/${AURA_FONT_DIR_NAME}/Aura表情.hdf"$'\n'
    MODULE_LINES="${MODULE_LINES}    module_string: ${SW_DIR_NAME}/${AURA_SVC_DIR_NAME}/${AURA_FONT_DIR_NAME}/Aura表情.hdf"$'\n'
else
    echo "   (跳过 Aura 表情字库: 未找到 字库源/Aura表情.hdf，可用 脚本工具/make_emoji_font.py 生成)"
fi
# ---------- 5z3. 终端背景图 → run/Aura终端tty/背景.bin ----------
#   AUBG1 资源(5字节魔数 + u32 宽 + u32 高 + RGB565 小端)，由
#   终端源码/工具/png_to_bg.py 从 终端背景.png 生成。内核安装时按魔数识别
#   (不认文件名)，fbcon 按当前分辨率最近邻采样 —— 分辨率/缩放变化自动适配。
TTY_BG_SRC="$REPO_ROOT/终端源码/终端模块/背景.bin"
if [ -f "$TTY_BG_SRC" ]; then
    mkdir -p "$ISO_DIR/${SW_DIR_NAME}/Aura终端tty"
    cp -f "$TTY_BG_SRC" "$ISO_DIR/${SW_DIR_NAME}/Aura终端tty/背景.bin"
    MODULE_LINES="${MODULE_LINES}    module_path: odd(1:):/${SW_DIR_NAME}/Aura终端tty/背景.bin"$'\n'
    MODULE_LINES="${MODULE_LINES}    module_string: ${SW_DIR_NAME}/Aura终端tty/背景.bin"$'\n'
    echo "  终端背景: 背景.bin ($(stat -c%s "$TTY_BG_SRC") 字节)"
else
    echo "   (跳过终端背景: 未找到 终端源码/终端模块/背景.bin, 用 工具/png_to_bg.py 生成)"
fi
# ---------- 5z4. 第二张终端背景图 → run/Aura终端tty/背景2.bin ----------
TTY_BG2_SRC="$REPO_ROOT/终端源码/终端模块/背景2.bin"
if [ -f "$TTY_BG2_SRC" ]; then
    mkdir -p "$ISO_DIR/${SW_DIR_NAME}/Aura终端tty"
    cp -f "$TTY_BG2_SRC" "$ISO_DIR/${SW_DIR_NAME}/Aura终端tty/背景2.bin"
    MODULE_LINES="${MODULE_LINES}    module_path: odd(1:):/${SW_DIR_NAME}/Aura终端tty/背景2.bin"$'\n'
    MODULE_LINES="${MODULE_LINES}    module_string: ${SW_DIR_NAME}/Aura终端tty/背景2.bin"$'\n'
    echo "  终端背景2: 背景2.bin ($(stat -c%s "$TTY_BG2_SRC") 字节)"
else
    echo "   (跳过第二张终端背景: 未找到 终端源码/终端模块/背景2.bin)"
fi

# ---------- 6x. 桌面资源：按桌面分目录暂存，随 rootfs.pack 进 VFS ----------
# 两套桌面各自的图标/壁纸资源默认启动不互通，并且都在自己目录里**保留源码目录结构**：
#   /run/Aura桌面2.0/Aura桌面资源/Aura桌面图标|Aura壁纸/**.png
#   /run/Material桌面/Aura桌面资源/{同样的图标目录 + 它自己的 Aura壁纸 + 图标/字形数据}
# 这里只剩桌面自己的图标（开始菜单/搜索/通知/控制中心/回收站/此电脑/文本文档/电池/磁盘…）；
# 各软件自己的图标（含文件管理器的用户目录图标与文件夹字形、设置的分页图标）跟随应用
# 放在 run/<应用>/图标/（见 6x4）。目录与文件名就是源码里的样子，
# 桌面包里 图标池::目录图标文件 与本布局一一对应。
AURA_RES_SRC="$REPO_ROOT/用户源码/Aura桌面2.0/Aura桌面资源"

# 按源码结构拷桌面自带图标：Aura桌面图标（递归保留 <应用>/ 子文件夹）
copy_icon_tree() {
    local src="$1" dst="$2" sub _f _rel
    for sub in "Aura桌面图标"; do
        [ -d "$src/$sub" ] || continue
        mkdir -p "$dst/$sub"
        while IFS= read -r _f; do
            [ -f "$_f" ] || continue
            _rel="${_f#"$src/$sub"/}"
            mkdir -p "$dst/$sub/$(dirname "$_rel")"
            cp -f "$_f" "$dst/$sub/$_rel"
        done < <(find "$src/$sub" -type f -iname '*.png' -print | sort -V)
    done
}

# 按文件名自然序拷壁纸（壁纸1..壁纸20），保证 VFS 列举顺序与源码一致
copy_walls() {
    local src="$1" dst="$2" _f _n=0
    [ -d "$src" ] || { echo "壁纸目录不存在: $src" >&2; return 0; }
    mkdir -p "$dst"
    while IFS= read -r _f; do
        [ -n "$_f" ] || continue
        cp -f "$_f" "$dst/"
        _n=$((_n + 1))
    done < <(find "$src" -maxdepth 1 -type f -iname '*.png' -print | sort -V)
    echo "  壁纸: $_n 张 → $dst/"
}

if [ -d "$AURA_RES_SRC" ]; then
    _native_res="$ISO_DIR/run/Aura桌面2.0/Aura桌面资源"
    copy_icon_tree "$AURA_RES_SRC" "$_native_res"
    copy_walls "$AURA_RES_SRC/Aura壁纸" "$_native_res/Aura壁纸"
    echo "  Aura 桌面资源 → $_native_res/"
fi
if [ "${AURA_MATERIAL:-0}" = 1 ]; then
    _mat_res="$ISO_DIR/run/Material桌面/Aura桌面资源"
    # Material 桌面用同一套图标文件名（图标池槽位一致），但只读它自己的目录：
    # 这里给它一份独立拷贝，两套桌面互不读取对方的资源目录。
    if [ -d "$AURA_RES_SRC" ]; then
        copy_icon_tree "$AURA_RES_SRC" "$_mat_res"
    fi
    copy_walls "$OUT_ROOT/Material/壁纸" "$_mat_res/Aura壁纸"
    for _mf in "原版图标.bin" "原版字体.bin"; do
        _src="$OUT_ROOT/Material/Aura桌面2.0/Aura桌面主程序2.0/src/$_mf"
        [ -f "$_src" ] || _src="$OUT_ROOT/Material/Aura桌面2.0/Aura运行时2.0/src/$_mf"
        [ -f "$_src" ] && cp -f "$_src" "$_mat_res/$_mf"
    done
    echo "  Material 桌面资源 → $_mat_res/"
fi

# ---------- 6x4. 应用自带图标: run/<应用>/图标/** ----------
# 独立的用户态应用（记事本/终端/可选应用等）图标仍随各自应用放 run/<应用>/图标/**；
# 任务管理器/设置/文件管理器是桌面内置窗口，图标在 Aura桌面资源/Aura桌面图标/<应用>/。
#   系统应用源码 → 运行目录名（与 build_zm.sh 封包时的 <应用>/<应用>.aua 一致）
APP_ICON_ROOT="$REPO_ROOT/用户源码/系统应用"
copy_app_icons() {
    local src="$1" dst="$2" _f _rel
    [ -d "$src" ] || return 0
    while IFS= read -r _f; do
        [ -f "$_f" ] || continue
        _rel="${_f#"$src"/}"
        mkdir -p "$dst/$(dirname "$_rel")"
        cp -f "$_f" "$dst/$_rel"
    done < <(find "$src" -type f -print | sort -V)
}
if [ "$CONSOLE_ONLY" != 1 ]; then
    # 任务管理器 / 设置 / 文件管理器是桌面内置窗口，没有独立应用目录；
    #   它们的图标已放在 Aura桌面资源/Aura桌面图标/<应用>/，由上面的 copy_icon_tree 递归随桌面资源进镜像。
    # 记事本/计算器不预装：未安装前 run/记事本、run/计算器 不存在（图标随安装包解压后才落位）。
    # 终端：应用目录是 run/Aura终端tty/（背景.bin 也在这里）
    copy_app_icons "$REPO_ROOT/终端源码/终端模块/图标" "$ISO_DIR/run/Aura终端tty/图标"
    # 尚未实现的应用（可选源码/应用/<名>/图标/）：只有图标、还没有软件本体，
    #   桌面上的占位图标仍按 run/<名>/图标/ 取图，将来做出应用直接落到同一目录。
    for _opt in "$REPO_ROOT/可选源码/应用"/*/; do
        [ -d "$_opt" ] || continue
        _on="$(basename "$_opt")"
        copy_app_icons "$_opt/图标" "$ISO_DIR/run/$_on/图标"
    done
    echo "  应用图标 → run/<应用>/图标/（终端/可选应用；任务管理器/设置/文件管理器图标随桌面资源）"
fi

# ---------- 6y. 根文件系统包 rootfs/rootfs.pack ----------
# 【2026-11-02 单一真值源】VFS 根下的目录树全部来自这里:
#   · 一级目录(auraos/run/usr/boot)、账户目录与标准子目录、/etc 配置
#   · auraos 下的模块 .bin(真实构建产物字节，不再是只有名字的空壳)
#   · 动态链接链(lib64/ld.so、libc)、预置 deb
# 内核只按条目路径建树，不含任何目录名/账户名 —— 与 Linux 的根文件系统一致。
# 目录条目用 "路径/ 0" 表达空目录(pack 格式扩展, 见 register_pack_tree)。
# ROOTFS=0 可关闭(内核将得到空根, 终端无家目录 —— 仅供调试)。
ROOTFS_SRC="$REPO_ROOT/用户源码/rootfs"
ROOTFS_ITEMS="${ROOTFS_ITEMS:-lib64/ld-linux-x86-64.so.2 lib/x86_64-linux-gnu/libc.so.6 tmp/hello}"
EXTRA_ASSET_ROOT="$AS_SRC_ROOT/dt/Aura桌面"
DEB_SRC="$REPO_ROOT/用户源码/deb包"
# 账户真值源: "用户名|显示名" 列表；标准子目录顺序即 桌面/文档/下载/图片/视频/音乐
# 2026-11-02: 账户/目录名统一小写 —— 管理员账户 = root，子目录 = zm/wd/xz/tp/sp/yy。
AURA_ACCOUNTS="${AURA_ACCOUNTS:-root|管理员}"
AURA_USER_SUBDIRS="${AURA_USER_SUBDIRS:-zm wd xz tp sp yy}"
# 桌面只显示快捷方式：预装应用的 .desktop 由下面的 python 写进账户桌面目录。
# 【2026-12-28】计算器不在列表里 —— 它是"预置安装包"，由用户 pkg install 安装后
#   由包管理器自己写 usr/root/zm/计算器.desktop（未安装前桌面上不应出现图标）。
# 【2027-01-01】记事本同样不在列表里 —— 未安装前没有 run/记事本、没有文件夹和桌面图标。
if [ "$CONSOLE_ONLY" != 1 ]; then
    AURA_DESKTOP_APPS="${AURA_DESKTOP_APPS:-任务管理器 设置 文件管理器 终端 此电脑 浏览器 照片 绘图 软件商店 回收站}"
fi

if [ "${ROOTFS:-1}" = 1 ]; then
    ROOTFS_PACK="$ISO_DIR/rootfs/rootfs.pack"
    mkdir -p "$(dirname "$ROOTFS_PACK")"
    # ROOTFS_ALL=1: 打包 用户源码/rootfs/ 整棵树(含 XFCE), 用相对路径。慎用: 体积大。
    if [ "${ROOTFS_ALL:-0}" = 1 ]; then
        ROOTFS_ITEMS="$(cd "$ROOTFS_SRC" && find . -type f -printf '%P\n' | sort)"
    fi
    AURA_ACCOUNTS="$AURA_ACCOUNTS" AURA_USER_SUBDIRS="$AURA_USER_SUBDIRS" \
    AURA_DESKTOP_APPS="$AURA_DESKTOP_APPS" AURA_APP_RUN_ROOT="$APP_RUN_ROOT" \
    ROOTFS_ITEMS="$ROOTFS_ITEMS" \
    python3 - "$ROOTFS_PACK" "$REPO_ROOT/内核源码" "$ROOTFS_SRC" "$EXTRA_ASSET_ROOT" "$DEB_SRC" "$ISO_DIR/run" << 'RPEOF'
import sys, os, re, glob

out, kdir, src, extra, debsrc, res_root = sys.argv[1:7]
items = os.environ.get('ROOTFS_ITEMS', '').split()
accounts = os.environ.get('AURA_ACCOUNTS', 'root|管理员').split()
subdirs = os.environ.get('AURA_USER_SUBDIRS', 'zm wd xz tp sp yy').split()

files = []      # (相对路径, 字节)
dirs = []       # 相对路径(空目录)

def add_dir(p):
    p = p.strip('/')
    if p and p not in dirs:
        dirs.append(p)

def add_file(p, b):
    files.append((p.strip('/'), b))

# --- 1) 账户树: usr/<账户>/<标准子目录>/ (空目录如实表达) ---
add_dir('usr')
for acct in accounts:
    name = acct.split('|')[0].strip()
    if not name:
        continue
    add_dir('usr/%s' % name)
    for sub in subdirs:
        add_dir('usr/%s/%s' % (name, sub))

# --- 1b) 预装应用桌面快捷方式 ---
#   桌面只显示 usr/<账户>/<桌面目录>/ 下的 .desktop 文件，正文 target= 指向真实包。
#   有图标的系统应用都生成桌面图标；即使对应 .aua 还没构建（如浏览器/照片/绘图/
#   软件商店），也保留图标占位，桌面点击时如实提示尚未安装。
dapps = os.environ.get('AURA_DESKTOP_APPS', '').split()
dapp_root = os.environ.get('AURA_APP_RUN_ROOT', res_root)
if accounts and dapps:
    dacct = accounts[0].split('|')[0].strip()
    dzm = subdirs[0] if subdirs else 'zm'
    for app in dapps:
        pkg_dir = app
        if app == '终端' and not os.path.isfile(os.path.join(res_root, app, app + '.aua')):
            pkg_dir = 'Aura终端tty'
        body = ('name=%s\ntarget=/run/%s/%s.aua\n' % (app, pkg_dir, pkg_dir)).encode('utf-8')
        add_file('usr/%s/%s/%s.desktop' % (dacct, dzm, app), body)

# --- 2) 系统目录骨架 + 真实模块字节(名字取自构建期清单, 内容取真实 .o) ---
for d in ('auraos', 'auraos/aurakl', 'auraos/aurakl/内核组件',
          'auraos/驱动', 'auraos/系统配置',
          'run', 'boot', 'etc'):
    add_dir(d)

manifest = os.path.join(kdir, 'build', 'fs_manifest.h')
groups = [('fs_core_names', 'auraos/aurakl'),
          ('fs_support_names', 'auraos/aurakl/内核组件'),
          ('fs_driver_names', 'auraos/驱动'),
          ('fs_config_names', 'auraos/系统配置')]
names = {k: [] for k, _ in groups}
if os.path.isfile(manifest):
    txt = open(manifest, encoding='utf-8').read()
    for key, _ in groups:
        m = re.search(r'%s\[[^\]]*\]\s*=\s*\{(.*?)\};' % key, txt, re.S)
        if m:
            names[key] = re.findall(r'"([^"]*)"', m.group(1))

obj_index = {}
for root, _, fs in os.walk(os.path.join(kdir, 'build')):
    for f in fs:
        if f.endswith('.o'):
            obj_index.setdefault(f[:-2], os.path.join(root, f))

mod_missing = []
for key, dest in groups:
    for name in names.get(key, []):
        p = obj_index.get(name)
        if not p:
            mod_missing.append(name)
            continue
        add_file('%s/%s.bin' % (dest, name), open(p, 'rb').read())

# --- 3) /etc: 账户与标准路径(内核只读这两份数据, 不认识账户名) ---
pw = []
for acct in accounts:
    parts = acct.split('|')
    name = parts[0].strip()
    if not name:
        continue
    disp = parts[1].strip() if len(parts) > 1 else name
    pw.append('%s|/usr/%s|%s' % (name, name, disp))
add_file('etc/passwd', ('\n'.join(pw) + '\n').encode('utf-8'))

paths = [
    'system=/auraos',
    'apps=/run',
    'users=/usr',
    'commands=/run/命令',
    'software=/run/软件',
    'desktop=%s' % (subdirs[0] if len(subdirs) > 0 else 'ZM'),
    'documents=%s' % (subdirs[1] if len(subdirs) > 1 else 'WD'),
    'downloads=%s' % (subdirs[2] if len(subdirs) > 2 else 'XZ'),
]
add_file('etc/paths', ('\n'.join(paths) + '\n').encode('utf-8'))

# --- 4) 预置 deb -> 默认账户的文档目录(不再作为独立模块走 basename) ---
default_user = accounts[0].split('|')[0].strip() if accounts else ''
doc = subdirs[1] if len(subdirs) > 1 else 'WD'
if default_user and os.path.isdir(debsrc):
    for d in sorted(glob.glob(os.path.join(debsrc, '*.deb'))):
        add_file('usr/%s/%s/%s' % (default_user, doc, os.path.basename(d)),
                 open(d, 'rb').read())

# --- 5) 动态链接链与额外素材(原有 ROOTFS_ITEMS 语义保留) ---
missing = []
for rel in items:
    full = os.path.join(src, rel)
    if not os.path.isfile(full):
        full = os.path.join(extra, rel)
    if not os.path.isfile(full):
        missing.append(rel)
        continue
    add_file(rel, open(full, 'rb').read())

# --- 5b) 桌面资源(按桌面分目录, 保留源码子目录): 随 rootfs.pack 单模块进 VFS ---
def _自然序(名):
    # 壁纸1.png..壁纸20.png 按数字排序，保证 VFS 列举顺序与源码目录一致
    return [int(t) if t.isdigit() else t for t in re.split(r'(\d+)', 名)]

if os.path.isdir(res_root):
    for desk in ('Aura桌面2.0', 'Material桌面'):
        d = os.path.join(res_root, desk, 'Aura桌面资源')
        if not os.path.isdir(d):
            continue
        for root, _dirs, fs in os.walk(d):
            rel = os.path.relpath(root, res_root).replace(os.sep, '/')
            add_dir('run/' + rel)
            for fn in sorted(fs, key=_自然序):
                fp = os.path.join(root, fn)
                add_file('run/%s/%s' % (rel, fn), open(fp, 'rb').read())

# --- 5c) 应用自带资源(run/<应用>/图标/**): 每个软件的资源都在自己的目录里 ---
if os.path.isdir(res_root):
    for 应用目录 in sorted(os.listdir(res_root)):
        d = os.path.join(res_root, 应用目录, '图标')
        if not os.path.isdir(d):
            continue
        for root, _dirs, fs in os.walk(d):
            rel = os.path.relpath(root, res_root).replace(os.sep, '/')
            add_dir('run/' + rel)
            for fn in sorted(fs, key=_自然序):
                add_file('run/%s/%s' % (rel, fn), open(os.path.join(root, fn), 'rb').read())

# --- 6) 写包: HDPK1 + 目录行("路径/ 0") + 文件行("路径 长度") + 空行 + 数据 ---
lines, data = [], b''
for d in dirs:
    lines.append(('%s/ 0' % d).encode())
for rel, b in files:
    lines.append(('%s %d' % (rel, len(b))).encode())
    data += b
with open(out, 'wb') as fh:
    fh.write(b'HDPK1\n')
    fh.write(b'\n'.join(lines))
    fh.write(b'\n\n')
    fh.write(data)
print('  rootfs.pack: %d 目录 + %d 文件, %d 字节' % (len(dirs), len(files), len(data)))
if mod_missing:
    sys.stderr.write('!! 缺少模块构建产物(未进树): %s\n' % ', '.join(mod_missing))
if missing:
    sys.stderr.write('!! 根文件系统条目缺失: %s\n' % ', '.join(missing))
if mod_missing or missing:
    sys.exit(2)
RPEOF
    MODULE_LINES="${MODULE_LINES}    module_path: odd(1:):/rootfs/rootfs.pack"$'\n'
    MODULE_LINES="${MODULE_LINES}    module_string: rootfs/rootfs.pack"$'\n'
else
    echo "  (跳过 rootfs.pack: ROOTFS=$ROOTFS 源目录=$ROOTFS_SRC)"
fi

# ---------- 6z. 桌面页面素材: run/Aura桌面图标/*.png ----------
#   Aura桌面.html 用【文档相对路径】引用图标(src="Aura桌面图标/此电脑.png")。
#   浏览器语义下这些路径相对文档所在目录, 即 ISO 的 run/ —— 所以素材就按原样
#   放在 Aura桌面.html 旁边, 逐文件作为 GRUB module2 传入; 内核只做"模块 → VFS 文件"
#   的通用搬运(不按后缀过滤、不认识任何具体目录名), 由宿主按文档目录解析相对路径。
#   ASSETS=0 可关闭(只打页面本身)。
if [ "$DT_ASSETS" = 1 ] && [ -d "$EXTRA_ASSET_ROOT/Aura桌面图标" ]; then
    ICON_DIR="$ISO_DIR/${SW_DIR_NAME}/Aura桌面图标"
    mkdir -p "$ICON_DIR"
    _icon_n=0
    for _ai in "$EXTRA_ASSET_ROOT/Aura桌面图标"/*.png; do
        [ -f "$_ai" ] || continue
        _bn="$(basename "$_ai")"
        cp -f "$_ai" "$ICON_DIR/$_bn"
        MODULE_LINES="${MODULE_LINES}    module_path: odd(1:):/${SW_DIR_NAME}/Aura桌面图标/${_bn}"$'\n'
        MODULE_LINES="${MODULE_LINES}    module_string: ${SW_DIR_NAME}/Aura桌面图标/${_bn}"$'\n'
        _icon_n=$((_icon_n + 1))
    done
    echo "  桌面素材: ${_icon_n} 张图标 → ${SW_DIR_NAME}/Aura桌面图标/"
fi

# ---------- 6z3. 桌面壁纸: run/Aura壁纸/*.png ----------
#   桌面本体用 CSS 引用 url("Aura壁纸/壁纸N.png")（控制中心可切换 4 张）。
#   与图标同理走 run/ 相对路径；缺失时 #wall 退回多层渐变底，不会黑屏。
if [ "$DT_ASSETS" = 1 ] && [ -d "$EXTRA_ASSET_ROOT/Aura壁纸" ]; then
    WP_DIR="$ISO_DIR/${SW_DIR_NAME}/Aura壁纸"
    mkdir -p "$WP_DIR"
    _wp_n=0
    for _wi in "$EXTRA_ASSET_ROOT/Aura壁纸"/*.png; do
        [ -f "$_wi" ] || continue
        _bn="$(basename "$_wi")"
        cp -f "$_wi" "$WP_DIR/$_bn"
        MODULE_LINES="${MODULE_LINES}    module_path: odd(1:):/${SW_DIR_NAME}/Aura壁纸/${_bn}"$'\n'
        MODULE_LINES="${MODULE_LINES}    module_string: ${SW_DIR_NAME}/Aura壁纸/${_bn}"$'\n'
        _wp_n=$((_wp_n + 1))
    done
    echo "  桌面壁纸: ${_wp_n} 张 → ${SW_DIR_NAME}/Aura壁纸/"
fi

# ---------- 6z2. 桌面应用: run/软件/*.html ----------
#   桌面启动时用 FS.list 扫描该目录, 目录里每个 .html 自动多出一个桌面图标;
#   点击 → location.assign("软件/名字.html") → 转发器把当前视图换成该页面。
if [ "$DT_ASSETS" = 1 ] && [ -d "$EXTRA_ASSET_ROOT/软件" ]; then
    APPDIR="$ISO_DIR/${SW_DIR_NAME}/软件"
    mkdir -p "$APPDIR"
    _app_n=0
    for _ah in "$EXTRA_ASSET_ROOT/软件"/*.html; do
        [ -f "$_ah" ] || continue
        _bn="$(basename "$_ah")"
        cp -f "$_ah" "$APPDIR/$_bn"
        MODULE_LINES="${MODULE_LINES}    module_path: odd(1:):/${SW_DIR_NAME}/软件/${_bn}"$'\n'
        MODULE_LINES="${MODULE_LINES}    module_string: ${SW_DIR_NAME}/软件/${_bn}"$'\n'
        _app_n=$((_app_n + 1))
    done
    echo "  桌面应用: ${_app_n} 个页面 → ${SW_DIR_NAME}/软件/"
fi

# ---------- 7. 本地 deb 包 -> ISO usr/<默认账户>/<文档>/ ----------
# 2026-11-02: deb 已随 rootfs.pack 进 VFS(条目路径就是 usr/<账户>/<文档>/<deb>),
#   不再作为独立 GRUB 模块 —— 旧做法会被 basename 处理成 /run/<deb>, 路径错误。
#   这里仅保留 ISO 内的实体副本, 便于光盘检查; VFS 内容以 rootfs.pack 为准。
# 【2026-11-06】测试 deb(aura-hello) 无实际用途，默认不再进 ISO；
#   需要时 DEB_ASSETS=1。
DEB_ASSETS="${DEB_ASSETS:-0}"
DEBSRC="$REPO_ROOT/用户源码/deb包"
_ACCT0="${AURA_ACCOUNTS%%|*}"
_DOC0="$(echo "$AURA_USER_SUBDIRS" | awk '{print $2}')"
ISODEB="$ISO_DIR/usr/${_ACCT0}/${_DOC0:-WD}"
if [ "$DEB_ASSETS" = 1 ] && [ -d "$DEBSRC" ]; then
    ndeb=0
    for d in "$DEBSRC"/*.deb; do
        [ -e "$d" ] || continue
        bn="$(basename "$d")"
        mkdir -p "$ISODEB"
        cp -f "$d" "$ISODEB/"
        echo "  预置本地 deb: $bn ($(stat -c%s "$d") 字节) -> ISO usr/${_ACCT0}/${_DOC0:-WD}/"
        ndeb=$((ndeb+1))
    done
    [ "$ndeb" -gt 0 ] || echo "  (deb包/ 下没有 .deb 文件)"
else
    echo "  (跳过: 无 $DEBSRC 目录)"
fi

# ---------- GRUB 菜单外观：壁纸 ----------
# GRUB 图形菜单支持 PNG/JPEG 等壁纸。这里复用桌面的"夜空"壁纸,
# 让引导界面与进入系统后是同一套视觉。找不到文件就退化成纯色主题。
# 【壁纸 2026-11-05】按用户要求换回 壁纸2.png（1920×1080 / 1.6MB）。
#   （历史备注：limine 时期 2560×1440 壁纸在 UEFI 下会耗尽固件堆导致读内核 #PF，
#   故选用更小的壁纸2。）
# 壁纸取"内核源码/主题/"目录（引导界面素材目录），找不到再回退桌面壁纸。
#   GRUB 主题文件（theme.txt / background.png / select_*.png）由下面 python 段
#   生成到 boot/grub/themes/auraos/；此处只定位源图。
# 排查开关: NO_WALLPAPER=1 bash 脚本工具/内核脚本/build_iso.sh —— 纯色背景。
WALLPAPER_SRC=""
for _wp in "$REPO_ROOT/内核源码/主题/壁纸2.png" \
            "$REPO_ROOT/内核源码/主题/壁纸.png" \
            "$AS_SRC_ROOT/dt/Aura桌面/Aura壁纸/壁纸2.png"; do
    if [ -f "$_wp" ]; then WALLPAPER_SRC="$_wp"; break; fi
done
if [ "${NO_WALLPAPER:-0}" = "1" ]; then
    WALLPAPER_SRC=""
    echo "  (NO_WALLPAPER=1: 不启用启动壁纸)"
fi
if [ -n "$WALLPAPER_SRC" ]; then
    echo "  启动菜单壁纸: $WALLPAPER_SRC ($(stat -c%s "$WALLPAPER_SRC") 字节)"
fi
export WALLPAPER_SRC

# 用 python3 生成 boot/grub/grub.cfg (标准 multiboot2 菜单)。
# MODULE_LINES 仍是"module_path/module_string"两行一组, 这里只取 module_string
#   作为模块的 VFS 路径, 再用 GRUB 的 module2 挂载:
#     module2 /<路径> <路径>
#   第二个参数即 MB2 module tag 的字符串, 与内核 install_iso_apps 的约定一致。
# K62d 仍适用: 中文模块名不能经环境变量传递, 一律走临时文件按字节读取。
MODULE_FILE="$(mktemp)"
printf '%s' "$MODULE_LINES" > "$MODULE_FILE"
export MODULE_FILE
python3 - "$ISO_DIR/boot/grub/grub.cfg" << 'PYEOF'
import os, sys, time
mf = os.environ.get('MODULE_FILE', '')
mods = []
if mf:
    try:
        with open(mf, 'rb') as _f:
            for _line in _f:
                _line = _line.strip()
                if _line.startswith(b'module_string:'):
                    mods.append(_line.split(b':', 1)[1].strip())
    except OSError:
        mods = []
# CMDLINE_EXTRA: 追加内核命令行(诊断用, 如 noterm=1 / r3diag=1)
_extra = ''
if os.environ.get('CMDLINE_EXTRA'):
    _extra = ' ' + os.environ['CMDLINE_EXTRA']
# 【内核契约】cmdline 只描述通用事实, 不含任何业务概念:
#   init=<模块路径>  要加载并循环重启的用户态模块
#   headless=1       无窗口环境(BSP 主线同步运行), 缺省则作为调度任务
#   poweroff=1       内核执行关机(ACPI)
# 【菜单默认项】始终默认进入终端tty（第 0 项），在命令行输入 `gui -1` 启动默认桌面、
#   `gui -2` 启动 Material 桌面；GRUB 里的桌面项仅作直通快捷入口。
#   标题按 UTF-8 写入 grub.cfg，中文由 unicode.pf2 显示；英文说明写在菜单项上方注释。
_has_desktop = os.environ.get('HAS_DESKTOP') == '1'
# 【ring3 兼容参数】所有 .aua 已固定进入 CPL3；ring3=1 / ring3path= 仅作为兼容参数
#   保留在终端菜单命令行中，不再决定特权级。
_r3 = ' ring3=1 ring3path=Aura终端tty'
if os.environ.get('CONSOLE_ONLY') == '1' or not _has_desktop:
    entries = [
        ('AuraOS  终端tty [dynmap]', 'mouse=1 init=run/Aura终端tty/Aura终端tty.aua headless=1 bootlog=1 dynmap=1' + _r3 + _extra,
         'Text terminal  -  dynmap (default)'),
        # 灰度项：不带 headless=1 → 内核走 sched_add_task(1003) 的任务化链路，
        # tty 由 TCB 承载、可被调度器抢占；同步宿主项保留作回归基线/回退。
        ('AuraOS  终端tty [task]', 'mouse=1 init=run/Aura终端tty/Aura终端tty.aua bootlog=1' + _extra,
         'Text terminal  -  TCB task, ring0 static map'),
        ('关机', 'mouse=1 poweroff=1' + _extra,
         'Shut down the machine (ACPI)'),
    ]
    _default = 0
else:
    # 【2026-11-13 菜单重排】用户态程序交给内核调度管理已打通(任务化 + ring3 隔离),
    #   命令行升为第一项: tty 作为 TCB 调度任务跑在 CPL3, 可被调度器抢占。
    #   桌面第二项; 原 Console [dynmap](headless 同步宿主)已移除(能力被任务化项覆盖)。
    # 【2026-11-18】BRIDGE-TEST/STRICT-SMOKE/KTEST 三个内核态自检菜单项已撤下,
    #   测试源文件同步移出内核构建(用户要求: 菜单不出现、内容不编进 ISO)。
    entries = [
        ('AuraOS  终端tty', 'mouse=1 init=run/Aura终端tty/Aura终端tty.aua bootlog=1 ring3=1 ring3path=Aura终端tty' + _extra,
         'Text terminal  -  type gui -1 / gui -2 to choose desktop'),
        ('AuraOS  桌面2.0', 'mouse=1 init=run/Aura桌面2.0/Aura桌面2.0.aua headless=1' + _extra,
         'Graphical desktop  -  Aura desktop 2.0 (gui -1)'),
    ]
    if os.environ.get('AURA_MATERIAL') == '1':
        entries.append(('AuraOS  Material桌面', 'mouse=1 init=run/Material桌面/Material桌面.aua headless=1' + _extra,
                        'Graphical desktop  -  Material prototype (gui -2)'))
    entries.append(('关机', 'mouse=1 poweroff=1' + _extra,
                    'Shut down the machine (ACPI)'))
    # 默认进命令行，用户输入 gui -1 / gui -2 后再启动选定的桌面与图形引擎。
    # 桌面直启走 run_user_app_sync(BSP 主线同步宿主)，仍带 headless=1。
    _default = 0

# 生成时间写进菜单注释：磁盘上常有多个旧 ISO，看清时间才能确认读到本次构建的配置。
stamp = time.strftime('%Y-%m-%d %H:%M:%S')
# SERIAL=1: GRUB 的菜单/日志同步输出到 COM1（串口是引导黑屏时唯一能穿透的通道）。
_serial = os.environ.get('SERIAL') == '1'

# ---------------- GRUB 主题（壁纸 + 选中项高亮条） ----------------
# 选中项用纯色半透明九宫格 PNG —— 手写 PNG（仅 zlib+struct，不依赖 PIL）。
grub_dir = os.path.dirname(os.path.abspath(sys.argv[1]))
theme_dir = os.path.join(grub_dir, 'themes', 'auraos')
os.makedirs(theme_dir, exist_ok=True)

import struct, zlib
def _png(path, w, h, rgba):
    row = bytes(rgba) * w
    raw = (b'\x00' + row) * h          # 每像素行: filter=0 + RGBA
    def _chunk(tag, data):
        return (struct.pack('>I', len(data)) + tag + data
                + struct.pack('>I', zlib.crc32(tag + data) & 0xffffffff))
    hdr = struct.pack('>IIBBBBB', w, h, 8, 6, 0, 0, 0)
    with open(path, 'wb') as f:
        f.write(b'\x89PNG\r\n\x1a\n')
        f.write(_chunk(b'IHDR', hdr))
        f.write(_chunk(b'IDAT', zlib.compress(raw, 9)))
        f.write(_chunk(b'IEND', b''))

_sel = (79, 195, 247, 70)          # AuraOS 主色 #4fc3f7，半透明
_png(os.path.join(theme_dir, 'select_c.png'),  8, 8, _sel)
_png(os.path.join(theme_dir, 'select_n.png'),  8, 2, _sel)
_png(os.path.join(theme_dir, 'select_s.png'),  8, 2, _sel)
_png(os.path.join(theme_dir, 'select_e.png'),  2, 8, _sel)
_png(os.path.join(theme_dir, 'select_w.png'),  2, 8, _sel)
_png(os.path.join(theme_dir, 'select_ne.png'), 2, 2, _sel)
_png(os.path.join(theme_dir, 'select_nw.png'), 2, 2, _sel)
_png(os.path.join(theme_dir, 'select_se.png'), 2, 2, _sel)
_png(os.path.join(theme_dir, 'select_sw.png'), 2, 2, _sel)

# 壁纸按字节拷贝（中文路径不经 shell，避免转义/编码问题）
_wp = os.environ.get('WALLPAPER_SRC', '')
_has_bg = False
if _wp and os.path.isfile(_wp):
    with open(_wp, 'rb') as _s:
        _blob = _s.read()
    with open(os.path.join(theme_dir, 'background.png'), 'wb') as _d:
        _d.write(_blob)
    _has_bg = True

# 顶部标题用的大号粗体字：grub-mkfont 从系统自带 DejaVu Sans Bold 生成 32px PF2。
# 生成失败(缺工具/缺字体)时自动退化为默认 16px 字体，不至于让主题加载失败。
import subprocess
_font_ok = False
for _ttf in ('/usr/share/fonts/truetype/dejavu/DejaVuSans-Bold.ttf',
             '/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf'):
    if os.path.isfile(_ttf):
        try:
            subprocess.check_call(['grub-mkfont', '-s', '32', '-b',
                                   '-n', 'AuraOS-Title',
                                   '-o', os.path.join(theme_dir, 'auraos-title.pf2'),
                                   _ttf],
                                  stdout=subprocess.DEVNULL,
                                  stderr=subprocess.DEVNULL)
            _font_ok = True
        except Exception:
            _font_ok = False
        break

# title-text 置空：否则 GRUB 会在顶部自己画一行 "GNU GRUB version 2.12"。
_theme = ['# AuraOS GRUB2 theme (generated ' + stamp + ')\n',
          'title-text: ""\n']
if _has_bg:
    _theme.append('desktop-image: "background.png"\n')
_theme += [
    'desktop-color: "#000000"\n',
    '\n',
    # ---- 顶部大标题 AuraOS-2.0（32px 粗体，字体由 grub-mkfont 生成） ----
    '+ label {\n',
    '    top = 2%\n',
]
if _font_ok:
    _theme.append('    font = "AuraOS-Title Bold 32"\n')
_theme += [
    '    left = 0\n',
    '    width = 100%\n',
    '    align = center\n',
    '    text = "AuraOS-2.0"\n',
    '    color = "#ffffff"\n',
    '}\n',
    '\n',
    '+ boot_menu {\n',
    '    left = 18%\n',
    '    top = 32%\n',
    '    width = 64%\n',
    '    height = 46%\n',
    # 【必须显式指定正文字体】GRUB 的"默认字体"是最后 loadfont 的那个：
    # 加载 32px 标题字体后，未指定 item_font 的菜单项会全部变成大粗字，
    # 撑破高亮条、与中文小字混排。这里固定回 unicode.pf2（含 CJK）。
    '    item_font = "GNU Unifont Regular 16"\n',
    '    item_height = 30\n',
    '    item_padding = 8\n',
    '    item_spacing = 8\n',
    '    item_color = "#c8d6e5"\n',
    '    selected_item_color = "#ffffff"\n',
    '    selected_item_pixmap_style = "select_*.png"\n',
    '}\n',
    '\n',
    # ---- 底部操作提示 ----
    '+ label {\n',
    '    top = 88%\n',
    '    left = 0\n',
    '    width = 100%\n',
    '    align = center\n',
    '    font = "GNU Unifont Regular 16"\n',
    '    text = "↑ ↓ 选择      Enter 启动      e 编辑      c 命令行"\n',
    '    color = "#8fa3b8"\n',
    '}\n',
]
with open(os.path.join(theme_dir, 'theme.txt'), 'w') as _f:
    _f.write(''.join(_theme))

lines = [
    b'# AuraOS GRUB2 config (generated ' + stamp.encode() + b')\n',
    b'set timeout=10\n',
    b'set default=' + str(_default).encode() + b'\n',
    b'set gfx_ok=0\n',
    (b'set gfxmode=1920x1080x32,1920x1080,1600x900,1366x768,1280x720,1024x768,800x600,auto\nset gfxpayload=keep\n'
     if os.environ.get('AURA_MATERIAL') == '1' else b'set gfxmode=1024x768x32,800x600x32,auto\n'),
    b'insmod all_video\n',
    b'insmod gfxterm\n',
    b'insmod png\n',
]
if _serial:
    # 【只输出、不加入输入终端】VirtualBox 的 uartmode=file 串口没有输入源,
    # GRUB 把串口当输入终端时读到的字节会被解释成方向键 —— 实测菜单高亮会在
    # 倒计时中途从 Desktop 跳到 Console, 于是"默认项"形同失效。
    lines += [b'serial --unit=0 --speed=115200\n']
# 图形菜单（gfxterm）+ 主题。字体缺失时保持固件控制台，不至于菜单全黑。
lines += [
    b'if loadfont $prefix/fonts/unicode.pf2 ; then\n',
    b'    set gfx_ok=1\n',
    b'    terminal_output gfxterm\n',
    b'fi\n',
]
if _serial:
    lines += [b'if [ "$gfx_ok" = "1" ] ; then\n',
              b'    terminal_output gfxterm serial\n',
              b'else\n',
              b'    terminal_output console serial\n',
              b'fi\n']
# 主题只在 gfxterm 可用时启用（console 模式下主题不生效也无害）
lines += [b'if [ "$gfx_ok" = "1" ] ; then\n',
          b'    loadfont $prefix/themes/auraos/auraos-title.pf2\n',
          b'    set theme=$prefix/themes/auraos/theme.txt\n',
          b'fi\n']
lines += [b'\n']

# 每个菜单项: multiboot2 内核 + cmdline, 随后 module2 逐个挂载模块。
# module2 的第二个参数 = MB2 module tag 字符串 = 内核眼里的 VFS 路径。
for title, cmd, note in entries:
    lines.append(b"\n# " + note.encode() + b"\n")
    lines.append(b"menuentry '" + title.encode() + b"' {\n")
    lines.append(b'    multiboot2 /boot/AuraOS-kernel.elf ' + cmd.encode() + b'\n')
    for _m in mods:
        lines.append(b'    module2 /' + _m + b' ' + _m + b'\n')
    lines.append(b'    boot\n')
    lines.append(b'}\n')

with open(sys.argv[1], 'wb') as f:
    f.write(b''.join(lines))
PYEOF
rm -f "$MODULE_FILE"

# ---------- 2. 从 fs_manifest.h 解析清单 ----------
# 用法: manifest_list "fs_core_names"
#   提取对应数组里的所有引号字符串, 逐行输出
manifest_list() {
    local key="$1"
    awk -v k="$key" '
        index($0, k"[") > 0 { in_block=1; next }
        in_block && index($0, "}") > 0 { in_block=0; next }
        in_block {
            line = $0
            gsub(/[", \t]/, "", line);
            if (length(line) > 0) print line;
        }
    ' "$MANIFEST"
}

# ---------- 4. run/ (终端模块与命令包) ----------
# 2026-10-31: 原 cm/ 与 as/ 合并为 run/，ISO 内也只保留一个程序目录。
CMD="$ISO_DIR/${SW_DIR_NAME}"
mkdir -p "$CMD"
# 4.1 应用自描述包统一在第 6 段拷入 run/<应用名>/<应用名>.aua（含终端模块），此处不重复拷贝。

# 4.2 K71: 独立命令包 run/命令/*.ml (通用惯例: 一命令一文件;
#     终端 execute_command 未命中内置命令时按名查找 run/命令/<name>.ml 执行)
CMD2="$ISO_DIR/${SW_DIR_NAME}/命令"
if [ ${#cmd_dir_aura_files[@]} -gt 0 ]; then
    mkdir -p "$CMD2"
    for hf in "${cmd_dir_aura_files[@]}"; do
        bn="$(basename "$hf")"
        cp "$hf" "$CMD2/$bn"
        echo "  嵌入命令包: $CMD2/$bn"
    done
else
    rmdir "$CMD2" 2>/dev/null || true
    rmdir "$ISO_DIR/${SW_DIR_NAME}/软件" 2>/dev/null || true
    echo "!! 警告: ${SW_DIR_NAME}/命令/ 下没有任何 .ml（请先运行 终端源码/build_cmds.sh）"
fi

# 4.3 全量 UTF-8 点阵字库 → run/aura系统服务/aura字库/（内核装载为 fbcon 扩展字库）
FONTDIR="$ISO_DIR/${SW_DIR_NAME}/${AURA_SVC_DIR_NAME}/${AURA_FONT_DIR_NAME}"
mkdir -p "$FONTDIR"
if [ -f "$FONT_SRC" ]; then
    cp -f "$FONT_SRC" "$FONTDIR/GNU_Unifont字库_18.0.01.hdf"
    echo "  嵌入全量字库: $FONTDIR/GNU_Unifont字库_18.0.01.hdf ($(stat -c%s "$FONT_SRC") 字节)"
fi
if [ -f "$AURA_FONT_SRC" ]; then
    cp -f "$AURA_FONT_SRC" "$FONTDIR/Aura字体.hdf"
    echo "  嵌入 Aura 覆盖字库: $FONTDIR/Aura字体.hdf ($(stat -c%s "$AURA_FONT_SRC") 字节)"
fi
if [ -f "$EMOJI_FONT_SRC" ]; then
    cp -f "$EMOJI_FONT_SRC" "$FONTDIR/Aura表情.hdf"
    echo "  嵌入 Aura 表情字库: $FONTDIR/Aura表情.hdf ($(stat -c%s "$EMOJI_FONT_SRC") 字节)"
fi

# ---------- 6. run/ (应用软件 .aua 真实包) ----------
#     [瘦身] 纯命令行版(CONSOLE_ONLY=1)不打包 桌面应用——ISO 只含内核 + 终端模块。
SW="$ISO_DIR/${SW_DIR_NAME}"
mkdir -p "$SW"
# 6.0 应用自描述包: 每个应用拷入 ISO 的 run/<应用名>/<应用名>.aua
#     (内核走 run_user_app("run/Aura桌面2.0/Aura桌面2.0.aua") 或命令行 gui -1/-2 按路径加载)。
#     K44: 内核经 multiboot2 module 把 .aua 注册进 VFS 的对应子目录。
#     【关键】中文名 .aua 在 WSL/PowerShell 中文 locale 下经 cp 易乱码 → 先用英文名
#     中转拷到临时目录, 再拷入 ISO, 彻底绕开中文名传输损坏问题。
#     (STAGE_DIR/AURA_RENAME/aura_files 已在上方 6x 段收集)
if [ ${#aura_files[@]} -gt 0 ]; then
    for hf in "${aura_files[@]}"; do
        bn="$(basename "$hf")"
        _rel="${hf#$APP_RUN_ROOT/}"
        if [ "$_rel" != "$hf" ]; then
            sub="$(dirname "$_rel")"
        else
            sub="$(basename "$(dirname "$hf")")"
        fi
        # 英文名中转 (未登记的英文名包保持原名)
        stage_name="${AURA_RENAME[$bn]:-$bn}"
        mkdir -p "$SW/$sub"
        cp "$hf" "$STAGE_DIR/$stage_name"
        # 用原名拷入 ISO (内核按原中文名加载)
        cp "$STAGE_DIR/$stage_name" "$SW/$sub/$bn"
        echo "  嵌入应用包: $SW/$sub/$bn (中转: $stage_name)"
    done
# HTML 桌面外壳源文件: 拷入 ISO run/(内核注册为 VFS 普通文件, 桌面.aua 运行时读取)
if [ "$DT_ASSETS" = 1 ] && [ -f "$AS_SRC_ROOT/dt/Aura桌面/Aura桌面.html" ]; then
    cp -f "$AS_SRC_ROOT/dt/Aura桌面/Aura桌面.html" "$SW/Aura桌面.html"
    echo "  嵌入桌面外壳: $SW/Aura桌面.html"
fi
elif [ "$CONSOLE_ONLY" != 1 ]; then
    echo "!! 警告: ${SW_DIR_NAME}/ 下没有任何 .aua 包（请先 make -C 用户源码 生成）"
fi

# ---------- 7. 用户/ (账户 + 标准子目录) ----------
USR="$ISO_DIR/${USER_DIR_NAME}"
mkdir -p "$USR"
# 2026-11-02: 与 rootfs.pack 同一份数据源(AURA_ACCOUNTS / AURA_USER_SUBDIRS),
# 不再在脚本里抄一遍账户名与子目录名 —— 改名只需改上面两个变量。
for _spec in $AURA_ACCOUNTS; do
    _acc="${_spec%%|*}"
    [ -n "$_acc" ] || continue
    adir="$USR/$_acc"
    for _sub in $AURA_USER_SUBDIRS; do
        mkdir -p "$adir/$_sub"
    done
done

# ---------- 7b. 本地 deb 包 → 用户态文件目录 ----------
# 为什么需要这一步：网络接收侧尚未打通，无法在线下载 deb。把 deb 作为
#   【本地包】预置进用户目录（/usr/root/wd = 管理员"我的文档"），
#   这样可以在不依赖网络的前提下验证 "deb 装载 → 解包 → 安装 → 运行" 全链路。
#   来源固定为仓库内 用户源码/deb包/，避免产物被清理后丢失。
#   【已上移到 grub.cfg 生成之前】—— 模块行必须参与配置生成，
#   放在这里（生成之后）会无效。此处保留说明以免后人再放错位置。

echo "=== 目录树已生成, 结构如下 ==="
( cd "$ISO_DIR" && find . -type d | sort | sed 's|[^/]*/|  |g' )

# ---------- 8. 打包 ISO (GRUB2 + grub-mkrescue) ----------
#   grub-mkrescue 直接吃"目录树 + boot/grub/grub.cfg":
#     · i386-pc  (BIOS/El Torito no-emul) 与 x86_64-efi (UEFI) 一次生成;
#     · 不再需要任何预编译引导器镜像 (原 limine 时期的 limine-uefi-cd.bin / BOOTX64.EFI 已删除);
#     · grub-mkrescue 会自行调用 xorriso, 参数经 "--" 透传给 xorriso。
echo "  使用引导器: $GRUB_MKRESCUE ($("$GRUB_MKRESCUE" --version 2>/dev/null | head -1))"
rm -f "$ISO"
"$GRUB_MKRESCUE" \
    --compress=xz \
    -o "$ISO" \
    "$ISO_DIR" \
    -- -volid "AuraOS" 2>&1 | tail -5

echo "=== ISO 镜像生成完成: $ISO ==="
ls -lh "$ISO"
