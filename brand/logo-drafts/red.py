# Version 3 from depth.py with more red, four ways. Drafts only, brand/logo is untouched
import random
from pathlib import Path
from PIL import Image, ImageDraw, ImageFont
import depth as d

HERE = Path(__file__).parent
RED, PINK, BLOOD, DARK = d.TONES[d.pl.RED]
FACE = (RED, PINK, BLOOD, DARK)
base = d.shaded(d.flat(128), 4, gradient=True)


def room(img, left=4, top=4, right=30, bottom=10):
    out = Image.new("RGB", (img.width + left + right, img.height + top + bottom))
    out.paste(img, (left, top))
    return out


def silhouette(img):
    return img.convert("L").point(lambda v: 255 if v else 0)


def red_walls():
    """the side walls turn red, faces stay yellow and cyan"""
    saved = dict(d.TONES)
    for k in (d.pl.YELLOW, d.pl.AQUA):
        face, light, mid, deep = saved[k]
        d.TONES[k] = (face, light, mid, deep)
    flat = d.flat(128)
    img = d.shaded(flat, 6, gradient=True)
    d.TONES.update(saved)
    front = d.shaded(flat, 0, gradient=True)
    px, fp = img.load(), front.load()
    walls = {saved[k][2]: BLOOD for k in saved} | {saved[k][3]: DARK for k in saved}
    for y in range(img.height):
        for x in range(img.width):
            covered = x < front.width and y < front.height and fp[x, y] != (0, 0, 0)
            if not covered and px[x, y] in walls:
                px[x, y] = walls[px[x, y]]
    return room(img)


def red_shadow():
    """a hard red shadow thrown behind the whole word"""
    out = room(base)
    shape = silhouette(out)
    back = Image.new("RGB", out.size)
    for step, colour in ((7, DARK), (5, RED)):
        back.paste(colour, (step, step), shape)
    back.paste(out, (0, 0), shape)
    return back


def red_burst():
    """the dissolve grows: red pixels stream off the tail and up to the right"""
    out = room(base, top=8, right=44)
    draw, rnd = ImageDraw.Draw(out), random.Random(4)
    for x0, y0, n, reach, rise in ((132, 56, 150, 40, 26), (122, 24, 60, 30, 14), (8, 56, 30, -8, 4)):
        for _ in range(n):
            t = rnd.random() ** 1.5
            x = int(x0 + reach * t + rnd.uniform(-2, 2))
            y = int(y0 - rise * t * rnd.random() + rnd.uniform(-3, 6))
            size = 3 if t < 0.2 else 2 if t < 0.5 else 1
            if out.getpixel((min(max(x, 0), out.width - 1), min(max(y, 0), out.height - 1))) == (0, 0, 0):
                draw.rectangle([x, y, x + size - 1, y + size - 1], fill=rnd.choice((RED, RED, BLOOD, PINK)))
    return out


def red_slash():
    """one red blade under the word, breaking apart at the end"""
    out = room(base, bottom=16, right=36)
    draw, rnd = ImageDraw.Draw(out), random.Random(7)
    y = base.height + 7
    draw.polygon([(2, y + 4), (30, y), (118, y), (114, y + 4)], fill=RED)
    draw.line([(30, y), (118, y)], fill=PINK)
    draw.polygon([(4, y + 5), (112, y + 5), (110, y + 6), (0, y + 6)], fill=DARK)
    for _ in range(110):
        t = rnd.random() ** 1.4
        x, yy = int(116 + 48 * t), int(y + rnd.uniform(-1, 4) - 10 * t * rnd.random())
        size = 3 if t < 0.25 else 2 if t < 0.55 else 1
        draw.rectangle([x, yy, x + size - 1, yy + size - 1], fill=rnd.choice((RED, RED, BLOOD)))
    return out


rows = (("A  red walls", red_walls()), ("B  red shadow", red_shadow()), ("C  red burst", red_burst()), ("D  red blade", red_slash()))
font = ImageFont.truetype("C:/Windows/Fonts/segoeui.ttf", 30)
CW, CH = 1200, 600
sheet = Image.new("RGB", (CW * 2 + 20, CH * 2 + 20), (60, 60, 60))
for n, (name, img) in enumerate(rows):
    k = min(CW // img.width, (CH - 56) // img.height)
    big = img.resize((img.width * k, img.height * k), Image.NEAREST)
    cell = Image.new("RGB", (CW, CH), "black")
    cell.paste(big, ((CW - big.width) // 2, 56 + (CH - 56 - big.height) // 2))
    ImageDraw.Draw(cell).text((20, 8), name, font=font, fill=(235, 235, 235))
    sheet.paste(cell, ((n % 2) * (CW + 20), (n // 2) * (CH + 20)))
sheet.save(HERE / "red.png")
