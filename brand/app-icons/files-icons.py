# Run: python brand/app-icons/files-icons.py
# Draws 4 Azaro Files icon directions at 32 px and writes brand/app-icons/compare-files-icons.png
import random
from pathlib import Path
from PIL import Image, ImageDraw

HERE = Path(__file__).parent
N = 32
K12 = 0.21255656  # 12 degree Azaro italic

SHAPE = {
    ".": (0, 0, 0, 0),
    "K": (0, 0, 0, 255),
    "Y": (0xFF, 0xF6, 0x01, 255),
    "y": (0xD9, 0xA4, 0x00, 255),
    "C": (0x00, 0xF1, 0xE7, 255),
    "c": (0x00, 0xA8, 0xA2, 255),
    "R": (0xFF, 0x4D, 0x5E, 255),
}

SHAPE.update({"L": (0xFF, 0xFB, 0x8F, 255), "m": (0xF5, 0xCF, 0x00, 255), "d": (0xA8, 0x7B, 0x00, 255)})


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

    def dissolve(self, inside, t_of, seed, red_mix=0.45, push=(2, 2), keep=""):
        rnd = random.Random(seed)
        gone = [(x, y, self.p[y][x]) for y in range(self.n) for x in range(self.n)
                if self.p[y][x] not in "." + keep and inside(x, y)]
        for x, y, _ in gone:
            self.p[y][x] = "."
        for x, y, c in gone:
            t = min(1.0, max(0.0, t_of(x, y)))
            if rnd.random() < 0.9 * (1 - t) ** 1.4:
                nx, ny = x + push[0] * rnd.randint(0, 1), y + push[1] * rnd.randint(0, 1)
                if 0 <= nx < self.n and 0 <= ny < self.n and self.p[ny][nx] == ".":
                    self.p[ny][nx] = "R" if rnd.random() < red_mix + 0.4 * t else c

    def text(self):
        return "\n".join("".join(r) for r in self.p) + "\n"


def poly(g, pts, c):
    m = Image.new("L", (N, N))
    ImageDraw.Draw(m).polygon(pts, fill=255)
    for y in range(N):
        for x in range(N):
            if m.getpixel((x, y)):
                g.px(x, y, c)


def rounded(g, x0, y0, x1, y1, c, r=2):
    g.rect(x0, y0, x1, y1, c)
    for i in range(r):
        for j in range(r - i):
            for x, y in ((x0 + j, y0 + i), (x1 - j, y0 + i), (x0 + j, y1 - i), (x1 - j, y1 - i)):
                g.px(x, y, ".")


def shade(g, x0, y0, x1, y1, c="y", e=2):
    g.rect(x1 - e + 1, y0, x1, y1, c)
    g.rect(x0, y1 - e + 1, x1, y1, c)


def render(text):
    rows = text.strip().splitlines()
    out = Image.new("RGBA", (len(rows[0]), len(rows)))
    for y, row in enumerate(rows):
        for x, ch in enumerate(row):
            out.putpixel((x, y), SHAPE[ch])
    return out


# 1: Yellow folder with an aqua file card peeking out the top
def f1():
    g = Grid(N)
    # Back yellow tab + body
    rounded(g, 1, 4, 13, 11, "y", r=2)
    g.rect(1, 5, 12, 10, "Y")
    # Aqua sheet peeking out on the right
    rounded(g, 12, 3, 27, 15, "C", r=2)
    g.rect(26, 5, 27, 15, "c")
    g.rect(15, 6, 23, 7, "K")
    # Front yellow folder flap
    rounded(g, 1, 10, 30, 28, "Y", r=2)
    shade(g, 1, 10, 30, 28, "y", e=2)
    g.rect(1, 10, 30, 11, "Y")
    # Minimal file lines cut in black
    g.rect(6, 16, 18, 17, "K")
    g.rect(6, 20, 14, 21, "K")
    g.dissolve(lambda x, y: x + y >= 47, lambda x, y: (x + y - 47) / 11, 11, keep="K")
    return g


# 2: Sibling to Terminal & Code: black folder body, aqua tab + header, yellow file bars
def f2():
    g = Grid(N)
    # Aqua folder tab + top band
    rounded(g, 1, 3, 13, 10, "C", r=2)
    rounded(g, 1, 7, 30, 28, "K", r=2)
    g.rect(1, 7, 30, 10, "C")
    g.rect(29, 8, 30, 10, "c")
    g.rect(1, 10, 30, 10, "c")
    # Inner yellow + aqua file rows
    g.rect(6, 15, 21, 16, "Y")
    g.rect(6, 19, 17, 20, "C")
    g.rect(6, 23, 23, 24, "Y")
    g.dissolve(lambda x, y: x + y >= 46, lambda x, y: (x + y - 46) / 12, 12, keep="", red_mix=0.55)
    return g


# 3: Yellow folder with tree branch (refined from every-tree.txt)
def f3():
    g = Grid(N)
    rounded(g, 1, 4, 13, 10, "Y", r=2)
    rounded(g, 1, 8, 30, 28, "Y", r=2)
    g.rect(1, 6, 3, 10, "Y")
    shade(g, 1, 8, 30, 28, "y", e=2)
    g.rect(6, 12, 7, 24, "K")
    for y in (15, 23):
        g.rect(6, y, 13, y + 1, "K")
        g.rect(15, y - 2, 22, y + 2, "C")
    g.dissolve(lambda x, y: x + y >= 47, lambda x, y: (x + y - 47) / 11, 1, keep="KC")
    return g


# 4: Open folder: aqua back flap, slanted italic yellow front flap
def f4():
    g = Grid(N)
    # Back flap
    rounded(g, 2, 4, 12, 10, "C", r=2)
    rounded(g, 2, 7, 26, 28, "C", r=2)
    g.rect(2, 6, 4, 10, "C")
    g.rect(25, 8, 26, 28, "c")
    # Front slanted flap in yellow
    pts = [(2, 28), (6, 12), (30, 12), (26, 28)]
    poly(g, pts, "Y")
    poly(g, [(2, 28), (26, 28), (27, 26), (3, 26)], "y")
    poly(g, [(26, 28), (30, 12), (28, 12), (24, 28)], "y")
    g.rect(9, 18, 19, 19, "K")
    g.rect(8, 22, 15, 23, "K")
    g.dissolve(lambda x, y: x + y >= 47, lambda x, y: (x + y - 47) / 11, 14, keep="K")
    return g


LOGO = HERE.parent / "logo"
ROWS = [
    (
        "Azaro apps (done)",
        [
            ("PDF (done)", (LOGO / "pdf32.txt").read_text()),
            ("Terminal (done)", (HERE / "term32.txt").read_text()),
            ("Code (done)", (LOGO / "code32.txt").read_text()),
        ],
    ),
    (
        "Azaro Files (pick 1, 2, 3 or 4)",
        [
            (name, fn().text())
            for name, fn in [
                ("1 yellow + aqua card", f1),
                ("2 dark sibling", f2),
                ("3 yellow + tree", f3),
                ("4 open folder", f4),
            ]
        ],
    ),
]

for i, (_name, txt) in enumerate(ROWS[1][1]):
    (HERE / f"files-{i + 1}.txt").write_text(txt)

k = 6
pad, lab = 20, 18
tile = N * k
cols = max(len(r[1]) for r in ROWS)
H = pad + sum(24 + lab + 2 * (tile + 4) + 40 + pad + 6 for _ in ROWS)
sheet = Image.new("RGB", (pad + cols * (tile + pad), H), (0x50, 0x50, 0x50))
d = ImageDraw.Draw(sheet)
top = pad

for title, items in ROWS:
    d.text((pad, top), title, fill=(255, 255, 255))
    top += 24
    for i, (name, text) in enumerate(items):
        pic = render(text)
        x = pad + i * (tile + pad)
        d.text((x, top), name, fill=(255, 255, 255))
        for r, bg in enumerate(((0x20, 0x20, 0x20), (0xF3, 0xF3, 0xF3))):
            box = Image.new("RGBA", (tile, tile), bg + (255,))
            box.alpha_composite(pic.resize((tile, tile), Image.NEAREST))
            sheet.paste(box.convert("RGB"), (x, top + lab + r * (tile + 4)))
        small = Image.new("RGBA", (tile, 40), (0x20, 0x20, 0x20, 255))
        small.alpha_composite(pic, ((tile - N) // 2, 4))
        sheet.paste(small.convert("RGB"), (x, top + lab + 2 * (tile + 4)))
    top += lab + 2 * (tile + 4) + 40 + pad + 6

out = HERE / "compare-files-icons.png"
sheet.save(out)
print("wrote", out)


# The picked icon (1c, bevel) drawn natively at every size Windows asks for, into brand/logo/apps/files where make-logo.py reads it
def files_at(n):
    s = n / 32
    rnd = lambda v: int(v + 0.5)
    g = Grid(n)
    e = max(1, rnd(2 * s))  # one bevel step, also the corner radius
    x0, x1, y1 = rnd(s), n - 1 - rnd(s), rnd(28 * s)
    rounded(g, x0, rnd(4 * s), rnd(13 * s), rnd(11 * s), "d", r=e)
    g.rect(x0, rnd(4 * s) + e, rnd(12 * s), rnd(10 * s), "y")
    cx0, cx1 = rnd(12 * s), rnd(27 * s)
    rounded(g, cx0, rnd(3 * s), cx1, rnd(15 * s), "C", r=e)
    g.rect(cx1 - max(1, rnd(2 * s)) + 1, rnd(3 * s) + e, cx1, rnd(15 * s), "c")
    ly = rnd(6 * s)
    g.rect(rnd(15 * s), ly, rnd(23 * s), ly + max(1, rnd(2 * s)) - 1, "K")
    top = rnd(10 * s)
    rounded(g, x0, top, x1, y1, "Y", r=e)
    for y in range(top, y1 + 1):
        for x in range(x0, x1 + 1):
            if g.p[y][x] != "Y":
                continue
            if y > y1 - e or x > x1 - e:
                g.px(x, y, "d")
            elif y > y1 - 2 * e or x > x1 - 2 * e:
                g.px(x, y, "y")
            elif y < top + e or x < x0 + e:
                g.px(x, y, "L")
    at, span = rnd(47 * s), max(1, rnd(11 * s))
    g.dissolve(lambda x, y: x + y >= at, lambda x, y: (x + y - at) / span, 11, keep="K", push=(e, e))
    return g


SIZES = (16, 20, 24, 30, 32, 36, 40, 48)
strip = Image.new("RGB", (20 + sum(n * 4 + 20 for n in SIZES), 2 * (48 * 4 + 20) + 80), (0x50, 0x50, 0x50))
x = 20
for n in SIZES:
    (LOGO / "apps" / "files").mkdir(parents=True, exist_ok=True)
    text = files_at(n).text()
    assert len(text.split()) == n and all(len(r) == n for r in text.split())
    (LOGO / "apps" / "files" / f"files{n}.txt").write_text(text)
    pic = render(text)
    for r, bg in enumerate(((0x20, 0x20, 0x20), (0xF3, 0xF3, 0xF3))):
        box = Image.new("RGBA", (n * 4, n * 4), bg + (255,))
        box.alpha_composite(pic.resize((n * 4, n * 4), Image.NEAREST))
        strip.paste(box.convert("RGB"), (x, 20 + r * (48 * 4 + 20)))
    small = Image.new("RGBA", (n + 8, n + 8), (0x20, 0x20, 0x20, 255))
    small.alpha_composite(pic, (4, 4))
    strip.paste(small.convert("RGB"), (x, 2 * (48 * 4 + 20) + 10))
    x += n * 4 + 20
strip.save(LOGO / "apps" / "files" / "compare-files-icon-sizes.png")
print("wrote", LOGO / "apps" / "files" / "compare-files-icon-sizes.png")


# Round 2: direction 1 with no writing on the folder, only the aqua card keeps its line, in more yellows


def f1_shades(style):
    g = Grid(N)
    back = "d" if style == "c" else "y"
    rounded(g, 1, 4, 13, 11, back, r=2)
    g.rect(1, 5, 12, 10, "y" if style == "c" else "m")
    rounded(g, 12, 3, 27, 15, "C", r=2)
    g.rect(26, 5, 27, 15, "c")
    g.rect(15, 6, 23, 7, "K")
    rounded(g, 1, 10, 30, 28, "Y", r=2)
    front = [(x, y) for y in range(10, 29) for x in range(1, 31) if g.p[y][x] == "Y"]
    for x, y in front:
        if style == "a":  # flat bands, light at the top
            c = "L" if y <= 11 else "Y" if y <= 19 else "m" if y <= 25 else "y"
        elif style == "b":  # slanted bands at the logo's italic angle
            t = x + K12 * (y - 28) * 2
            c = "L" if t < 8 else "Y" if t < 18 else "m" if t < 26 else "y"
        elif style == "c":  # bevel: lit top and left, shadow right and bottom
            c = "d" if y >= 27 or x >= 29 else "y" if y >= 25 or x >= 27 else "L" if y <= 11 or x <= 2 else "Y"
        else:  # soft fade, checkered where two shades meet
            steps = "LYmy"
            i, part = divmod(y - 10, 5)
            c = steps[min(3, i + (part == 4 and (x + y) % 2))]
        g.px(x, y, c)
    g.dissolve(lambda x, y: x + y >= 47, lambda x, y: (x + y - 47) / 11, 11, keep="K")
    return g


drafts = [("PDF (done)", (LOGO / "pdf32.txt").read_text()), ("1 as before", f1().text())] + [
    (name, f1_shades(s).text()) for s, name in (("a", "1a flat bands"), ("b", "1b slanted bands"), ("c", "1c bevel"), ("d", "1d soft fade"))]
sheet = Image.new("RGB", (pad + len(drafts) * (tile + pad), pad + lab + 2 * (tile + 4) + 40 + pad), (0x50, 0x50, 0x50))
d = ImageDraw.Draw(sheet)
for i, (name, text) in enumerate(drafts):
    pic, x = render(text), pad + i * (tile + pad)
    d.text((x, pad), name, fill=(255, 255, 255))
    for r, bg in enumerate(((0x20, 0x20, 0x20), (0xF3, 0xF3, 0xF3))):
        box = Image.new("RGBA", (tile, tile), bg + (255,))
        box.alpha_composite(pic.resize((tile, tile), Image.NEAREST))
        sheet.paste(box.convert("RGB"), (x, pad + lab + r * (tile + 4)))
    small = Image.new("RGBA", (tile, 40), (0x20, 0x20, 0x20, 255))
    small.alpha_composite(pic, ((tile - N) // 2, 4))
    sheet.paste(small.convert("RGB"), (x, pad + lab + 2 * (tile + 4)))
sheet.save(LOGO / "apps" / "files" / "compare-files-1-shades.png")
