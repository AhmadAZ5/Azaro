# Run: python brand/pdf-icon/pdf-depth.py   shades the flat page grids into the Reader icon grids brand/logo/pdf<size>.txt
# and the .pdf file icon grids brand/logo/pdffile<size>.txt
# and writes compare-pdf-depth-final.png. Run it after pdf-icon.py, before logo/make-logo.py. The shape never changes, only shades
from pathlib import Path
from PIL import Image, ImageDraw, ImageFont

HERE = Path(__file__).parent
LOGO = HERE.parent / "logo"
PAL = {".": None, "K": (0, 0, 0), "R": (255, 77, 94),
       "L": (0xFF, 0xFB, 0x8F), "Y": (255, 246, 1), "y": (0xD9, 0xA4, 0x00), "d": (0xA8, 0x7B, 0x00),
       "A": (160, 255, 249), "C": (0, 241, 231), "c": (0x00, 0xA8, 0xA2), "e": (0x00, 0x70, 0x6C)}
AQUA, YELLOW = "ACce", "LYyd"  # light to dark


def load(n, kind="page"):
    """The flat grid pdf-icon.py draws: "page" is the app, "file" the documents"""
    return [list(r) for r in (HERE / f"{kind}{n}.txt").read_text().split()]


def solid(g):
    """The page itself: pixels joined to the top left of the shape. The flying dissolve pixels stay flat"""
    n = len(g)
    start = next((x, y) for y in range(n) for x in range(n) if g[y][x] != ".")
    seen, todo = {start}, [start]
    while todo:
        x, y = todo.pop()
        for a, b in ((x + 1, y), (x - 1, y), (x, y + 1), (x, y - 1)):
            if 0 <= a < n and 0 <= b < n and g[b][a] not in ".R" and (a, b) not in seen:
                seen.add((a, b))
                todo.append((a, b))
    return seen


def ramp(ch):
    return AQUA if ch in "Cc" else YELLOW if ch in "Yy" else None


def bevel(g):
    """Pale on top and left, darker on the right, darkest underneath"""
    page, out = solid(g), [row[:] for row in g]
    for x, y in page:
        r = ramp(g[y][x])
        if not r:
            continue
        if (x, y + 1) not in page:
            out[y][x] = r[3]
        elif (x + 1, y) not in page:
            out[y][x] = r[2]
        elif (x, y - 1) not in page or (x - 1, y) not in page:
            out[y][x] = r[0]
    return out


def raised(g):
    """Bevel, plus the A, the band and the folded corner cast a shadow on the page"""
    out, page, n = bevel(g), solid(g), len(g)
    step = max(1, n // 24)
    for x, y in page:
        if g[y][x] not in "Cc":
            continue
        for k in range(1, step + 1):
            a, b = x - k, y - k
            if a >= 0 and b >= 0 and g[b][a] in "KYy":
                out[y][x] = "e" if k == 1 else "c"
                break
    # letters and fold get an edge of their own
    for x, y in page:
        if g[y][x] in "Yy":
            if y + 1 < n and g[y + 1][x] not in "Yy":
                out[y][x] = "d"
            elif y and g[y - 1][x] not in "Yy":
                out[y][x] = "L"
    return out


def picture(g):
    n = len(g)
    img = Image.new("RGBA", (n, n), (0, 0, 0, 0))
    img.putdata([(0, 0, 0, 0) if PAL[c] is None else PAL[c] + (255,) for row in g for c in row])
    return img


def lit(g, out):
    """The light falls from the top left: pale corner, dark far corner, checkered in between. Only plain aqua is touched"""
    n = len(g)
    for x, y in solid(g):
        if out[y][x] != "C":
            continue
        t, check = (x + y) / (2 * n), (x + y) % 2 == 0
        if t < 0.22 or (t < 0.30 and check):
            out[y][x] = "A"
        elif t > 0.68 or (t > 0.60 and check):
            out[y][x] = "c"
    return out


def shade(g):
    # under 30 px the shadows and the checkers turn into noise
    return lit(g, raised(g)) if len(g) >= 30 else bevel(g)


SIZES = (16, 20, 24, 30, 32, 36, 40, 48)
for n in SIZES:
    for kind, name in (("page", "pdf"), ("file", "pdffile")):
        made = shade(load(n, kind))
        assert [[c == "." for c in r] for r in made] == [[c == "." for c in r] for r in load(n, kind)], "the shape changed"
        (LOGO / f"{name}{n}.txt").write_text("".join("".join(r) + chr(10) for r in made))

BIG, PAD = 384, 24
sheet = Image.new("RGB", (PAD + 2 * (BIG + PAD), 2 * BIG + 200), (0x50, 0x50, 0x50))
draw = ImageDraw.Draw(sheet)
font = ImageFont.load_default(28)
for i, (name, make) in enumerate((("before", lambda g: g), ("now", shade))):
    x = PAD + i * (BIG + PAD)
    draw.text((x, 8), name, fill=(255, 255, 255), font=font)
    for row, bg in enumerate(((0x20, 0x20, 0x20), (0xF3, 0xF3, 0xF3))):
        box = Image.new("RGBA", (BIG, BIG), bg + (255,))
        box.alpha_composite(picture(make(load(48))).resize((BIG, BIG), Image.NEAREST))
        sheet.paste(box.convert("RGB"), (x, 48 + row * (BIG + PAD)))
    # true sizes, the way the taskbar shows them
    for k, n in enumerate((48, 32, 24, 16)):
        small = Image.new("RGBA", (64, 64), (0x20, 0x20, 0x20, 255))
        small.alpha_composite(picture(make(load(n))), ((64 - n) // 2, (64 - n) // 2))
        sheet.paste(small.convert("RGB"), (x + 30 + k * 84, 2 * BIG + 110))
sheet.save(HERE / "compare-pdf-depth-final.png")
print("shaded", len(SIZES), "grids")
