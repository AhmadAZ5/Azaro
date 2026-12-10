# Run: python brand/app-icons/voice-icons.py
# Draws 4 Azaro Voice icon directions at 32 px and writes brand/app-icons/compare-voice-icons.png
import random
from pathlib import Path
from PIL import Image, ImageDraw

HERE = Path(__file__).parent
LOGO = HERE.parent / "logo"
N = 32

SHAPE = {
    ".": (0, 0, 0, 0),
    "K": (0, 0, 0, 255),
    "Y": (0xFF, 0xF6, 0x01, 255),
    "y": (0xD9, 0xA4, 0x00, 255),
    "L": (0xFF, 0xFB, 0x8F, 255),
    "d": (0xA8, 0x7B, 0x00, 255),
    "C": (0x00, 0xF1, 0xE7, 255),
    "c": (0x00, 0xA8, 0xA2, 255),
    "A": (0xA0, 0xFF, 0xF9, 255),
    "R": (0xFF, 0x4D, 0x5E, 255),
}


class Grid:
    def __init__(self, n=N):
        self.n, self.p = n, [["."] * n for _ in range(n)]

    def px(self, x, y, c):
        if 0 <= x < self.n and 0 <= y < self.n:
            self.p[y][x] = c

    def shape(self, inside, c):
        for y in range(self.n):
            for x in range(self.n):
                if inside(x, y):
                    self.p[y][x] = c

    def pill(self, x0, y0, x1, y1, c, r):
        def inside(x, y):
            if not (x0 <= x <= x1 and y0 <= y <= y1):
                return False
            cx = min(max(x, x0 + r), x1 - r)
            cy = min(max(y, y0 + r), y1 - r)
            return (x - cx) ** 2 + (y - cy) ** 2 <= r * r + r * 0.6

        self.shape(inside, c)

    def bevel(self, face, light, dark, e=2):
        """Lit top and left, shadow right and bottom, like the Files folder"""
        old = [row[:] for row in self.p]
        solid = lambda x, y: 0 <= x < self.n and 0 <= y < self.n and old[y][x] == face
        for y in range(self.n):
            for x in range(self.n):
                if not solid(x, y):
                    continue
                if not all(solid(x + i, y) and solid(x, y + i) for i in range(1, e + 1)):
                    self.p[y][x] = dark
                elif not (solid(x - 1, y) and solid(x, y - 1)):
                    self.p[y][x] = light

    def dissolve(self, at, span, seed, keep="K", red_mix=0.45, step=2):
        rnd = random.Random(seed)
        gone = [(x, y, self.p[y][x]) for y in range(self.n) for x in range(self.n)
                if self.p[y][x] not in "." + keep and x + y >= at]
        for x, y, _ in gone:
            self.p[y][x] = "."
        for x, y, c in gone:
            t = min(1.0, max(0.0, (x + y - at) / span))
            if rnd.random() < 0.9 * (1 - t) ** 1.4:
                nx, ny = x + step * rnd.randint(0, 1), y + step * rnd.randint(0, 1)
                if 0 <= nx < self.n and 0 <= ny < self.n and self.p[ny][nx] == ".":
                    self.p[ny][nx] = "R" if rnd.random() < red_mix + 0.4 * t else c

    def text(self):
        return "\n".join("".join(r) for r in self.p) + "\n"


def holder(g, c, dark):
    """The U under a microphone, with its stem and foot"""
    ring = lambda x, y: y >= 14 and 8.6 ** 2 <= (x - 15.5) ** 2 + (y - 14) ** 2 <= 11.6 ** 2
    g.shape(ring, c)
    g.pill(14, 25, 17, 29, c, 0)
    g.pill(9, 28, 22, 30, c, 1)
    g.pill(9, 30, 22, 30, dark, 0)


# 1: Yellow microphone on an aqua holder
def v1():
    g = Grid()
    holder(g, "C", "c")
    g.pill(10, 1, 21, 20, "Y", 5)
    g.bevel("Y", "L", "y")
    for y in (7, 11):
        g.pill(13, y, 18, y + 1, "K", 0)
    g.dissolve(47, 9, 5)
    return g


# 2: The sound bars from the talking bar, yellow and aqua taking turns
def v2():
    g = Grid()
    for i, (x, half) in enumerate(((1, 5), (7, 10), (13, 15), (19, 9), (25, 12))):
        face, light, dark = ("Y", "L", "y") if i % 2 == 0 else ("C", "A", "c")
        g.pill(x, 16 - half, x + 4, 15 + half, face, 2)
        g.bevel(face, light, dark, e=1)
    g.dissolve(45, 11, 8)
    return g


# 3: Speech bubble with the sound bars cut out of it
def v3():
    g = Grid()
    g.pill(1, 3, 30, 24, "Y", 6)
    for row, x in enumerate(range(7, 3, -1)):
        g.pill(x, 25 + row, x + 6 - row * 2 if row < 3 else x + 1, 25 + row, "Y", 0)
    g.bevel("Y", "L", "y")
    for x, half in ((7, 2), (11, 5), (15, 7), (19, 4), (23, 2)):
        g.pill(x, 13 - half, x + 1, 13 + half, "K", 0)
    g.dissolve(46, 11, 3)
    return g


# 4: Speak and it types: aqua microphone next to a yellow text cursor
def v4():
    g = Grid()
    g.shape(lambda x, y: y >= 13 and 6.2 ** 2 <= (x - 9.5) ** 2 + (y - 13) ** 2 <= 8.8 ** 2, "C")
    g.pill(8, 21, 11, 28, "C", 0)
    g.pill(4, 27, 15, 29, "C", 1)
    g.pill(5, 3, 14, 18, "C", 4)
    g.bevel("C", "A", "c", e=1)
    g.pill(23, 4, 25, 28, "Y", 0)
    for y in (3, 27):
        g.pill(20, y, 28, y + 2, "Y", 0)
    g.bevel("Y", "L", "y", e=1)
    g.dissolve(50, 8, 9)
    return g


def render(text):
    rows = text.strip().splitlines()
    out = Image.new("RGBA", (len(rows[0]), len(rows)))
    for y, row in enumerate(rows):
        for x, ch in enumerate(row):
            out.putpixel((x, y), SHAPE.get(ch, SHAPE["."]))
    return out


def done(path):
    """An icon that already ships, taken from its own .ico so its colours are exact"""
    ico = Image.open(path)
    ico.size = (32, 32)
    return ico.convert("RGBA")


IDEAS = [("1 microphone", v1), ("2 sound bars", v2), ("3 speech bubble", v3), ("4 mic + cursor", v4)]
ROWS = [
    ("Azaro apps (done)", [(n, done(LOGO / "apps" / d / f"azaro-{d}.ico"))
                           for n, d in (("Reader", "pdf"), ("Terminal", "terminal"), ("Code", "code"), ("Files", "files"))]),
    ("Azaro Voice (pick 1, 2, 3 or 4)", []),
]
for i, (name, fn) in enumerate(IDEAS):
    text = fn().text()
    (HERE / f"voice-{i + 1}.txt").write_text(text)
    ROWS[1][1].append((name, render(text)))

k, pad, lab = 6, 20, 18
tile = N * k
block = 24 + lab + 2 * (tile + 4) + 40 + pad
sheet = Image.new("RGB", (pad + 4 * (tile + pad), pad + 2 * block), (0x50, 0x50, 0x50))
d = ImageDraw.Draw(sheet)
for row, (title, items) in enumerate(ROWS):
    top = pad + row * block
    d.text((pad, top), title, fill=(255, 255, 255))
    for i, (name, pic) in enumerate(items):
        x = pad + i * (tile + pad)
        d.text((x, top + 24), name, fill=(255, 255, 255))
        for r, bg in enumerate(((0x20, 0x20, 0x20), (0xF3, 0xF3, 0xF3))):
            box = Image.new("RGBA", (tile, tile), bg + (255,))
            box.alpha_composite(pic.resize((tile, tile), Image.NEAREST))
            sheet.paste(box.convert("RGB"), (x, top + 24 + lab + r * (tile + 4)))
        small = Image.new("RGBA", (tile, 40), (0x20, 0x20, 0x20, 255))
        small.alpha_composite(pic, ((tile - N) // 2, 4))
        sheet.paste(small.convert("RGB"), (x, top + 24 + lab + 2 * (tile + 4)))

out = HERE / "compare-voice-icons.png"
try:
    sheet.save(out)
    print("wrote", out)
except OSError as e:  # an image viewer holding the sheet must not stop the icon from being drawn
    print("sheet not rewritten:", e)


# The picked icon (2, sound bars) drawn natively at every size Windows asks for, into brand/logo/apps/voice where make-logo.py reads it
def voice_at(n):
    s = n / N
    rnd = lambda v: int(v + 0.5)
    gap = 2 if n >= 40 else 1
    w = (n - 4 * gap) // 5
    left = (n - 5 * w - 4 * gap) // 2
    e, step = max(1, rnd(s)), max(1, rnd(2 * s))
    g = Grid(n)
    for i, h in enumerate((5, 10, 15, 9, 12)):
        face, light, dark = ("Y", "L", "y") if i % 2 == 0 else ("C", "A", "c")
        x, half = left + i * (w + gap), rnd(h * s)
        g.pill(x, n // 2 - half, x + w - 1, n // 2 - 1 + half, face, min(rnd(2 * s), (w - 1) // 2))
        if w >= 3:  # thinner bars would be all edge
            g.bevel(face, light, dark, e=e)
    g.dissolve(rnd(45 * s), max(1, rnd(11 * s)), 8, step=step)
    return g


SIZES = (16, 20, 24, 30, 32, 36, 40, 48)
OUT = LOGO / "apps" / "voice"
OUT.mkdir(parents=True, exist_ok=True)
strip = Image.new("RGB", (20 + sum(n * 4 + 20 for n in SIZES), 2 * (48 * 4 + 20) + 80), (0x50, 0x50, 0x50))
x = 20
for n in SIZES:
    text = voice_at(n).text()
    assert len(text.split()) == n and all(len(r) == n for r in text.split())
    (OUT / f"voice{n}.txt").write_text(text)
    pic = render(text)
    for r, bg in enumerate(((0x20, 0x20, 0x20), (0xF3, 0xF3, 0xF3))):
        box = Image.new("RGBA", (n * 4, n * 4), bg + (255,))
        box.alpha_composite(pic.resize((n * 4, n * 4), Image.NEAREST))
        strip.paste(box.convert("RGB"), (x, 20 + r * (48 * 4 + 20)))
    small = Image.new("RGBA", (n + 8, n + 8), (0x20, 0x20, 0x20, 255))
    small.alpha_composite(pic, (4, 4))
    strip.paste(small.convert("RGB"), (x, 2 * (48 * 4 + 20) + 10))
    x += n * 4 + 20
assert voice_at(N).text() == v2().text(), "the 32 px icon must be the picked draft"
strip.save(OUT / "compare-voice-icon-sizes.png")
print("wrote", OUT)
