# Balanced Azaro wordmark drafts: the AZ pixels are the real logo's, only "aro" is redrawn big. brand/logo is untouched
import importlib.util
from pathlib import Path
from PIL import Image, ImageDraw, ImageFont

HERE = Path(__file__).parent
spec = importlib.util.spec_from_file_location("pixel_logo", HERE.parent / "pixel-logo.py")
pl = importlib.util.module_from_spec(spec)
spec.loader.exec_module(pl)
C, Y, R, K = pl.AQUA, pl.YELLOW, pl.RED, pl.BLACK

az = pl.az_only(pl.pixel_grid(96, bar=False, shape=pl.ITALICS["italic"])).convert("RGB")
az = az.crop(az.getbbox())
W, H = az.size
cyan = [y for y in range(H) if any(az.getpixel((x, y)) == C for x in range(W))]
TOP, BASE = cyan[0], cyan[-1]           # the Z's height, "aro" stands exactly as tall
h, t, slant = BASE - TOP + 1, 5, 0.42
w = round(h * 0.72)


def shapes(ch, upper):
    """(solid, holes) in a w x h box"""
    bowl = [(3, 0), (w - 3, 0), (w, 3), (w, h - 4), (w - 3, h - 1), (3, h - 1), (0, h - 4), (0, 3)]
    inner = [(t, t), (w - t, t), (w - t, h - 1 - t), (t, h - 1 - t)]
    if ch == "o":
        return [bowl], [inner]
    if ch == "a":
        if upper:
            return ([[(0, h - 1), (0, 5), (4, 0), (w - 4, 0), (w, 5), (w, h - 1), (w - t, h - 1), (w - t, h - 6), (t, h - 6), (t, h - 1)]],
                    [[(t, t), (w - t, t), (w - t, h - 11), (t, h - 11)]])
        mid = h // 2 - 3
        return ([[(1, 0), (w - 3, 0), (w, 3), (w, h - 1), (w - t, h - 1), (w - t, t), (1, t)],
                 [(2, mid), (w - 1, mid), (w - 1, h - 1), (2, h - 1), (0, h - 3), (0, mid + 2)]],
                [[(t, mid + 4), (w - t - 1, mid + 4), (w - t - 1, h - 1 - 4), (t, h - 1 - 4)]])
    if upper:
        m = h // 2 + 1
        return ([[(0, 0), (w - 3, 0), (w, 3), (w, m - 3), (w - 3, m), (0, m)], [(0, 0), (t - 1, 0), (t - 1, h - 1), (0, h - 1)],
                 [(w // 2 - 2, m), (w // 2 + 4, m), (w, h - 1), (w - t - 1, h - 1)]],
                [[(t, t), (w - t, t), (w - t, m - t), (t, m - t)]])
    return [[(0, 0), (t - 1, 0), (t - 1, h - 1), (0, h - 1)], [(0, 3), (4, 0), (w - 4, 0), (w - 4, t - 1), (6, t - 1), (t - 1, 8)]], []


def wordmark(upper=False, short_a=False):
    left = az
    if short_a:  # drop every second row above the crossbar, so the peak no longer towers
        rows = [y for y in range(H) if y >= TOP or y % 2 == 0]
        left = Image.new("RGB", (W, len(rows)))
        for i, y in enumerate(rows):
            left.paste(az.crop((0, y, W, y + 1)), (0, i))
    base = left.height - 1
    top = base - h + 1
    step = w + 3
    out = Image.new("RGB", (W + step * 3 + int(h * slant) + 22, left.height))
    out.paste(left, (0, 0))
    d = ImageDraw.Draw(out)
    for i, ch in enumerate("aro"):
        x = W - 3 + i * step
        solid, holes = shapes(ch, upper)
        for polys, colour in ((solid, C), (holes, K)):
            for p in polys:
                d.polygon([(x + px + (h - 1 - py) * slant, top + py) for px, py in p], fill=colour)
    # the red dissolve leaves from the end of the word
    end = W - 3 + 3 * step
    for dx, dy, s, c in ((0, -4, 3, R), (2, -9, 2, R), (4, -2, 2, C), (5, -14, 1, R), (6, -7, 2, R), (9, -1, 1, R), (9, -11, 1, C), (12, -5, 1, R), (14, -15, 1, R), (16, -9, 1, R)):
        x, y = end + dx + 2, base + dy
        d.rectangle([x, y, x + s - 1, y + s - 1], fill=c)
    return out


def current():
    word = pl.pixel_grid(96, bar=False, shape=pl.ITALICS["italic"]).copy()
    pl.dissolve(word, **pl.DISSOLVES["line"])
    return word.convert("RGB")


rows = (("Now", current()), ("A  big lowercase", wordmark()), ("B  big capitals", wordmark(upper=True)), ("C  shorter A", wordmark(short_a=True)))
K8, CW = 8, 1200
font = ImageFont.truetype("C:/Windows/Fonts/segoeui.ttf", 30)
sheet = Image.new("RGB", (CW * 2 + 20, 2 * 420 + 20), (60, 60, 60))
for n, (name, img) in enumerate(rows):
    big = img.resize((img.width * K8, img.height * K8), Image.NEAREST)
    cell = Image.new("RGB", (CW, 420), "black")
    ImageDraw.Draw(cell).text((20, 8), name, font=font, fill=(235, 235, 235))
    cell.paste(big, ((CW - big.width) // 2, 64 + (336 - big.height) // 2))
    sheet.paste(cell, ((n % 2) * (CW + 20), (n // 2) * 440))
sheet.save(HERE / "balanced.png")
print(W, H, TOP, BASE, [r[1].size for r in rows])
