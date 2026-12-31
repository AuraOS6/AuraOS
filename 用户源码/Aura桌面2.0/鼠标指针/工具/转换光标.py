#!/usr/bin/env python3
"""把 简约概念光标 (.cur/.ani) 转成 Aura 桌面可嵌入的光标皮肤数据。

输入： 简约概念光标/{dark,light}/*.cur|*.ani
输出： 光标皮肤/{暗色,亮色}/<role>.bin  （行优先 RGBA8 字节，动画为多帧顺序拼接）
      光标皮肤数据.rs                      （include_bytes! + 位图皮肤静态表）
      预览.png                             （4 倍放大检查图）

用法： python3 转换光标.py [--preview]
"""
import os
import struct
import sys
import zlib

HERE = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.dirname(HERE)
SRC = os.path.join(ROOT, "简约概念光标")
OUT = os.path.join(ROOT, "光标皮肤")
RS = os.path.join(ROOT, "光标皮肤数据.rs")

# 输出顺序与引擎 `光标形状` 的静态下标一致。
ROLES = [
    ("箭头", "arrow"),
    ("链接", "link"),
    ("文本", "beam"),
    ("移动", "move"),
    ("水平缩放", "horz"),
    ("垂直缩放", "vert"),
    ("对角线缩放", "dgnl"),
    ("副对角线缩放", "dgnr"),
    ("精确", "precision"),
    ("不可用", "unavailable"),
    ("帮助", "help"),
    ("画笔", "pen"),
    ("账户", "person"),
    ("固定", "pin"),
    ("向上", "up"),
]
ANIMS = [("等待", "wait"), ("工作中", "working")]
THEMES = [("暗色", "dark"), ("亮色", "light")]


def decode_icon(data, off=0):
    """解析一个 ICONDIR(含 CUR) 的首个 32bpp 图标，返回 (w, h, hx, hy, rgba_bytes)。"""
    _reserved, typ, count = struct.unpack_from("<HHH", data, off)
    assert typ == 2 and count >= 1, "不是 CUR"
    w, h, _cc, _res, hx, hy, _size, boff = struct.unpack_from("<BBBBHHII", data, off + 6)
    w = w or 256
    h = h or 256
    boff += off
    hs = struct.unpack_from("<I", data, boff)[0]
    bw = struct.unpack_from("<i", data, boff + 4)[0]
    bh = struct.unpack_from("<i", data, boff + 8)[0]
    bpp = struct.unpack_from("<H", data, boff + 14)[0]
    assert bpp == 32, f"只支持 32bpp，实际 {bpp}"
    realh = abs(bh) // 2
    px = data[boff + hs : boff + hs + bw * realh * 4]
    out = bytearray(bw * realh * 4)
    for y in range(realh):
        row = px[y * bw * 4 : (y + 1) * bw * 4]
        dy = (realh - 1 - y) if bh > 0 else y
        for x in range(bw):
            b, g, r, a = row[x * 4 : x * 4 + 4]
            o = (dy * bw + x) * 4
            out[o : o + 4] = bytes((r, g, b, a))
    return bw, realh, hx, hy, bytes(out)


def decode_cur(path):
    return decode_icon(open(path, "rb").read())


def parse_ani(path):
    """返回 (w,h,hx,hy,step_ms,steps,frames[bytes])。"""
    d = open(path, "rb").read()
    assert d[:4] == b"RIFF" and d[8:12] == b"ACON", "不是 ANI"
    pos = 12
    anih = None
    seq = None
    frames = []
    while pos + 8 <= len(d):
        cid = d[pos : pos + 4]
        sz = struct.unpack_from("<I", d, pos + 4)[0]
        payload = d[pos + 8 : pos + 8 + sz]
        if cid == b"anih":
            anih = struct.unpack_from("<9I", payload, 0)
        elif cid == b"seq ":
            seq = list(struct.unpack_from(f"<{sz // 4}I", payload, 0))
        elif cid == b"LIST" and payload[:4] == b"fram":
            p = 4
            while p + 8 <= len(payload):
                sid = payload[p : p + 4]
                ssz = struct.unpack_from("<I", payload, p + 4)[0]
                if sid == b"icon":
                    frames.append(decode_icon(payload[p + 8 : p + 8 + ssz]))
                p += 8 + ssz + (ssz & 1)
        pos += 8 + sz + (sz & 1)
    assert anih is not None and frames, "ANI 缺少 anih 或帧"
    _cb, nframes, nsteps, _w, _h, _bpp, _planes, rate_jiffies, _flags = anih
    assert len(frames) == nframes
    fs = frames[0]
    for f in frames:
        assert (f[0], f[1], f[2], f[3]) == (fs[0], fs[1], fs[2], fs[3])
        assert len(f[4]) == len(fs[4])
    steps = seq if seq else list(range(nframes))
    assert len(steps) == nsteps and all(i < nframes for i in steps)
    step_ms = max(1, round(rate_jiffies * 1000 / 60))
    w, h, hx, hy, _ = fs
    blob = b"".join(f[4] for f in frames)
    return w, h, hx, hy, step_ms, steps, blob, nframes


def write_png(path, w, h, rows):
    raw = b"".join(b"\x00" + bytes(c for p in r for c in p[:3]) for r in rows)

    def chunk(t, data):
        return (
            struct.pack(">I", len(data))
            + t
            + data
            + struct.pack(">I", zlib.crc32(t + data) & 0xFFFFFFFF)
        )

    png = (
        b"\x89PNG\r\n\x1a\n"
        + chunk(b"IHDR", struct.pack(">IIBBBBB", w, h, 8, 2, 0, 0, 0))
        + chunk(b"IDAT", zlib.compress(raw))
        + chunk(b"IEND", b"")
    )
    open(path, "wb").write(png)


def make_preview():
    scale = 4
    cell = 32 * scale
    pad = 10
    cols = len(ROLES)
    rows_n = 4
    W = cols * (cell + pad) + pad
    H = rows_n * (cell + pad) + pad
    buf = [[(72, 74, 80)] * W for _ in range(H)]

    def stamp(rgba, ox, oy):
        for y in range(32):
            for x in range(32):
                o = (y * 32 + x) * 4
                r, g, b, a = rgba[o], rgba[o + 1], rgba[o + 2], rgba[o + 3]
                if a == 0:
                    continue
                for sy in range(scale):
                    for sx in range(scale):
                        br, bg, bb = buf[oy + y * scale + sy][ox + x * scale + sx]
                        nr = (r * a + br * (255 - a)) // 255
                        ng = (g * a + bg * (255 - a)) // 255
                        nb = (b * a + bb * (255 - a)) // 255
                        buf[oy + y * scale + sy][ox + x * scale + sx] = (nr, ng, nb)

    for ti, (_tn, theme) in enumerate(THEMES):
        for ri, (_rn, role) in enumerate(ROLES):
            w, h, hx, hy, rgba = decode_cur(os.path.join(SRC, theme, role + ".cur"))
            x = pad + ri * (cell + pad)
            y = pad + ti * (cell + pad)
            stamp(rgba, x, y)
        for ai, (_an, anim) in enumerate(ANIMS):
            w, h, hx, hy, step_ms, steps, blob, nframes = parse_ani(
                os.path.join(SRC, theme, anim + ".ani")
            )
            per = w * h * 4
            x = pad + ai * (cell + pad)
            y = pad + (2 + ti) * (cell + pad)
            stamp(blob[:per], x, y)
    write_png(os.path.join(ROOT, "预览.png"), W, H, buf)
    print("预览:", os.path.join(ROOT, "预览.png"))


def main():
    os.makedirs(OUT, exist_ok=True)
    meta = {}
    for theme_cn, theme in THEMES:
        d = os.path.join(OUT, theme_cn)
        os.makedirs(d, exist_ok=True)
        for _rn, role in ROLES:
            w, h, hx, hy, rgba = decode_cur(os.path.join(SRC, theme, role + ".cur"))
            assert (w, h) == (32, 32), f"{theme}/{role} 尺寸 {w}x{h}"
            open(os.path.join(d, role + ".bin"), "wb").write(rgba)
            meta[(theme, "static", role)] = (w, h, hx, hy)
        for _an, anim in ANIMS:
            w, h, hx, hy, step_ms, steps, blob, nframes = parse_ani(
                os.path.join(SRC, theme, anim + ".ani")
            )
            assert (w, h) == (32, 32), f"{theme}/{anim} 尺寸 {w}x{h}"
            open(os.path.join(d, anim + ".bin"), "wb").write(blob)
            meta[(theme, "anim", anim)] = (w, h, hx, hy, step_ms, steps, nframes)

    lines = []
    lines.append("//! 简约概念光标皮肤数据 —— 由 `鼠标指针/工具/转换光标.py` 生成，勿手改。")
    lines.append("//! 源素材：`鼠标指针/简约概念光标/{dark,light}/*.cur|*.ani`（32×32 RGBA）。")
    lines.append("")
    lines.append(
        "use aura_graphics_engine_2::图形管理::鼠标::{位图动画, 位图帧, 位图皮肤};"
    )
    lines.append("")

    def sym(theme_cn, name):
        return f"像_{theme_cn}_{name}"

    for theme_cn, theme in THEMES:
        for _rn, role in ROLES:
            s = sym(theme_cn, role)
            lines.append(
                f'static {s}: &[u8] = include_bytes!("光标皮肤/{theme_cn}/{role}.bin");'
            )
        for _an, anim in ANIMS:
            s = sym(theme_cn, anim)
            lines.append(
                f'static {s}: &[u8] = include_bytes!("光标皮肤/{theme_cn}/{anim}.bin");'
            )
        lines.append("")

    def anim_lit(theme_cn, theme, anim):
        w, h, hx, hy, step_ms, steps, nframes = meta[(theme, "anim", anim)]
        steps_s = ", ".join(str(s) for s in steps)
        return (
            f"位图动画 {{ 宽: {w}, 高: {h}, 热点x: {hx}, 热点y: {hy}, "
            f"帧数: {nframes}, 步进毫秒: {step_ms}, 步序: &[{steps_s}], "
            f"像素: {sym(theme_cn, anim)} }}"
        )

    for theme_cn, theme in THEMES:
        lines.append(f"/// {'深色主题使用（白色填充）' if theme == 'light' else '浅色主题使用（黑色填充）'}。")
        lines.append(f"pub static {theme_cn}: 位图皮肤 = 位图皮肤 {{")
        lines.append("    静态: [")
        for _rn, role in ROLES:
            w, h, hx, hy = meta[(theme, "static", role)]
            lines.append(
                f"        位图帧 {{ 宽: {w}, 高: {h}, 热点x: {hx}, 热点y: {hy}, 像素: {sym(theme_cn, role)} }},"
            )
        lines.append("    ],")
        lines.append(f"    等待: {anim_lit(theme_cn, theme, 'wait')},")
        lines.append(f"    工作中: {anim_lit(theme_cn, theme, 'working')},")
        lines.append("};")
        lines.append("")
    open(RS, "w", encoding="utf-8", newline="\n").write("\n".join(lines))
    print("Rust:", RS)
    if "--preview" in sys.argv:
        make_preview()


if __name__ == "__main__":
    main()
