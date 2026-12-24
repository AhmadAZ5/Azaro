# Four fresh Azaro wordmark drafts on one sheet. Drafts only, brand/logo is untouched
import random
from pathlib import Path
from PIL import Image, ImageChops, ImageDraw, ImageFont

Y, C, R, W = (255, 246, 1), (0, 241, 231), (255, 77, 94), (235, 235, 235)
S = 20  # letter height in units


def letter(ch, t):
    """(solid polygons, holes) of one capital in a box as tall as S, t is the stroke"""
    w = 16
    if ch == "A":
        return w, [[(0, S), (6, 0), (10, 0), (16, S), (16 - t, S), (8, t + 1), (t, S)], [(4, 11), (12, 11), (13, 11 + t - 1), (3, 11 + t - 1)]], []
    if ch == "Z":
        return w, [[(0, 0), (w, 0), (w, t), (t + 2, S - t), (w, S - t), (w, S), (0, S), (0, S - t), (w - t - 2, t), (0, t)]], []
    if ch == "R":
        return w, [[(0, 0), (w - 3, 0), (w, 3), (w, 9), (w - 3, 12), (0, 12)], [(0, 0), (t, 0), (t, S), (0, S)], [(6, 11), (6 + t + 1, 11), (w, S), (w - t - 1, S)]], [[(t, t), (w - t, t), (w - t, 12 - t), (t, 12 - t)]]
    return w, [[(4, 0), (w - 4, 0), (w, 4), (w, S - 4), (w - 4, S), (4, S), (0, S - 4), (0, 4)]], [[(t + 1, t), (w - t - 1, t), (w - t, t + 1), (w - t, S - t - 1), (w - t - 1, S - t), (t + 1, S - t), (t, S - t - 1), (t, t + 1)]]


def word(text="AZARO", t=4, k=2, slant=0.0, gap=3):
    """one mask per letter, all on the same canvas. k is pixels per unit"""
    pad = int(S * k * slant) + 2
    width = (16 + gap) * len(text) * k + pad + 4
    masks, x = [], 2
    for ch in text:
        w, solid, holes = letter(ch, t)
        m = Image.new("1", (width, S * k + 1), 0)
        d = ImageDraw.Draw(m)
        for polys, fill in ((solid, 1), (holes, 0)):
            for p in polys:
                d.polygon([(x + px * k + (S - py) * k * slant, py * k) for px, py in p], fill=fill)
        masks.append(m)
        x += (w + gap) * k
    return masks


def paint(canvas, mask, colour, at):
    canvas.paste(Image.new("RGB", mask.size, colour), at, mask)


def dissolve(canvas, box, colour, n, seed):
    """pixels breaking off to the right of box"""
    rnd, d = random.Random(seed), ImageDraw.Draw(canvas)
    x0, y0, x1, y1 = box
    for _ in range(n):
        x, y = x0 + int(rnd.random() ** 1.7 * (x1 - x0)), rnd.randint(y0, y1)
        size = 2 if x < x0 + (x1 - x0) / 3 else 1
        d.rectangle([x, y, x + size - 1, y + size - 1], fill=colour)


def blade():
    img = Image.new("RGB", (240, 80), "black")
    masks = word(t=5, slant=0.45, gap=1)
    for i, m in enumerate(masks):
        paint(img, m, Y if i < 2 else C, (20, 18))
    # one clean cut through the whole word
    ImageDraw.Draw(img).line([(14, 46), (226, 30)], fill="black", width=3)
    ImageDraw.Draw(img).line([(22, 46), (90, 41)], fill=R, width=1)
    dissolve(img, (206, 20, 232, 58), R, 60, 1)
    return img


def arcade():
    img = Image.new("RGB", (240, 80), "black")
    masks = word(t=5, gap=2)
    for i, m in enumerate(masks):
        face, side = (Y, (150, 120, 0)) if i < 2 else (C, (0, 110, 112))
        for depth in range(6, 0, -1):
            paint(img, m, R if depth == 6 else side, (24 + depth, 16 + depth))
        paint(img, m, face, (24, 16))
        # a lit top edge, like the Zwake Z
        edge = ImageChops.logical_and(m, ImageChops.invert(ImageChops.offset(m, 0, 2).convert("L")).convert("1"))
        paint(img, edge, (255, 255, 210) if i < 2 else (200, 255, 252), (24, 16))
    return img


def peak():
    img = Image.new("RGB", (240, 80), "black")
    d = ImageDraw.Draw(img)
    # a mountain A with a Z cut out of it
    d.polygon([(8, 66), (40, 8), (72, 66)], fill=Y)
    d.polygon([(27, 36), (55, 36), (55, 42), (38, 55), (60, 55), (64, 62), (24, 62), (24, 55), (41, 42), (27, 42)], fill="black")
    d.polygon([(30, 38), (52, 38), (52, 41), (34, 56), (58, 56), (60, 60), (27, 60), (27, 57), (45, 42), (30, 42)], fill=C)
    dissolve(img, (62, 50, 80, 66), R, 40, 3)
    for i, m in enumerate(word(t=3, k=1, gap=9)):
        paint(img, m, W, (94 + 0, 30))
    d.line([(96, 58), (212, 58)], fill=C, width=1)
    dissolve(img, (212, 57, 232, 60), R, 14, 4)
    return img


def scan():
    img = Image.new("RGB", (240, 80), "black")
    d = ImageDraw.Draw(img)
    for i, m in enumerate(word(t=4, gap=2)):
        # three colour bands and dark scan lines, the bottom slips sideways
        for top, bottom, colour, slip in ((0, 14, Y, 0), (14, 28, C, 0), (28, 41, R, 3)):
            band = m.crop((0, top, m.width, bottom))
            paint(img, band, colour, (20 + slip, 16 + top))
    for y in range(18, 58, 4):
        d.line([(0, y), (240, y)], fill="black")
    d.rectangle([222, 48, 232, 56], fill=C)  # the terminal cursor
    return img


sheet = Image.new("RGB", (240 * 8, (80 * 8 + 70) * 2), (40, 40, 40))
sheet = Image.new("RGB", (240 * 5 * 2 + 20, (80 * 5 + 56) * 2 + 20), (60, 60, 60))
draw = ImageDraw.Draw(sheet)
font = ImageFont.truetype("C:/Windows/Fonts/segoeui.ttf", 30)
for n, (name, make) in enumerate((("1  Blade", blade), ("2  Arcade", arcade), ("3  Peak", peak), ("4  Scan", scan))):
    x, y = (n % 2) * (1200 + 20), (n // 2) * (456 + 20)
    draw.rectangle([x, y, x + 1199, y + 55], fill="black")
    draw.text((x + 20, y + 8), name, font=font, fill=W)
    sheet.paste(make().resize((1200, 400), Image.NEAREST), (x, y + 56))
sheet.save(Path(__file__).with_name("fresh-ideas.png"))
