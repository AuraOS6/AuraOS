#!/usr/bin/env bash
# ============================================================================
# pack_installer.sh — AuraOS .aua 安装包（归档型）封包脚本
# ----------------------------------------------------------------------------
# 与应用执行包（AURA 头 + 单个 ELF）不同，安装包用独立的 AURP 头，
# 主体是类似压缩包的目录归档：安装时整目录解压到 /run/<包名>/，
# 目录里可以放应用 .aua、图标、资源、配置等任意多个文件/子目录。
#
# 头部(12B) = 魔数 "AURP" | ver(u8) | meta_len(u32 LE) | reserved(3B)
# 元数据     = key=value;... (UTF-8，键与应用包一致：name/display/version/...)
# 归档体     = u32 LE 文件数
#              ×N: u16 LE 路径长 | 路径(UTF-8, '/' 分隔相对路径)
#                  u32 LE 数据长 | 数据
# 图标块     = 可选，文件尾 BGRA 原始像素（宽×高×4），元数据里写 icon=宽,高；
#              安装器按文件数解完归档体即止，尾部图标对解压无影响。
#
# 用法: ./pack_installer.sh <负载目录> <输出.aua> "<元数据文本>" [图标.png|.bgra]
# ============================================================================
set -e

if [ $# -lt 3 ]; then
    echo "用法: $0 <负载目录> <输出.aua> \"<元数据文本>\" [图标.png|.bgra]" >&2
    exit 1
fi

SRC_DIR="$1"
OUT_AURA="$2"
META="$3"
ICON_PNG="${4:-}"
ICON_SIZE="${AURA_ICON_SIZE:-96}"

if [ ! -d "$SRC_DIR" ]; then
    echo "错误: 负载目录不存在: $SRC_DIR" >&2
    exit 1
fi

python3 - "$SRC_DIR" "$OUT_AURA" "$META" "$ICON_PNG" "$ICON_SIZE" <<'PYEOF'
import os, sys, struct, re

src, outp, meta, icon_png, icon_size = sys.argv[1], sys.argv[2], sys.argv[3], sys.argv[4], int(sys.argv[5])

blob = b''
if icon_png:
    sz = icon_size
    if sz <= 0 or sz > 256:
        raise SystemExit("AURA_ICON_SIZE 必须在 1..256")
    if icon_png.endswith('.bgra'):
        blob = open(icon_png, 'rb').read()
        if len(blob) != sz * sz * 4:
            raise SystemExit("图标文件长度不是 %d*%d*4: %s" % (sz, sz, icon_png))
    else:
        try:
            from PIL import Image
        except ImportError:
            raise SystemExit("缺少 Pillow（直接传 .png 需要）：py -3 -m pip install pillow")
        img = Image.open(icon_png).convert('RGBA').resize((sz, sz), Image.LANCZOS)
        px = img.tobytes()
        out = bytearray(sz * sz * 4)
        for i in range(sz * sz):
            out[i * 4 + 0] = px[i * 4 + 2]
            out[i * 4 + 1] = px[i * 4 + 1]
            out[i * 4 + 2] = px[i * 4 + 0]
            out[i * 4 + 3] = px[i * 4 + 3]
        blob = bytes(out)
    meta = re.sub(r'(?:^|[;\n])\s*icon\s*=[^;\n]*', '', meta)
    meta = meta.strip(';\n ')
    meta = (meta + ';' if meta else '') + 'icon=%d,%d' % (sz, sz)

meta_b = meta.encode('utf-8')

entries = []
for root, dirs, files in os.walk(src):
    dirs.sort()
    for fn in sorted(files):
        full = os.path.join(root, fn)
        rel = os.path.relpath(full, src).replace(os.sep, '/')
        if not rel or rel.startswith('/') or '\\' in rel or any(p == '..' for p in rel.split('/')):
            raise SystemExit("非法归档路径: %s" % rel)
        with open(full, 'rb') as f:
            entries.append((rel, f.read()))

if not entries:
    raise SystemExit("负载目录为空: %s" % src)

out_dir = os.path.dirname(outp)
if out_dir:
    os.makedirs(out_dir, exist_ok=True)

with open(outp, 'wb') as f:
    f.write(b'AURP')
    f.write(struct.pack('<B', 1))
    f.write(struct.pack('<I', len(meta_b)))
    f.write(b'\x00\x00\x00')
    f.write(meta_b)
    f.write(struct.pack('<I', len(entries)))
    for rel, data in entries:
        pb = rel.encode('utf-8')
        if len(pb) > 0xFFFF:
            raise SystemExit("路径过长: %s" % rel)
        f.write(struct.pack('<H', len(pb)))
        f.write(pb)
        f.write(struct.pack('<I', len(data)))
        f.write(data)
    if blob:
        f.write(blob)

print("[pack_installer] %s -> %s (%d 个文件, meta_len=%d, icon=%d, total=%d)" % (
    src, outp, len(entries), len(meta_b), len(blob), os.path.getsize(outp)))
PYEOF
