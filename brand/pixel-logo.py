# Run: python brand/pixel-logo.py   draws logo-k3-kufi.svg as pixel art and builds compare-pixel.png
import math
import random
from pathlib import Path
from PIL import Image, ImageDraw, ImageFont

HERE = Path(__file__).parent
DRAFTS = HERE / "logo-drafts"
YELLOW, AQUA, BLACK, WHITE = (0xFF, 0xF6, 0x01), (0x00, 0xF1, 0xE7), (0, 0, 0), (255, 255, 255)
RED = (0xFF, 0x4D, 0x5E)  # app palette red, see palette.md
VX, VY, VW, VH = 130, 60, 1230, 500  # viewBox of logo-k3-kufi.svg
SIZES = [48, 96, 160]

# Geometry copied from logo-k3-kufi.svg
A = [(170, 560), (350, 130), (530, 560)]
Z = [(170, 295), (760, 295), (555, 500), (800, 500)]
# Weave: the Z bar passes over the left leg of the A and under the right leg
BAR = (780, 506, 780 + 266, 506 + 26)
ARO = [[(890, 429), (975, 429), (975, 519), (901, 519), (901, 474), (975, 474)],
       [(1033, 532), (1033, 429), (1103, 429)]]
ARO_O = [(1141, 429), (1229, 429), (1229, 519), (1141, 519)]  # closed


def offset_side(pts, h, closed):
    """One side of a mitered stroke outline, offset by h (sign picks the side)."""
    n = len(pts)
    segs = [(pts[i], pts[(i + 1) % n]) for i in range(n if closed else n - 1)]
    lines = []
    for (x1, y1), (x2, y2) in segs:
        L = math.hypot(x2 - x1, y2 - y1)
        nx, ny = -(y2 - y1) / L * h, (x2 - x1) / L * h
        lines.append(((x1 + nx, y1 + ny), (x2 + nx, y2 + ny)))

    def meet(a, b):
        (x1, y1), (x2, y2) = a
        (x3, y3), (x4, y4) = b
        d = (x1 - x2) * (y3 - y4) - (y1 - y2) * (x3 - x4)
        if abs(d) < 1e-9:  # parallel neighbours, e.g. where an S curve turns
            return a[1]
        t = ((x1 - x3) * (y3 - y4) - (y1 - y3) * (x3 - x4)) / d
        return (x1 + t * (x2 - x1), y1 + t * (y2 - y1))

    if closed:
        return [meet(lines[i - 1], lines[i]) for i in range(len(lines))]
    return [lines[0][0]] + [meet(lines[i], lines[i + 1]) for i in range(len(lines) - 1)] + [lines[-1][1]]


def stroke(draw, pts, width, map_pt, fill=255, closed=False, pieces=False):
    h = width / 2
    if closed:  # ring: outer then inner traced backwards, drawn as outer minus inner
        rings = sorted((offset_side(pts, s, True) for s in (h, -h)), key=lambda r: -max(x for x, _ in r))
        draw.polygon([map_pt(p) for p in rings[0]], fill=fill)
        draw.polygon([map_pt(p) for p in rings[1]], fill=0)
        return
    left, right = offset_side(pts, h, False), offset_side(pts, -h, False)
    if not pieces:
        draw.polygon([map_pt(p) for p in left + right[::-1]], fill=fill)
        return
    # One quad per piece, unioned: as one polygon a tight curve folds over itself and the fill cancels into slits
    for i in range(len(pts) - 1):
        draw.polygon([map_pt(p) for p in (left[i], left[i + 1], right[i + 1], right[i])], fill=fill)


def bend(p0, p1, b1, b2, n=16, upto=1.0):
    """Segment bulged sideways by up to b1 (near its start) and b2 (near its end) times its length. b1 = -b2 makes an S"""
    (x0, y0), (x1, y1) = p0, p1
    if b1 == b2 == 0:  # stay 2 points: PIL rasterizes edges with extra collinear points a pixel differently
        return [p0, (x0 + (x1 - x0) * upto, y0 + (y1 - y0) * upto)]
    nx, ny = -(y1 - y0), x1 - x0
    # sin^2 is flat at both ends, so the stroke leaves each corner at its original angle and the miters stay as in k3
    f = lambda t: math.sin(math.pi * t) ** 2 * (b1 * (1 - t) + b2 * t)
    return [(x0 + (x1 - x0) * t + nx * f(t), y0 + (y1 - y0) * t + ny * f(t)) for t in (upto * i / n for i in range(n + 1))]


def path(pts, bows):
    out = [pts[0]]
    for i, (b1, b2) in enumerate(bows):
        out += bend(pts[i], pts[i + 1], b1, b2)[1:]
    return out


def lean(pts, deg):
    # Pivot on the baseline (y=532) so the Z's bottom stroke, and the dissolve placed on it, stay put
    k = math.tan(math.radians(deg))
    return [(x + k * (532 - y), y) for x, y in pts]


STRAIGHT = dict(slant=0, A=[(0, 0)] * 2, Z=[(0, 0)] * 3)


def masks(w, h, s, bar=True, shape=STRAIGHT):
    """Yellow and aqua coverage masks at canvas w x h, s pixels per viewBox unit. shape leans and bends the A and Z"""
    mp = lambda p: ((p[0] - VX) * s, (p[1] - VY) * s)
    clip = (532 - VY) * s  # the SVG clips the A and Z at y=532
    y, a = Image.new("L", (w, h)), Image.new("L", (w, h))
    dy, da = ImageDraw.Draw(y), ImageDraw.Draw(a)
    # The SVG masks are black strokes 92 wide over 64 wide strokes, so drawing them as 0 leaves the same weave gap
    sl, bA, bZ = shape["slant"], shape["A"], shape["Z"]
    pc = any(b for pair in bA + bZ for b in pair)
    stroke(dy, lean(path(A, bA), sl), 64, mp, pieces=pc)
    stroke(dy, lean(bend(Z[0], Z[1], *bZ[0], upto=180 / 590), sl), 92, mp, fill=0, pieces=pc)  # top bar from x 170 to 350 when straight
    stroke(da, lean(path(Z, bZ), sl), 64, mp, pieces=pc)
    stroke(da, lean(path(A[1:], bA[1:]), sl), 92, mp, fill=0, pieces=pc)
    for m in (dy, da):
        m.rectangle((0, clip, w, h), fill=0)
    if bar:
        da.rectangle([mp(BAR[:2]), mp(BAR[2:])], fill=255)
    for line in ARO:
        stroke(da, line, 26, mp)
    stroke(da, ARO_O, 26, mp, closed=True)
    y = Image.composite(Image.new("L", (w, h)), y, a)  # Z sits on top of the A
    return y, a


def pixel_grid(W, bar=True, shape=STRAIGHT):
    H = round(W * VH / VW)
    k = 8
    y, a = masks(W * k, H * k, W * k / VW, bar, shape)
    y, a = y.resize((W, H), Image.BOX), a.resize((W, H), Image.BOX)
    out = Image.new("RGB", (W, H))
    for j in range(H):
        for i in range(W):
            cy, ca = y.getpixel((i, j)), a.getpixel((i, j))
            # Snap to the palette instead of blending so every pixel edge stays hard
            if cy + ca >= 128:
                out.putpixel((i, j), YELLOW if cy > ca else AQUA)
    return out


def mono(img):
    return Image.eval(img.convert("L"), lambda v: 0 if v else 255).convert("RGB")


def smooth(width):
    k = 4
    W, H = width * k, round(width * VH / VW) * k
    y, a = masks(W, H, W / VW)
    img = Image.new("RGB", (W, H))
    img.paste(YELLOW, mask=y)
    img.paste(AQUA, mask=a)
    return img.resize((width, H // k), Image.LANCZOS)


def colours(img):
    return {c for _, c in img.getcolors(1 << 20)}


# Cyberpunk connectors for the 96 px grid. They're placed in grid pixels, not viewBox units,
# because 1 px detail drawn as vectors and snapped smears or vanishes.
# Landmarks on the 96 grid: Z bottom stroke rows 32-36 ends at col 51, "a" cols 59-66, "r" stem cols 69-70, baseline row 36
def px(img, pts, c=AQUA):
    for p in pts:
        img.putpixel(p, c)


row = lambda y, x0, x1: [(x, y) for x in range(x0, x1 + 1)]
ring = lambda cx, cy: [(cx + dx, cy + dy) for dx in (-1, 0, 1) for dy in (-1, 0, 1) if dx or dy]

CONNECTORS = {
    "circuit trace": lambda g: px(g, row(36, 52, 58) + row(36, 67, 68) + ring(55, 36) + row(37, 68, 71) + row(38, 68, 71)),
    "stepped trace": lambda g: px(g, [(52, 36), (53, 37), (54, 38), (55, 38), (56, 38), (57, 37), (58, 36),
                                      (67, 37), (68, 37), (69, 37), (70, 37)]),
    "glitch dash": lambda g: (px(g, row(36, 52, 53) + row(35, 55, 57) + [(58, 36), (67, 36), (68, 37)]),
                              px(g, [(56, 37)], YELLOW)),
    "neon rail": lambda g: px(g, row(34, 52, 58) + row(36, 52, 58) + row(34, 67, 68) + row(36, 67, 68)),
    "chromatic split": lambda g: (px(g, row(37, 53, 59) + row(37, 68, 69), YELLOW),
                                  px(g, row(36, 52, 58) + row(36, 67, 68))),
    "dissolve": lambda g: px(g, [(52, 32), (52, 34), (52, 35), (52, 36), (53, 33), (53, 35), (53, 36),
                                 (54, 32), (54, 36), (55, 34), (55, 36), (56, 36), (58, 36), (68, 36)]),
}


def save_big(g, name):
    k = math.ceil(1230 / g.width)
    big = g.resize((g.width * k, g.height * k), Image.NEAREST)
    assert colours(big) <= {YELLOW, AQUA, BLACK, RED}, f"{name}: off-palette pixels"
    big.save(DRAFTS / name)


def sheet(rows, name):
    """Same layout as the other compare-*.png: label, logo on black, black logo on white. img=None means the smooth original"""
    PAD, BW, WW = 24, 820, 420
    font = ImageFont.truetype("arial.ttf", 20)
    ph = round(BW * VH / VW)
    row_h = 40 + ph + PAD
    out = Image.new("RGB", (PAD * 3 + BW + WW, PAD + row_h * len(rows)), WHITE)
    d = ImageDraw.Draw(out)
    for r, (label, img) in enumerate(rows):
        top = PAD + r * row_h
        d.text((PAD, top), label, fill=BLACK, font=font)
        panel = Image.new("RGB", (BW, ph), BLACK)
        if img is None:
            big = smooth(816)
            mb = Image.eval(big.convert("L"), lambda v: 255 - min(255, v * 3)).convert("RGB")
            mb = mb.resize((WW - 8, round((WW - 8) * mb.height / mb.width)), Image.LANCZOS)
        else:
            k = min(BW // img.width, ph // img.height)
            big = img.resize((img.width * k, img.height * k), Image.NEAREST)
            m, k = mono(img), max(1, min(WW // img.width, round(WW * VH / VW) // img.height))
            mb = m.resize((m.width * k, m.height * k), Image.NEAREST)
        panel.paste(big, ((BW - big.width) // 2, (ph - big.height) // 2))
        out.paste(panel, (PAD, top + 36))
        wp = Image.new("RGB", (WW, round(WW * VH / VW)), WHITE)
        wp.paste(mb, ((WW - mb.width) // 2, (wp.height - mb.height) // 2))
        ImageDraw.Draw(wp).rectangle((0, 0, WW - 1, wp.height - 1), outline=BLACK)
        out.paste(wp, (PAD * 2 + BW, top + 36 + (ph - wp.height) // 2))
    out.save(DRAFTS / name)




def dissolve(g, x0, x1, red_mix, line, seed):
    """Z bottom stroke (rows 32-36) breaks into pixels from col x0, thinning out by col x1, some of them red"""
    rnd = random.Random(seed)  # fixed seed so the logo comes out the same every run
    for x in range(x0, 59):
        for y in range(32, 37):
            g.putpixel((x, y), BLACK)
    for x in range(x0, x1 + 1):
        t = (x - x0) / (x1 - x0)
        for y in range(32 - round(t * 3), 37):
            if g.getpixel((x, y)) == BLACK and rnd.random() < 0.92 * (1 - t) ** 1.6:
                g.putpixel((x, y), RED if rnd.random() < red_mix else AQUA)
    # Drawn last and only on empty pixels, so red pixels sitting on the line stay red.
    # The wave has period 8 so it touches the baseline (row 36) at the Z (col 52), the "a" (60) and the "r" (68)
    path = {"straight": [(x, 36) for x in list(range(52, 59)) + [67, 68]],
            "wave": [(x, 37 - round(1.2 * math.cos(2 * math.pi * (x - 52) / 8))) for x in range(52, 69)]}.get(line, [])
    for p in path:
        if g.getpixel(p) == BLACK:
            g.putpixel(p, AQUA)


DISSOLVES = {
    "no line": dict(x0=50, x1=60, red_mix=0.25, line=None, seed=1),
    "line": dict(x0=50, x1=60, red_mix=0.25, line="straight", seed=1),
    "line, heavier": dict(x0=46, x1=64, red_mix=0.3, line="straight", seed=3),
    "curvy line": dict(x0=50, x1=60, red_mix=0.25, line="wave", seed=1),
    "curvy line, heavier": dict(x0=46, x1=64, red_mix=0.3, line="wave", seed=3),
}

ITALICS = {
    "italic": dict(slant=12, A=[(0, 0)] * 2, Z=[(0, 0)] * 3),
    "italic and curvy": dict(slant=12, A=[(-0.05, -0.05)] * 2, Z=[(-0.08, 0), (0.25, -0.25), (0, 0)]),
    "italic and curvy, stronger": dict(slant=16, A=[(-0.08, -0.08)] * 2, Z=[(-0.14, 0), (0.45, -0.45), (0, 0)]),
}


# AZ only: the woven A and Z without "aro", as a square mark
def az_only(g):
    cut = int((877 - VX) / VW * g.width)  # "a" of aro starts at x=877
    az = g.crop((0, 0, cut, g.height))
    return az.crop(Image.eval(az.convert("L"), lambda v: 255 if v else 0).getbbox())


def square(img, S):
    out = Image.new("RGB", (S, S), BLACK)
    out.paste(img, ((S - img.width) // 2, (S - img.height) // 2))
    return out


def az_native(S):
    # Below 64 the AZ is redrawn at that size: shrinking pixel art blurs it
    W = round((S - 2) * VW / 720)
    while (az := az_only(pixel_grid(W, bar=False, shape=ITALICS["italic"]))).width > S - 2:
        W -= 1
    return square(az, S)


def main():
    grids = {W: pixel_grid(W) for W in SIZES}
    for W, g in grids.items():
        save_big(g, f"logo-px-{W}.png")
    sheet([("1- original k3 kufi (smooth)", None)] +
          [(f"{i + 2}- pixel art, {W} px wide", g) for i, (W, g) in enumerate(grids.items())], "compare-pixel.png")

    cyber = [("0- current, solid bar", grids[96])]
    for i, (label, draw) in enumerate(CONNECTORS.items(), 1):
        g = pixel_grid(96, bar=False)
        draw(g)
        save_big(g, f"logo-px96-cyber-{i}.png")
        cyber.append((f"{i}- {label}", g))
    sheet(cyber, "compare-cyber.png")
    print("wrote logo-px-*.png, logo-px96-cyber-*.png, compare-pixel.png and compare-cyber.png")


    rows = [("0- cyber 6, dissolve", Image.open(DRAFTS / "logo-px96-cyber-6.png").resize((96, 39), Image.NEAREST))]
    for i, (label, kw) in enumerate(DISSOLVES.items(), 1):
        g = pixel_grid(96, bar=False)
        dissolve(g, **kw)
        save_big(g, f"logo-px96-dissolve-{i}.png")
        rows.append((f"{i}- red dissolve, {label}", g))
    sheet(rows[:4], "compare-dissolve.png")
    sheet([rows[2], rows[4], rows[3], rows[5]], "compare-curvy.png")
    print("wrote logo-px96-dissolve-*.png and compare-dissolve.png")

    rows = [("5- red dissolve, curvy line, heavier", Image.open(DRAFTS / "logo-px96-dissolve-5.png").resize((96, 39), Image.NEAREST))]
    for i, (label, shape) in enumerate(ITALICS.items(), 1):
        g = pixel_grid(96, bar=False, shape=shape)
        dissolve(g, **DISSOLVES["curvy line, heavier"])
        save_big(g, f"logo-px96-italic-{i}.png")
        rows.append((f"{i}- {label}", g))
    sheet(rows, "compare-italic.png")

    # Final pick: italic 1 on top of dissolve 2 (red dissolve, straight line), next to dissolve 2 and italic 1
    g = pixel_grid(96, bar=False, shape=ITALICS["italic"])
    dissolve(g, **DISSOLVES["line"])
    save_big(g, "logo-px96-italic-4.png")
    sheet([("dissolve 2- red dissolve, line", Image.open(DRAFTS / "logo-px96-dissolve-2.png").resize((96, 39), Image.NEAREST)),
           ("italic 1- italic, curvy line, heavier dissolve", rows[1][1]),
           ("italic 4- italic, red dissolve, line", g)], "compare-final.png")
    print("wrote logo-px96-italic-*.png and compare-italic.png")

    clean = pixel_grid(96, bar=False, shape=ITALICS["italic"])
    marks = {"AZ with red dissolve": square(az_only(g), 64), "AZ clean": square(az_only(clean), 64)}
    natives = {S: az_native(S) for S in (48, 32, 24, 16)}
    font = ImageFont.truetype("arial.ttf", 20)
    PAD, CELL = 24, 256
    out = Image.new("RGB", (PAD + 5 * (CELL + PAD), PAD + 3 * (CELL + 40 + PAD)), WHITE)
    d = ImageDraw.Draw(out)
    for r, (label, m) in enumerate(marks.items()):
        top = PAD + r * (CELL + 40 + PAD)
        d.text((PAD, top), f"{r + 1}- {label}, 64 px (from the 96 px logo)", fill=BLACK, font=font)
        for c, img in enumerate([m, mono(m)]):
            out.paste(img.resize((CELL, CELL), Image.NEAREST), (PAD + c * (CELL + PAD), top + 36))
    top = PAD + 2 * (CELL + 40 + PAD)
    d.text((PAD, top), "3- AZ redrawn at 48, 32, 24, 16 px (too small for the dissolve)", fill=BLACK, font=font)
    for c, (S, img) in enumerate(natives.items()):
        k = CELL // S
        out.paste(img.resize((S * k, S * k), Image.NEAREST), (PAD + c * (CELL + PAD), top + 36))
        out.paste(img, (PAD + 4 * (CELL + PAD) + c * 60, top + 36))  # true size
        assert colours(img) <= {YELLOW, AQUA, BLACK}
    out.save(DRAFTS / "compare-az.png")
    print("wrote compare-az.png")


if __name__ == "__main__":
    main()
