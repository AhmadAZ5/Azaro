# Run: python zwake-icon.py   writes the Azaro Zwake icon: a grid and a PNG per size, azaro-zwake.ico and sizes.png
import math
from pathlib import Path
from PIL import Image, ImageDraw

HERE = Path(__file__).parent
BRAND = HERE.parents[3] / "brand"
# only the top of pdf-icon.py (palette and Grid): running the whole file rewrites brand sheets
exec((BRAND / "pdf-icon" / "pdf-icon.py").read_text().split("def page(n)")[0].replace("HERE = Path(__file__).parent", ""))
SHAPE = {".": (0, 0, 0, 0), "R": COL["R"] + (255,),
         "W": (255, 251, 160, 255), "Y": COL["Y"] + (255,), "y": (0xD9, 0xA4, 0x00, 255), "d": (0x9C, 0x74, 0x00, 255),
         "A": (160, 255, 249, 255), "C": COL["C"] + (255,), "c": (0x00, 0xA8, 0xA2, 255), "e": (0x00, 0x70, 0x6C, 255)}
K12 = math.tan(math.radians(12))
NATIVE = (16, 20, 24, 30, 32, 36, 40, 48)


def poly(g, pts, c):
    m = Image.new("L", (g.n, g.n))
    ImageDraw.Draw(m).polygon(pts, fill=255)
    for y in range(g.n):
        for x in range(g.n):
            if m.getpixel((x, y)):
                g.px(x, y, c)


def wave(g, x0, x1, y, amp, period, thick, c, edge):
    for x in range(x0, x1 + 1):
        top = y + int(math.floor(amp * math.sin(x * 2 * math.pi / period) + 0.5))
        g.rect(x, top, x, top + thick - 1, c)
        g.px(x, top + thick, edge)


def small_waves(g, y0, y1, width):
    """Under 30 px: two flat one pixel waves with an empty row between, anything thicker merges into a blob"""
    for y, start in ((y0, 0), (y1, 1)):
        for x in range(start, width):
            g.px(x, y + (0 if (x - start) % 6 in (2, 3) else 1), "C")
    for x, y, c in ((width + 1, y0, "R"), (width, y1, "C"), (width + 2, y0 + 1, "R"), (width + 1, y1 + 1, "R")):
        g.px(x, y, c)  # a few hand placed pixels so the family's red dissolve survives


def flat(n):
    """Leaning yellow Z with two aqua waves trailing under it into the red dissolve"""
    g = Grid(n)
    if n == 16:  # hand placed, scaling the 32 design down turns the waves to dirt
        g.rect(3, 0, 12, 2, "Y"); g.line(9, 3, 3, 6, "Y", w=3); g.rect(2, 7, 11, 8, "Y"); g.rect(2, 9, 11, 9, "y")
        small_waves(g, 11, 14, 13)
        return g
    s = n / 32
    r = lambda v: int(v * s + 0.5)
    pts = [(3, 1), (23, 1), (23, 6), (11, 15), (21, 15), (21, 19), (1, 19), (1, 15), (14, 6), (3, 6)]
    poly(g, [((x + K12 * (19 - y)) * s, y * s) for x, y in pts], "Y")
    g.rect(r(1), r(19), r(21), r(19), "y")
    if n < 30:
        y0, y1 = {20: (14, 17), 24: (17, 20)}[n]
        small_waves(g, y0, y1, r(22) - 1)
    else:
        wave(g, r(1), r(30), r(22), 1.4 * s, 12 * s, r(2), "C", "c")
        wave(g, r(6), r(30), r(27), 1.4 * s, 12 * s, r(2), "C", "c")
    if n >= 30:
        g.dissolve(lambda x, y: x >= r(22) and y >= r(20), lambda x, y: (x - r(22)) / (9 * s), 2, push=(1, 1), red_mix=0.45)
    return g


def shaded(n):
    """Depth from shades of each colour: pale on top and left, darker on the right, darkest underneath"""
    g = flat(n)
    top, solid = (int(20 * n / 32 + 0.5), int(22 * n / 32 + 0.5)) if n > 16 else (10, 12)

    def ink(x, y):
        return 0 <= x < n and 0 <= y < n and g.p[y][x] in "YyCc"

    out = [row[:] for row in g.p]
    for y in range(n):
        for x in range(n):
            if not ink(x, y) or (y >= top and (x >= solid or n < 30)):  # flying pixels and small waves stay flat
                continue
            z = y < top
            light, base, dark, deep = ("W", "Y", "y", "d") if z else ("A", "C", "c", "e")
            if not ink(x, y + 1):
                out[y][x] = deep if n >= 30 else dark
            elif not ink(x + 1, y) or (n >= 30 and z and (not ink(x, y + 2) or not ink(x + 2, y))):
                out[y][x] = dark
            elif not ink(x, y - 1) or not ink(x - 1, y):
                out[y][x] = light
            else:
                out[y][x] = base
    g.p = out
    return g


pics = {}
for n in NATIVE:
    text = shaded(n).text()
    assert len(text.split()) == n and all(len(row) == n for row in text.split())
    (HERE / f"zwake{n}.txt").write_text(text)
    pics[n] = Image.new("RGBA", (n, n))
    pics[n].putdata([SHAPE[ch] for row in text.split() for ch in row])
for n in (64, 128, 256):  # whole number scales of 32, anything else blurs the pixels
    pics[n] = pics[32].resize((n, n), Image.NEAREST)
for n, pic in pics.items():
    pic.save(HERE / f"azaro-zwake-{n}.png")
rest = [p for n, p in pics.items() if n != 256]
pics[256].save(HERE / "azaro-zwake.ico", sizes=[(n, n) for n in pics], append_images=rest)
with Image.open(HERE / "azaro-zwake.ico") as ico:
    assert {w for w, _ in ico.info["sizes"]} == set(pics), "a size is missing from the ico"

k_row, pad = 192, 20
sheet = Image.new("RGB", (pad + len(NATIVE) * (k_row + pad), 3 * pad + 2 * k_row + 60), (0x50, 0x50, 0x50))
for i, n in enumerate(NATIVE):
    k = k_row // n
    x = pad + i * (k_row + pad)
    for row, bg in enumerate(((0x20, 0x20, 0x20), (0xF3, 0xF3, 0xF3))):
        box = Image.new("RGBA", (k_row, k_row), bg + (255,))
        box.alpha_composite(pics[n].resize((n * k, n * k), Image.NEAREST), ((k_row - n * k) // 2, (k_row - n * k) // 2))
        sheet.paste(box.convert("RGB"), (x, pad + row * (k_row + pad)))
    true = Image.new("RGBA", (60, 60), (0x20, 0x20, 0x20, 255))
    true.alpha_composite(pics[n], ((60 - n) // 2, (60 - n) // 2))
    sheet.paste(true.convert("RGB"), (x + (k_row - 60) // 2, 3 * pad + 2 * k_row - 10))
sheet.save(HERE / "sizes.png")
print("wrote", len(pics), "sizes, azaro-zwake.ico and sizes.png")
