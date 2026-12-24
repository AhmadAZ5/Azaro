# Original Azaro emblems: one mirrored crest, blade tips, flat colour. Drafts only
from pathlib import Path
from PIL import Image, ImageDraw, ImageFont, ImageOps

HERE = Path(__file__).parent
N = 1600          # drawn large and shrunk, for smooth edges
W, Y = (240, 240, 240), (255, 246, 1)


def path(start, *segments):
    """segments: (x, y) is a straight line, ((c1), (c2), (end)) a curve. In a 100 x 100 box"""
    points, at = [start], start
    for s in segments:
        if isinstance(s[0], tuple):
            a, b, end = s
            for i in range(1, 41):
                t, u = i / 40, 1 - i / 40
                points.append(tuple(u**3 * at[k] + 3 * u * u * t * a[k] + 3 * u * t * t * b[k] + t**3 * end[k] for k in (0, 1)))
        else:
            end = s
            points.append(end)
        at = end
    return points


def emblem(fills, mirrored=(), cuts=()):
    m = Image.new("L", (N, N))
    d = ImageDraw.Draw(m)
    px = lambda p, flip: [((100 - x if flip else x) * N / 100, y * N / 100) for x, y in p]
    for p in mirrored:
        d.polygon(px(p, False), fill=255)
        d.polygon(px(p, True), fill=255)
    for p in fills:
        d.polygon(px(p, False), fill=255)
    for p in cuts:
        d.polygon(px(p, False), fill=0)
    return m


# 1: two curved blades make the A, the Z is its crossbar
blade = path((50, 3), ((44, 24), (30, 52), (6, 82)), ((16, 79), (24, 80), (31, 86)), ((31, 76), (27, 72), (22, 71)), ((35, 56), (45, 40), (50, 24)))
z_bar = path((30, 54), (71, 54), (68, 59), (43, 76), (66, 76), (78, 72), (70, 83), (27, 83), (31, 78), (56, 61), (37, 61), (24, 66))
one = emblem([z_bar], mirrored=[blade])

# 2: the A above, and under it a sweeping guard that ends in points
peak = path((50, 2), ((58, 22), (70, 46), (90, 68)), ((80, 64), (70, 65), (64, 70)), ((60, 54), (55, 40), (50, 28)), ((45, 40), (40, 54), (36, 70)), ((30, 65), (20, 64), (10, 68)), ((30, 46), (42, 22), (50, 2)))
guard = path((6, 76), ((30, 70), (40, 78), (50, 88)), ((60, 78), (70, 70), (94, 76)), ((76, 80), (62, 86), (50, 99)), ((38, 86), (24, 80), (6, 76)))
spark = path((40, 48), (64, 48), (47, 66), (60, 66), (58, 72), (36, 72), (53, 54), (42, 54))
two = emblem([peak, guard, spark])

# 3: a solid shield-like A with a whole Z cut clean out of it
body = path((50, 2), ((60, 26), (74, 56), (97, 92)), ((76, 82), (62, 84), (50, 98)), ((38, 84), (24, 82), (3, 92)), ((26, 56), (40, 26), (50, 2)))
z_cut = path((33, 45), (70, 45), (68, 51), (46, 68), (66, 68), (71, 74), (28, 74), (31, 69), (54, 52), (36, 52))
three = emblem([body], cuts=[z_cut])


def tinted(mask, colour, size, back=(0, 0, 0)):
    out = Image.new("RGB", (size, size), back)
    out.paste(Image.new("RGB", (size, size), colour), (0, 0), mask.resize((size, size), Image.LANCZOS))
    return out


font = ImageFont.truetype("C:/Windows/Fonts/segoeui.ttf", 30)
big = ImageFont.truetype("C:/Windows/Fonts/segoeui.ttf", 60)
sheet = Image.new("RGB", (2440, 960), (60, 60, 60))
for n, (title, mask) in enumerate((("1  Blades", one), ("2  Guard", two), ("3  Cut", three))):
    cell = Image.new("RGB", (800, 960), "black")
    d = ImageDraw.Draw(cell)
    d.text((24, 12), title, font=font, fill=W)
    cell.paste(tinted(mask, W, 520), (140, 70))
    x = 400 - (sum(d.textlength(c, font=big) for c in "AZARO") + 4 * 34) / 2
    for c in "AZARO":
        d.text((x, 610), c, font=big, fill=W)
        x += d.textlength(c, font=big) + 34
    cell.paste(tinted(mask, Y, 150), (130, 750))
    cell.paste(tinted(mask, (0, 0, 0), 150, (255, 255, 255)), (320, 750))
    for i, px in enumerate((64, 32, 16)):
        cell.paste(tinted(mask, W, px), (510 + i * 90, 825 - px // 2))
    sheet.paste(cell, (n * 820, 0))
sheet.save(HERE / "crest.png")
