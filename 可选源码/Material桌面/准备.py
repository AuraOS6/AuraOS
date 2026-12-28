"""将桌面源码与 Material 变体组合在编译产物内，生成图标、字形和预览。"""
from pathlib import Path
import math
import os
import shutil
import struct

import cairo
from PIL import Image, ImageDraw, ImageFont

这里 = Path(__file__).resolve().parent
原目录 = 这里.parents[1] / '用户源码' / 'Aura桌面2.0'
原引擎目录 = 这里.parents[1] / '用户源码' / '服务' / 'Aura图形引擎2.0'
原系统应用 = 这里.parents[1] / '用户源码' / '系统应用'
输出 = 这里.parents[1] / '编译产物' / 'Material'
工作区 = 输出 / 'Aura桌面2.0'
引擎工作区 = 输出 / '服务' / 'Aura图形引擎2.0'
系统应用工作区 = 输出 / '系统应用'
桌面 = 工作区 / 'Aura桌面主程序2.0/src'
运行时 = 工作区 / 'Aura运行时2.0/src'
壁纸 = ('晴岚', '星河', '花信', '远山', '潮汐', '流沙')


def 写入(path, data):
    if not path.exists() or path.read_bytes() != data:
        path.write_bytes(data)


def 准备工作区():
    # 只复制 Cargo 所需的源文件，未改动的组件沿用主线实现。
    # 图形引擎已移出桌面 workspace，放在 用户源码/服务/Aura图形引擎2.0，
    # Material 副本也按同样的相对布局放到 编译产物/Material/服务/Aura图形引擎2.0，
    # 这样两边 Cargo.toml 里的 ../../服务/Aura图形引擎2.0 都能直接解析。
    for 目录, 目标根, 跳过顶层 in (
        (原目录, 工作区, ()),
        (原引擎目录, 引擎工作区, ()),
        (原系统应用, 系统应用工作区, ()),
        (这里 / '覆盖', 工作区, ('Aura图形引擎2.0', 'Aura计算器2.0', 'Aura记事本2.0')),
        (这里 / '覆盖' / 'Aura图形引擎2.0', 引擎工作区, ()),
        (这里 / '覆盖' / 'Aura计算器2.0', 系统应用工作区 / 'Aura计算器2.0', ()),
        (这里 / '覆盖' / 'Aura记事本2.0', 系统应用工作区 / 'Aura记事本2.0', ()),
    ):
        if not 目录.exists():
            continue
        for 文件 in 目录.rglob('*'):
            if 文件.suffix not in ('.rs', '.toml', '.lock') or 'target' in 文件.parts:
                continue
            相对 = 文件.relative_to(目录)
            if 相对.parts and 相对.parts[0] in 跳过顶层:
                continue
            目标 = 目标根 / 相对
            目标.parent.mkdir(parents=True, exist_ok=True)
            写入(目标, 文件.read_bytes())
    # Cargo workspace 根已上移到 用户源码/，Material 副本同样在 输出/ 根放一份。
    for 名 in ('Cargo.toml', 'Cargo.lock'):
        src = 这里.parents[1] / '用户源码' / 名
        if src.exists():
            写入(输出 / 名, src.read_bytes())


def 准备壁纸():
    目录 = 输出 / '壁纸'
    目录.mkdir(parents=True, exist_ok=True)
    预览 = bytearray()
    for i, name in enumerate(壁纸, 1):
        path = 目录 / f'{i}.png'
        if i == 1:
            shutil.copyfile(这里 / '晴岚.png', path)
        else:
            surf = cairo.ImageSurface(cairo.FORMAT_RGB24, 1920, 1080)
            paint_wall(cairo.Context(surf), name, 1920, 1080)
            surf.write_to_png(str(path))
        with Image.open(path) as im:
            small = im.convert('RGBA').resize((352, 198), Image.Resampling.LANCZOS)
            预览.extend(small.tobytes('raw', 'BGRA'))
    写入(输出 / '缩略图.bgra', 预览)


def 准备字形():
    # 使用构建机器的字体，仓库不附带字体文件或导出的字形。
    中文 = os.getenv('MATERIAL_CJK', '/usr/share/fonts/truetype/wqy/wqy-microhei.ttc')
    正文 = os.getenv('MATERIAL_LATIN', 中文)
    中粗 = os.getenv('MATERIAL_MEDIUM', 正文)
    字集 = set('一二三四五六七八九十日月年周星期分秒时−×÷＝‹›←→…')
    字集.update(chr(i) for i in range(32, 127))
    for f in 桌面.glob('*.rs'):
        if f.name not in ('壁纸数据.rs', '拼音.rs'):
            字集.update(f.read_text('utf8'))
    候选 = set((桌面 / '拼音.rs').read_text('utf8'))
    大字 = set('年月日周星期一二三四五六天时分秒−×÷＝‹›←→⌫窗口概览设置个性声音显示系统时间账户设备打印机与驱动功能辅助键盘鼠标控制中心壁纸休眠升级')
    大字.update(chr(i) for i in range(32, 127))
    曲线 = [bytes(round(255 * (i / 255) ** e) for i in range(256)) for e in (.96, .88)]
    数据 = bytearray()
    for size, weight in [(15, 400), (15, 500), (13, 400), (22, 500), (32, 400)]:
        latin = ImageFont.truetype(正文 if weight == 400 else 中粗, size)
        zh = ImageFont.truetype(中文, size)
        width = size + (2 if size % 2 == 0 else 3)
        chars = (字集 | 候选) if (size, weight) == (15, 400) else (字集 if size <= 15 else 大字)
        chars = sorted(c for c in chars if 32 <= ord(c) < 65536)
        数据.extend(struct.pack('<HH', len(chars), width))
        for c in chars:
            f = zh if ord(c) > 255 else latin
            im = Image.new('L', (width, width))
            ImageDraw.Draw(im).text((1, round(width * .78)), c, anchor='ls', font=f, fill=255)
            mask = im.tobytes().translate(曲线[f is zh])
            数据.extend(struct.pack('<HBB', ord(c), max(round(f.getlength(c)), 1), 0))
            数据.extend((i & 240) | (j >> 4) for i, j in zip(mask[::2], mask[1::2]))
    写入(运行时 / '原版字体.bin', 数据)


SYMBOLS = {
    'home': 59826,
    'download': 61584,
    'settings': 59576,
    'delete': 59694,
    'description': 59507,
    'remove': 57691,
    'open_in_full': 61902,
    'close': 58829,
    'close_fullscreen': 61903,
    'search': 61306,
}


def rgb(s):
    s = s.lstrip("#")
    return tuple(int(s[i:i+2], 16)/255 for i in (0, 2, 4))


def ink(cr, color, alpha=1):
    cr.set_source_rgba(*rgb(color), alpha)


def round_rect(cr, x, y, w, h, r):
    r = max(0, min(r, w / 2, h / 2))
    cr.new_sub_path()
    for px, py, angle in ((x+w-r, y+r, -1), (x+w-r, y+h-r, 0),
                          (x+r, y+h-r, 1), (x+r, y+r, 2)):
        cr.arc(px, py, r, angle * math.pi/2, (angle+1) * math.pi/2)
    cr.close_path()


def disk(cr, x, y, r, color, alpha=1):
    ink(cr, color, alpha)
    cr.arc(x, y, r, 0, math.tau)
    cr.fill()


def pill(cr, x, y, w, h, r, color, alpha=1):
    ink(cr, color, alpha)
    round_rect(cr, x, y, w, h, r)
    cr.fill()


def stroke(cr, pts, width, color, alpha=1):
    cr.set_line_cap(cairo.LINE_CAP_ROUND)
    cr.set_line_join(cairo.LINE_JOIN_ROUND)
    cr.set_line_width(width)
    ink(cr, color, alpha)
    cr.move_to(*pts[0])
    for p in pts[1:]:
        cr.line_to(*p)
    cr.stroke()


def draw_app(cr, app, size):
    """48 dp 圆形自适应图标。时钟、日历按本地时间绘制。"""
    cr.save()
    cr.scale(size/48, size/48)
    white = "#ffffff"
    if app in ("files", "home", "downloads", "folder"):
        disk(cr, 24, 24, 24, "#e1efff")
        pill(cr, 7, 12, 34, 25, 4, "#2d69d9")
        pill(cr, 7, 10, 15, 9, 3, "#2d69d9")
        pill(cr, 18, 14, 21, 10, 2, "#69aaff")
        pill(cr, 10, 17, 28, 10, 2, white)
        pill(cr, 7, 19, 34, 19, 4, "#4285f4")
        if app != "files" and app != "folder":
            symbol(cr, "home" if app == "home" else "download", 24, 28, 17, white)
    elif app == "terminal":
        disk(cr, 24, 24, 24, "#26363f")
        stroke(cr, [(12, 16), (20, 24), (12, 32)], 3.5, "#91f5cb")
        stroke(cr, [(24, 32), (35, 32)], 3.5, white)
    elif app == "editor":
        disk(cr, 24, 24, 24, "#ffda67")
        pill(cr, 11, 9, 25, 30, 4, "#fffbef")
        for y, n in ((16, 13), (22, 13), (28, 7)):
            stroke(cr, [(16, y), (16+n, y)], 2.5, "#eba400")
        cr.save()
        cr.translate(34, 28)
        cr.rotate(.73)
        pill(cr, -3, -13, 6, 22, 1.5, "#e57d0d")
        pill(cr, -3, -13, 6, 5, 1.5, "#ad4e00")
        ink(cr, "#9c4a12")
        cr.move_to(-2.8, 9); cr.line_to(2.8, 9); cr.line_to(0, 13); cr.fill()
        cr.restore()
    elif app == "calc":
        disk(cr, 24, 24, 24, "#94e5ca")
        for x, y, c in ((16, 16, "#05675c"), (32, 16, "#fffdf5"), (16, 32, "#fffdf5"), (32, 32, "#007e6e")):
            disk(cr, x, y, 7.5, c)
        for p, q, c in (((12, 16), (20, 16), white), ((16, 12), (16, 20), white),
                        ((28, 16), (36, 16), "#05675c"), ((13, 29), (19, 35), "#05675c"),
                        ((19, 29), (13, 35), "#05675c"), ((29, 30), (35, 30), white),
                        ((29, 34), (35, 34), white)):
            stroke(cr, [p, q], 2, c)
    elif app == "calendar":
        disk(cr, 24, 24, 24, "#fffdfa")
        pill(cr, 8, 9, 32, 31, 5, "#ea6051")
        pill(cr, 8, 16, 32, 24, 5, "#ffebe5")
        pill(cr, 8, 15, 32, 4, 0, "#ffebe5")
        for x in (16, 32):
            pill(cr, x-1.5, 6.5, 3, 6, 1.5, "#a93e32")
    elif app == "clock":
        disk(cr, 24, 24, 24, "#4167d8")
        disk(cr, 24, 24, 17, white)
        for t, length, col in (((10+10/60)/12, 9, "#183479"), (10/60, 12.5, "#3469ed")):
            stroke(cr, [(24, 24), (24+math.sin(t*math.tau)*length, 24-math.cos(t*math.tau)*length)], 3, col)
        disk(cr, 24, 24, 2, "#e5734c")
    elif app in ("photos", "picture"):
        disk(cr, 24, 24, 24, "#eee6ff")
        pill(cr, 7, 10, 34, 28, 5, "#8f6bc9")
        disk(cr, 30, 18, 4, "#ffe195")
        round_rect(cr, 7, 10, 34, 28, 5)
        cr.clip()
        ink(cr, "#c4a3fa")
        cr.move_to(7, 31); cr.line_to(17, 20); cr.line_to(37, 39); cr.line_to(7, 39); cr.fill()
        ink(cr, "#633ca0")
        cr.move_to(10, 39); cr.line_to(33, 24); cr.line_to(44, 33); cr.line_to(44, 39); cr.fill()
    elif app == "paint":
        disk(cr, 24, 24, 24, "#ffd9eb")
        for x, y, color in ((24, 15, "#f4557c"), (32, 23, "#ef8c19"), (28, 32, "#f8be14"),
                            (18, 32, "#1fa889"), (15, 21, "#598be7")):
            disk(cr, x, y, 7.2, color)
        disk(cr, 24, 24, 5, "#fff8ee")
    elif app == "monitor":
        disk(cr, 24, 24, 24, "#125f69")
        stroke(cr, [(6, 25), (14, 25), (19, 13), (25, 35), (31, 20), (35, 25), (42, 25)], 3, "#b3f9e8")
    elif app == "settings":
        disk(cr, 24, 24, 24, "#dae3ee")
        symbol(cr, "settings", 24, 24, 37, "#495e76")
        disk(cr, 24, 24, 4.7, "#6080ac")
    elif app == "launcher":
        for i, c in enumerate(("#fdd38b", "#a1eddc", "#86c6ff", "#ffab93")):
            cr.save()
            cr.translate(24, 24)
            cr.rotate(i*math.pi/2)
            ink(cr, c)
            cr.move_to(-1.4, -1.4)
            cr.line_to(-10, -1.4)
            cr.arc(-10, -10, 8.6, math.pi/2, 2*math.pi)
            cr.close_path(); cr.fill()
            cr.restore()
    else:
        bg, fg, glyph = {
            "trash": ("#f0f5f8", "#3d6471", "delete"),
        }.get(app, ("#e5f0ff", "#426cba", "description"))
        disk(cr, 24, 24, 24, bg)
        symbol(cr, glyph, 24, 24, 30, fg)
    cr.restore()


def paint_wall(cr, name, w, h):
    cr.save()
    cr.rectangle(0, 0, w, h)
    cr.clip()
    # 其余四季色板为分辨率无关的原创矢量图。
    if name == "星河":
        stops = ["#0c1639", "#39437a", "#be88b3", "#ffc9a9"]
    elif name == "远山":
        stops = ["#ccdfec", "#f0f4e4", "#7dc7ab", "#468e82"]
    elif name == "花信":
        stops = ["#f5dbed", "#ffecd8", "#ffcfb8", "#ed9394"]
    elif name == "流沙":
        stops = ["#ffe8bc", "#ffe0c1", "#e89367", "#ad5947"]
    else:
        stops = ["#bce0fe", "#dfedff", "#7ca7ea", "#3b59a5"]
    g = cairo.LinearGradient(w*.42, 0, w*.57, h)
    for i, color in enumerate(stops):
        g.add_color_stop_rgb(i/3, *rgb(color))
    cr.set_source(g); cr.paint()
    if name == "星河":
        import random
        rng = random.Random(717)
        for _ in range(280):
            disk(cr, rng.random()*w, rng.random()*h*.59, rng.uniform(.35, 1.45)*h/900, "#fff7e6", rng.uniform(.3, .95))
        disk(cr, .714*w, .285*h, .073*h, "#fff4dd")
        disk(cr, .714*w, .285*h, .092*h, "#fff4dd", .09)
    if name in ("星河", "远山", "流沙"):
        if name == "远山":
            disk(cr, .66*w, .295*h, .086*h, "#fff8d9")
        if name == "流沙":
            disk(cr, .63*w, .31*h, .102*h, "#f38b59")
        shades = {"星河": ["#7f6ea1", "#514d80", "#383e6c", "#242851", "#171d3e", "#0e1532"],
                  "远山": ["#9dcbbb", "#7ab6a6", "#459986", "#26786e", "#11595c", "#0c3d45"],
                  "流沙": ["#ffb882", "#f69a64", "#dc7547", "#b0513d", "#823836", "#562938"]}[name]
        for i, color in enumerate(shades):
            cr.move_to(0, h)
            for j in range(241):
                x = j/240
                y = .455+.087*i+.088*math.sin(6*x+i*1.43)+.04*math.sin(10*x+i*3)
                if name != "流沙":
                    y += sum(.017/(k+1)*math.sin(15*(2**k)*x+2*i+k**2) for k in range(6))
                cr.line_to(x*w, y*h)
            cr.line_to(w, h); cr.close_path()
            ink(cr, color); cr.fill()
    else:
        flower = name == "花信"
        colors = (["#a44068", "#cf547a", "#f06c8a", "#ff9e9c", "#ffd1a0", "#fff0be"] if flower else
                  ["#182c72", "#2b4fba", "#487edb", "#46a5da", "#6fdbd8", "#d2ffeb"])
        cr.translate(.75*w, .67*h)
        cr.scale(max(w/1600, h/960), max(w/1600, h/960))
        cr.rotate(-.3)
        for i, color in enumerate(colors):
            r = 590-88*i
            cr.rotate(.19)
            if flower:
                for k in range(10):
                    cr.rotate(math.tau/10)
                    cr.save()
                    cr.translate(0, -.55*r)
                    cr.scale(.4, .6)
                    disk(cr, 0, 0, .87*r, color)
                    cr.restore()
                disk(cr, 0, 0, .52*r, color)
            else:
                cr.save()
                cr.scale(1.24, .77)
                pill(cr, -1.7*r, -.61*r, 2.64*r, 1.5*r, .75*r, color)
                cr.restore()
    cr.restore()


def symbol(cr, name, x, y, size, color):
    # 四倍分辨率栅格化。先取实际笔画范围，再居中，避免截断最大化箭头。
    f = ImageFont.truetype(os.environ['MATERIAL_SYMBOLS'], round(size * 4))
    glyph = f.getmask(chr(SYMBOLS[name]), mode='L')
    if not glyph.getbbox():
        raise ValueError(f'图标字体缺少 {name}')
    bitmap = Image.frombytes('L', glyph.size, bytes(glyph)).crop(glyph.getbbox())
    width, height = bitmap.size
    stride = cairo.ImageSurface.format_stride_for_width(cairo.FORMAT_A8, width + 8)
    mask = Image.new('L', (stride, height + 8))
    mask.paste(bitmap, (4, 4))
    surf = cairo.ImageSurface.create_for_data(bytearray(mask.tobytes()), cairo.FORMAT_A8,
                                              stride, height + 8, stride)
    cr.save()
    ink(cr, color)
    cr.translate(x, y)
    cr.scale(.25, .25)
    cr.mask_surface(surf, -4 - width / 2, -4 - height / 2)
    cr.restore()


def 准备图标():
    if not os.environ.get('MATERIAL_SYMBOLS'):
        # 图标只取决于图标字体，与源码文字无关；已生成过就直接沿用，
        # 让没有该字体的机器也能增量重建 Material 桌面。
        if (桌面 / '原版图标.bin').exists():
            print('未设置 MATERIAL_SYMBOLS：沿用已生成的 原版图标.bin')
            return
        raise SystemExit('请通过 MATERIAL_SYMBOLS 指定本机 Material Symbols Rounded 字体文件')
    数据 = bytearray()
    名称 = ['monitor', 'files', 'settings', 'calc', 'editor', 'terminal', 'calendar',
          'clock', 'photos', 'paint', 'home', 'downloads', 'trash', 'launcher',
          'document', 'folder', 'remove', 'open_in_full', 'close', 'close_fullscreen', 'search']
    for side in (24, 26, 48, 52, 78, 96):
        for i, app in enumerate(名称):
            n = side * 3 if i < 16 else 96
            surface = cairo.ImageSurface(cairo.FORMAT_ARGB32, n, n)
            cr = cairo.Context(surface)
            if i >= 16:
                symbol(cr, app, n / 2, n / 2, 88, '#000000')
            else:
                draw_app(cr, app, n)
            surface.flush()
            rgba = Image.frombytes('RGBA', (n, n), bytes(surface.get_data()), 'raw', 'BGRa')
            image = rgba.resize((side, side), Image.Resampling.LANCZOS)
            if i >= 16:
                box = image.getchannel('A').point(lambda a: 255 if a >= 32 else 0).getbbox()
                l, t, r, b = box
                if min(l, t, side-r, side-b) < 1 or max(abs(l+r-side), abs(t+b-side)) > 1:
                    raise ValueError(f'{app} 图标超出安全边距或未居中，尺寸 {side}，范围 {box}')
            数据.extend(image.tobytes('raw', 'BGRA'))
    写入(桌面 / '原版图标.bin', 数据)


if __name__ == '__main__':
    准备工作区()
    准备图标()
    准备壁纸()
    准备字形()
