# Three idea-led marks, each one unbroken shape. Drafts only, brand/logo is untouched
import importlib.util
from pathlib import Path
from PIL import Image, ImageDraw, ImageFont

HERE = Path(__file__).parent
spec = importlib.util.spec_from_file_location("fresh", HERE / "fresh-ideas.py")
fresh = importlib.util.module_from_spec(spec)
spec.loader.exec_module(fresh)
Y, C, R, K, W = (255, 246, 1), (0, 241, 231), (255, 77, 94), (0, 0, 0), (235, 235, 235)
# face: (light edge, wall)
TONE = {Y: ((255, 253, 176), (150, 112, 0)), C: ((180, 255, 250), (0, 104, 101)), R: ((255, 176, 183), (130, 18, 34))}
SIZE = (78, 56)


def draw(parts):
    img = Image.new("RGB", SIZE)
    d = ImageDraw.Draw(img)
    for colour, points in parts:
        d.polygon(points, fill=colour)
    return img


def shaded(img, depth=4, wall=None):
    out = Image.new("RGB", (img.width + depth + 2, img.height + depth + 2))
    src, put = img.load(), out.load()
    inside = lambda x, y: 0 <= x < img.width and 0 <= y < img.height and src[x, y] in TONE
    for step in range(depth, 0, -1):
        for y in range(img.height):
            for x in range(img.width):
                if inside(x, y):
                    put[x + step + 1, y + step + 1] = wall or TONE[src[x, y]][1]
    for y in range(img.height):
        for x in range(img.width):
            if inside(x, y):
                lit = not inside(x, y - 1) or not inside(x - 1, y)
                put[x + 1, y + 1] = TONE[src[x, y]][0] if lit else src[x, y]
    return out


# 1: one line writes both letters: up the A, along the top of the Z, down, and out
one_stroke = draw([
    (Y, [(2, 52), (22, 2), (36, 2), (16, 52)]),
    (C, [(30, 2), (72, 2), (72, 14), (46, 41), (74, 41), (74, 52), (30, 52), (30, 41), (55, 14), (30, 14)]),
    (R, [(13, 30), (30, 30), (26, 40), (9, 40)]),
])

# 2: a Z, and one extra leg turns it into an A
one_leg = draw([
    (C, [(6, 2), (48, 2), (48, 13), (22, 41), (46, 41), (46, 52), (6, 52), (6, 41), (32, 13), (6, 13)]),
    (Y, [(40, 2), (52, 2), (74, 52), (59, 52)]),
])

# 3: a solid Z with an A cut out of its middle
hidden_a = draw([
    (Y, [(6, 2), (72, 2), (72, 15), (44, 39), (72, 39), (72, 52), (6, 52), (6, 39), (34, 15), (6, 15)]),
    (K, [(39, 13), (53, 39), (46, 39), (43, 33), (35, 33), (32, 39), (25, 39)]),
    (R, [(39, 22), (42, 28), (36, 28)]),
])


def name_under(mark):
    """the mark with AZARO spaced under it"""
    masks = fresh.word(t=3, k=1, gap=6)
    text = Image.new("RGB", masks[0].size)
    for m in masks:
        text.paste(Image.new("RGB", m.size, W), (0, 0), m)
    text = text.crop(text.getbbox())
    mark = mark.crop(mark.getbbox())
    out = Image.new("RGB", (max(mark.width, text.width), mark.height + text.height + 8))
    out.paste(mark, ((out.width - mark.width) // 2, 0))
    out.paste(text, ((out.width - text.width) // 2, mark.height + 8))
    return out


rows = (("1  One stroke", one_stroke), ("2  Z plus one leg", one_leg), ("3  A inside the Z", hidden_a))
font = ImageFont.truetype("C:/Windows/Fonts/segoeui.ttf", 30)
CW, CH = 800, 900
sheet = Image.new("RGB", (CW * 3 + 40, CH), (60, 60, 60))
for n, (title, mark) in enumerate(rows):
    cell = Image.new("RGB", (CW, CH), "black")
    d = ImageDraw.Draw(cell)
    d.text((24, 12), title, font=font, fill=W)
    full = name_under(shaded(mark))
    k = min((CW - 80) // full.width, 600 // full.height)
    big = full.resize((full.width * k, full.height * k), Image.NEAREST)
    cell.paste(big, ((CW - big.width) // 2, 80))
    # how it reads as a small icon
    flat = mark.crop(mark.getbbox())
    side = max(flat.size) + 8
    icon = Image.new("RGB", (side, side))
    icon.paste(flat, ((side - flat.width) // 2, (side - flat.height) // 2))
    d.text((24, 770), "small icon", font=font, fill=(150, 150, 150))
    for i, px in enumerate((96, 48, 32)):
        cell.paste(icon.resize((px, px), Image.LANCZOS), (220 + i * 130, 790 - px // 2))
    sheet.paste(cell, (n * (CW + 20), 0))
sheet.save(HERE / "ideas.png")
