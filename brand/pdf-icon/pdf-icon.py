# Run: python brand/pdf-icon/pdf-icon.py   draws the 4 Azaro Reader icon directions at 16 and 32 px, writes their grids and brand/pdf-icon/compare-pdf-icon.png
import math
import random
from pathlib import Path
from PIL import Image, ImageDraw

HERE = Path(__file__).parent
COL = {".": (0, 0, 0), "Y": (0xFF, 0xF6, 0x01), "C": (0x00, 0xF1, 0xE7), "R": (0xFF, 0x4D, 0x5E)}
BW = {".": (255, 255, 255), "Y": (0, 0, 0), "C": (0, 0, 0), "R": (0x4D, 0x9D, 0xFF)}


class Grid:
    def __init__(self, n):
        self.n, self.p = n, [["."] * n for _ in range(n)]

    def px(self, x, y, c):
        if 0 <= x < self.n and 0 <= y < self.n:
            self.p[y][x] = c

    def rect(self, x0, y0, x1, y1, c):
        for y in range(y0, y1 + 1):
            for x in range(x0, x1 + 1):
                self.px(x, y, c)

    def line(self, x0, y0, x1, y1, c, w=1, h=1):
        steps = max(abs(x1 - x0), abs(y1 - y0), 1)
        for i in range(steps + 1):
            x, y = round(x0 + (x1 - x0) * i / steps), round(y0 + (y1 - y0) * i / steps)
            self.rect(x, y, x + w - 1, y + h - 1, c)

    def dissolve(self, inside, t_of, seed, red_mix=0.35, push=(1, 1), keep=""):
        """Same idea as the logo: wipe the strokes in a corner, scatter some back, sparser and redder further out"""
        rnd = random.Random(seed)
        gone = [(x, y, self.p[y][x]) for y in range(self.n) for x in range(self.n) if self.p[y][x] not in "." + keep and inside(x, y)]
        for x, y, _ in gone:
            self.p[y][x] = "."
        for x, y, c in gone:
            t = min(1, max(0, t_of(x, y)))
            if rnd.random() < 0.9 * (1 - t) ** 1.4:
                nx, ny = x + push[0] * rnd.randint(0, 1), y + push[1] * rnd.randint(0, 1)
                if 0 <= nx < self.n and 0 <= ny < self.n and self.p[ny][nx] == ".":
                    self.p[ny][nx] = "R" if rnd.random() < red_mix + 0.4 * t else c

    def text(self):
        return "\n".join("".join(r) for r in self.p) + "\n"


def page(n):
    """Page outline in aqua with a yellow folded corner, shared by directions 1 and 2"""
    g = Grid(n)
    if n == 16:
        g.rect(2, 1, 2, 14, "C"); g.rect(2, 1, 8, 1, "C"); g.rect(12, 5, 12, 14, "C"); g.rect(2, 14, 12, 14, "C")
        for r in range(1, 5):
            g.rect(9, r, 9 + r - 1, r, "Y")
    else:
        g.rect(5, 2, 6, 29, "C"); g.rect(5, 2, 19, 3, "C"); g.rect(25, 10, 26, 29, "C"); g.rect(5, 28, 26, 29, "C")
        for r in range(2, 10):
            g.rect(20, r, min(26, 21 + r - 2), r, "Y")
    return g


def corner(g, n, seed, keep=""):
    """Bottom right of the page dissolves. 16 px is hand placed, a random scatter of so few pixels reads as dirt"""
    if n == 16:
        g.dissolve(lambda x, y: x + y >= 22, lambda x, y: 1, seed, keep=keep)
        for x, y, c in ((9, 14, "C"), (11, 14, "R"), (12, 11, "C"), (12, 13, "R"), (13, 15, "R")):
            g.px(x, y, c)
    else:
        g.dissolve(lambda x, y: x + y >= 42, lambda x, y: (x + y - 42) / 13, seed, keep=keep)


def d1(n):  # folded page with text lines
    g = page(n)
    if n == 16:
        for y, x1 in ((6, 10), (8, 10), (10, 10), (12, 7)):
            g.rect(4, y, x1, y, "C")
    else:
        for y, x1 in ((12, 17), (16, 22), (20, 22), (24, 22)):
            g.rect(9, y, x1, y + 1, "C")
    corner(g, n, 2)
    return g


def d2(n):  # page with the italic A, its bar woven like the logo (over the left leg, under the right)
    g = page(n)
    k = math.tan(math.radians(12))
    if n == 16:
        base, top = 12, 5
        lean = lambda x, y: round(x + k * (base - y))
        g.line(lean(3, base), base, lean(6, top), top, "Y", w=2)
        g.line(lean(6, top), top, lean(9, base), base, "Y", w=2)
        g.rect(3, 9, 11, 9, "C")
        g.line(lean(6, top), top, lean(9, base), base, "Y", w=2)  # right leg again, on top of the bar
    else:
        base, top = 24, 9
        lean = lambda x, y: round(x + k * (base - y))
        g.line(lean(8, base), base, lean(14, top), top, "Y", w=3)
        g.line(lean(14, top), top, lean(20, base), base, "Y", w=3)
        g.rect(7, 18, 24, 19, "C")
        g.line(lean(14, top), top, lean(20, base), base, "Y", w=3)
    corner(g, n, 4, keep="Y")
    return g


def d3(n):  # PDF in square kufi letters with a yellow underline that dissolves
    g = Grid(n)
    u = 1 if n == 16 else 2
    R = lambda x0, y0, x1, y1, c="C": g.rect(x0 * u, y0 * u, (x1 + 1) * u - 1, (y1 + 1) * u - 1, c)
    R(1, 5, 1, 9); R(1, 5, 4, 5); R(4, 5, 4, 7); R(1, 7, 4, 7)                  # P
    R(6, 5, 6, 9); R(6, 5, 8, 5); R(9, 6, 9, 9); R(6, 9, 9, 9)                  # D, square kufi with one cut corner
    R(11, 5, 11, 9); R(11, 5, 14, 5); R(11, 7, 13, 7)                           # F
    R(1, 11, 14, 11, "Y")
    if n == 16:
        g.dissolve(lambda x, y: x >= 10 and y >= 9, lambda x, y: (x - 10) / 5, 5, push=(1, 1))
    else:
        g.dissolve(lambda x, y: x >= 20 and y >= 18, lambda x, y: (x - 20) / 10, 5, push=(1, 1))
    return g


def d4(n):  # open book: yellow left page, aqua right page, top edges meeting in a V at the spine
    g = Grid(n)
    if n == 16:
        g.rect(1, 3, 1, 11, "Y"); g.line(1, 3, 7, 5, "Y"); g.line(1, 11, 7, 13, "Y"); g.rect(7, 5, 7, 13, "Y")
        g.rect(14, 3, 14, 11, "C"); g.line(8, 5, 14, 3, "C"); g.line(8, 13, 14, 11, "C"); g.rect(8, 5, 8, 13, "C")
        g.line(3, 6, 5, 7, "Y"); g.line(3, 8, 5, 9, "Y")
        g.line(10, 7, 12, 6, "C"); g.line(10, 9, 12, 8, "C")
        g.dissolve(lambda x, y: x >= 11 and y >= 9, lambda x, y: (x - 11 + y - 9) / 5, 6)
    else:
        g.rect(2, 6, 3, 23, "Y"); g.line(2, 6, 14, 10, "Y", h=2); g.line(2, 23, 14, 27, "Y", h=2); g.rect(14, 10, 15, 28, "Y")
        g.rect(28, 6, 29, 23, "C"); g.line(17, 10, 29, 6, "C", h=2); g.line(17, 27, 29, 23, "C", h=2); g.rect(16, 10, 17, 28, "C")
        for y in (13, 17, 21):
            g.line(6, y, 11, y + 2, "Y", h=2)
            g.line(20, y + 2, 25, y, "C", h=2)
        g.dissolve(lambda x, y: x + y >= 45, lambda x, y: (x + y - 45) / 10, 6)
    return g


def img(text, pal):
    rows = text.split()
    out = Image.new("RGBA" if len(pal["."]) == 4 else "RGB", (len(rows[0]), len(rows)))
    for y, r in enumerate(rows):
        for x, ch in enumerate(r):
            out.putpixel((x, y), pal[ch])
    return out


DIRS = [("1 folded page", d1), ("2 page with the A", d2), ("3 PDF kufi", d3), ("4 open reader", d4)]
cols = ["16 true", "32 true", "16 at 16x", "32 at 8x", "16 black on white", "32 black on white"]
pad, label_w, tile = 24, 170, 256
sheet = Image.new("RGB", (label_w + len(cols) * (tile + pad) + pad, pad + 20 + len(DIRS) * (tile + pad)), (0x80, 0x80, 0x80))
d = ImageDraw.Draw(sheet)
for i, c in enumerate(cols):
    d.text((label_w + pad + i * (tile + pad), pad // 2), c, fill=(0, 0, 0))
for r, (name, fn) in enumerate(DIRS):
    texts = {}
    for n in (16, 32):
        texts[n] = fn(n).text()
        assert all(len(row) == n for row in texts[n].split()) and len(texts[n].split()) == n
        (HERE / f"pdf{r + 1}-{n}.txt").write_text(texts[n])
    top = pad + 20 + r * (tile + pad)
    d.text((pad, top + tile // 2), name, fill=(0, 0, 0))
    tiles = [img(texts[16], COL), img(texts[32], COL),
             img(texts[16], COL).resize((256, 256), Image.NEAREST), img(texts[32], COL).resize((256, 256), Image.NEAREST),
             img(texts[16], BW).resize((256, 256), Image.NEAREST), img(texts[32], BW).resize((256, 256), Image.NEAREST)]
    for i, t in enumerate(tiles):
        x = label_w + pad + i * (tile + pad)
        sheet.paste(t, (x, top) if t.width == tile else (x + (tile - t.width) // 2, top + (tile - t.height) // 2))
sheet.save(HERE / "compare-pdf-icon.png")
print("wrote", HERE / "compare-pdf-icon.png")


# Round 2: shaped icons, no black box. "." is transparent here, K is black, c and y are the shade colours being tried
SHAPE = {".": (0, 0, 0, 0), "K": (0, 0, 0, 255), "Y": COL["Y"] + (255,), "C": COL["C"] + (255,), "R": COL["R"] + (255,),
         "y": (0xD9, 0xA4, 0x00, 255), "c": (0x00, 0xA8, 0xA2, 255)}
FLAT = dict(SHAPE, y=SHAPE["Y"], c=SHAPE["C"])
K12 = math.tan(math.radians(12))


def solid_page(n, shade=True):
    """Filled aqua page, yellow fold, the fold's shadow and the right and bottom edges in dark aqua"""
    g = Grid(n)
    x0, y0, x1, y1, f = (2, 1, 12, 14, 4) if n == 16 else (5, 2, 26, 29, 7)
    s = "c" if shade else "C"
    g.rect(x0, y0, x1, y1, "C")
    g.rect(x1 - (n // 16) + 1, y0 + f, x1, y1, s)
    g.rect(x0, y1 - (n // 16) + 1, x1, y1, s)
    for y in range(y0, y0 + f):
        for x in range(x1 - f + 1, x1 + 1):
            g.px(x, y, "." if x - (x1 - f + 1) > y - y0 else "Y")
    if n == 32:
        g.rect(x1 - f, y0, x1 - f, y0 + f, s)
        g.rect(x1 - f, y0 + f, x1, y0 + f, s)
    return g


def a_cut(g, n, colour="K", base=None):
    """Italic A cut into the page, its bar woven over the left leg and under the right like the logo"""
    if n == 16:
        b, t, l, ap, r, w, bar = 12, 5, 4, 7, 9, 2, (4, 9, 10, "Y")
    else:
        b, t, l, ap, r, w, bar = 23, 8, 8, 13, 18, 3, (8, 17, 21, "Y")
    lean = lambda x, y: round(x + K12 * (b - y))
    g.line(lean(l, b), b, lean(ap, t), t, colour, w=w)
    g.line(lean(ap, t), t, lean(r, b), b, colour, w=w)
    g.rect(bar[0], bar[1], bar[2], bar[1] + n // 16 - 1, bar[3])
    g.line(lean(ap, t), t, lean(r, b), b, colour, w=w)


def lines_cut(g):
    for y, x1 in ((6, 10), (8, 10), (10, 8)):
        g.rect(4, y, x1, y, "K")


def fly(g, n, seed):
    """Corner dissolve whose pixels fly off outside the shape"""
    if n == 16:
        g.dissolve(lambda x, y: x + y >= 22, lambda x, y: 1, seed, keep="KY")
        for x, y, c in ((11, 12, "c"), (12, 12, "R"), (10, 14, "c"), (13, 11, "C"), (13, 13, "R"), (14, 15, "R")):
            g.px(x, y, c)
    else:
        g.dissolve(lambda x, y: x + y >= 45, lambda x, y: (x + y - 45) / 10, seed, keep="KY", push=(2, 2))


def s1(n, shade=True):  # solid page
    g = solid_page(n, shade)
    a_cut(g, n) if n == 32 else lines_cut(g)
    fly(g, n, 7)
    return g


def s2(n):  # the same page leaning 12 degrees like the AZ
    g = s1(n)
    out, base = Grid(n), n - 2
    for y in range(n):
        dx = round(K12 * (base - y)) - (1 if n == 16 else 3)
        for x in range(n):
            if g.p[y][x] != ".":
                out.px(x + dx, y, g.p[y][x])
    return out


def s3(n):  # aqua tile with stepped corners, black page cut in, yellow A
    g = Grid(n)
    g.rect(0, 0, n - 1, n - 1, "C")
    r = 2 if n == 16 else 4
    for y in range(r):
        for x in range(r - y):
            for cx, cy in ((x, y), (n - 1 - x, y), (x, n - 1 - y), (n - 1 - x, n - 1 - y)):
                g.px(cx, cy, ".")
    g.rect(n - n // 16, r, n - 1, n - 1 - r, "c"); g.rect(r, n - n // 16, n - 1 - r, n - 1, "c")
    page = solid_page(n, False)
    for y in range(n):
        for x in range(n):
            if page.p[y][x] == "C":
                g.p[y][x] = "K"
            elif page.p[y][x] == "Y":
                g.p[y][x] = "Y"
    if n == 32:
        a_cut(g, n, "Y")
        g.rect(8, 17, 21, 17 + 1, "C")
    else:
        for y, x1 in ((6, 10), (8, 10), (10, 8)):
            g.rect(4, y, x1, y, "Y")
    fly(g, n, 8)
    return g


def s4(n):  # the italic A is the shape, a little folded page is its bar
    g = Grid(n)
    if n == 16:
        b, t, l, ap, r, w = 14, 1, 1, 7, 12, 3
    else:
        b, t, l, ap, r, w = 29, 2, 3, 14, 24, 5
    lean = lambda x, y: round(x + K12 * (b - y)) - (1 if n == 16 else 2)
    g.line(lean(l, b), b, lean(ap, t), t, "Y", w=w)
    bx0, by0, bx1, by1, f = (2, 8, 13, 11, 2) if n == 16 else (4, 16, 27, 22, 3)
    g.rect(bx0, by0, bx1, by1, "C")
    g.rect(bx0, by1, bx1, by1, "c")
    for y in range(by0, by0 + f):
        for x in range(bx1 - f + 1, bx1 + 1):
            g.px(x, y, "." if x - (bx1 - f + 1) > y - by0 else "Y")
    tmp = Grid(n)
    tmp.line(lean(ap, t), t, lean(r, b), b, "y", w=w)
    for y in range(n):
        for x in range(n):
            if tmp.p[y][x] != "." and (g.p[y][x] == "." or y > (by0 + by1) // 2):
                g.p[y][x] = "y"
    g.dissolve(lambda x, y: x + y >= (24 if n == 16 else 49), lambda x, y: (x + y - (24 if n == 16 else 49)) / (5 if n == 16 else 9),
               9, push=(1, 1) if n == 16 else (2, 2))
    return g


SHAPES = [("1 solid page", s1), ("1 without the shades", lambda n: s1(n, False)), ("2 leaning page", s2),
          ("3 aqua tile", s3), ("4 the A is the shape", s4)]
BGS = [("dark taskbar", (0x20, 0x20, 0x20)), ("light taskbar", (0xF3, 0xF3, 0xF3)), ("white", (255, 255, 255)), ("black", (0, 0, 0))]
cell = 16 * 8 + 32 * 4 + 3 * 12  # 16 at 8x and 32 at 4x side by side, true sizes under them
cell_h = 128 + 12 + 32 + 12
sheet = Image.new("RGB", (label_w + len(BGS) * (cell + pad) + pad, pad + 20 + len(SHAPES) * (cell_h + pad)), (0x80, 0x80, 0x80))
d = ImageDraw.Draw(sheet)
for i, (name, _) in enumerate(BGS):
    d.text((label_w + pad + i * (cell + pad), pad // 2), name, fill=(0, 0, 0))
for r, (name, fn) in enumerate(SHAPES):
    top = pad + 20 + r * (cell_h + pad)
    d.text((pad, top + cell_h // 2), name, fill=(0, 0, 0))
    pics = {}
    for n in (16, 32):
        text = fn(n).text()
        assert all(len(row) == n for row in text.split()) and len(text.split()) == n
        (HERE / f"shape{r + 1}-{n}.txt").write_text(text)
        pics[n] = img(text, FLAT if "without" in name else SHAPE).convert("RGBA")
    for i, (_, bg) in enumerate(BGS):
        x = label_w + pad + i * (cell + pad)
        box = Image.new("RGBA", (cell, cell_h), bg + (255,))
        box.alpha_composite(pics[16].resize((128, 128), Image.NEAREST), (12, 0))
        box.alpha_composite(pics[32].resize((128, 128), Image.NEAREST), (24 + 128, 0))
        box.alpha_composite(pics[16], (12 + 56, 140))
        box.alpha_composite(pics[32], (24 + 128 + 48, 140))
        sheet.paste(box.convert("RGB"), (x, top))
sheet.save(HERE / "compare-pdf-icon-shape.png")
print("wrote", HERE / "compare-pdf-icon-shape.png")


# Round 3: the picked solid page (row 1 of round 2), drawn natively at every size Windows asks for so nothing is padded
def rnd(v):
    return int(v + 0.5)  # Python's round() rounds 0.5 to even, which made sizes jump unevenly


def page_at(n, file=False):
    """The app's page carries the A. `file` is the icon of the documents themselves: the same page with text lines"""
    g = Grid(n)
    e = max(1, rnd(n / 16))                                   # edge and leg unit
    x0, x1 = rnd(n * 2 / 32), n - 1 - rnd(n * 2 / 32)
    y0, y1 = 0, n - 1 - rnd(n / 32)
    W, H, f = x1 - x0 + 1, y1 - y0 + 1, rnd(n * 7 / 32)
    g.rect(x0, y0, x1, y1, "C")
    g.rect(x1 - e + 1, y0 + f, x1, y1, "c")
    g.rect(x0, y1 - e + 1, x1, y1, "c")
    for y in range(y0, y0 + f):
        for x in range(x1 - f + 1, x1 + 1):
            g.px(x, y, "." if x - (x1 - f + 1) > y - y0 else "Y")
    if n >= 30:
        g.rect(x1 - f, y0, x1 - f, y0 + f, "c")
        g.rect(x1 - f, y0 + f, x1, y0 + f, "c")
    if not file:
        b, t = rnd(y0 + H * (0.78 if n >= 30 else 0.82)), rnd(y0 + H * (0.26 if n >= 30 else 0.30))
        l, ap, r, w = x0 + W * 0.14, x0 + W * 0.40, x0 + W * 0.64, max(2, rnd(n * 3 / 32))
        lean = lambda x, y: rnd(x + K12 * (b - y))
        g.line(lean(l, b), b, lean(ap, t), t, "K", w=w)
        g.line(lean(ap, t), t, lean(r, b), b, "K", w=w)
        by = rnd(y0 + H * 0.60)
        g.rect(rnd(x0 + W * 0.10), by, rnd(x0 + W * 0.74), by + e - 1, "Y")
        g.line(lean(ap, t), t, lean(r, b), b, "K", w=w)  # right leg again so the bar goes under it
    elif n >= 30:
        left, thick = x0 + rnd(W * 0.16), max(2, rnd(n / 20))
        for frac, stop in ((0.24, 0.52), (0.38, 0.84), (0.52, 0.84), (0.66, 0.84), (0.80, 0.50)):
            y = y0 + rnd(H * frac)
            g.rect(left, y, x0 + rnd(W * stop), y + thick - 1, "K")
    else:
        for k, frac in enumerate((0.38, 0.52, 0.66)):
            y = rnd(y0 + H * frac)
            g.rect(x0 + 2, y, x1 - (5 if k == 2 else 3), y, "K")
    span = rnd(n * 0.32)
    g.dissolve(lambda x, y: x + y >= x1 + y1 - span, lambda x, y: (x + y - (x1 + y1 - span)) / span, n,
               keep="KY", push=(e, e), red_mix=0.4)
    return g


SIZES = (16, 20, 24, 30, 32, 36, 40, 48)
row_h = 48 * 4
sheet = Image.new("RGB", (pad + len(SIZES) * (row_h + pad), pad + 20 + 2 * (row_h + pad) + 60), (0x20, 0x20, 0x20))
d = ImageDraw.Draw(sheet)
for i, n in enumerate(SIZES):
    text = page_at(n).text()
    assert all(len(row) == n for row in text.split()) and len(text.split()) == n
    (HERE / f"page{n}.txt").write_text(text)
    (HERE / f"file{n}.txt").write_text(page_at(n, file=True).text())
    pic = img(text, SHAPE)
    x = pad + i * (row_h + pad)
    d.text((x, pad // 2), f"{n} px", fill=(255, 255, 255))
    k = row_h // n
    for r, bg in enumerate(((0x20, 0x20, 0x20), (0xF3, 0xF3, 0xF3))):
        box = Image.new("RGBA", (row_h, row_h), bg + (255,))
        big = pic.resize((n * k, n * k), Image.NEAREST)
        box.alpha_composite(big, ((row_h - big.width) // 2, (row_h - big.height) // 2))
        sheet.paste(box.convert("RGB"), (x, pad + 20 + r * (row_h + pad)))
    true = Image.new("RGBA", (60, 60), (0x20, 0x20, 0x20, 255))
    true.alpha_composite(pic, ((60 - n) // 2, (60 - n) // 2))
    sheet.paste(true.convert("RGB"), (x + (row_h - 60) // 2, pad + 20 + 2 * (row_h + pad)))
sheet.save(HERE / "compare-pdf-icon-sizes.png")
print("wrote", HERE / "compare-pdf-icon-sizes.png")
