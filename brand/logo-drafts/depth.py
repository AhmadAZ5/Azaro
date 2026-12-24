# The current Azaro wordmark, finer grid and shaded for depth. Drafts only, brand/logo is untouched
import importlib.util
from pathlib import Path
from PIL import Image, ImageDraw, ImageFont

HERE = Path(__file__).parent
spec = importlib.util.spec_from_file_location("pixel_logo", HERE.parent / "pixel-logo.py")
pl = importlib.util.module_from_spec(spec)
spec.loader.exec_module(pl)

# face, light edge, mid shadow, deep shadow
TONES = {
    pl.YELLOW: ((0xFF, 0xF6, 0x01), (0xFF, 0xFD, 0xB0), (0xD9, 0xA4, 0x00), (0x6E, 0x50, 0x00)),
    pl.AQUA: ((0x00, 0xF1, 0xE7), (0xB4, 0xFF, 0xFA), (0x00, 0x9C, 0x97), (0x00, 0x4A, 0x48)),
    pl.RED: ((0xFF, 0x4D, 0x5E), (0xFF, 0xB0, 0xB7), (0xB8, 0x1F, 0x33), (0x57, 0x0A, 0x14)),
}


def dissolve(g, k):
    """pl.dissolve's Z tail, placed for a bigger grid: its own numbers are fixed to 96 wide"""
    import random
    rnd = random.Random(1)
    px = lambda v: round(v * k)
    top, base, x0, x1 = px(32), px(37) - 1, px(50), px(60)
    for x in range(x0, px(59)):
        for y in range(top, base + 1):
            g.putpixel((x, y), pl.BLACK)
    for x in range(x0, x1 + 1):
        t = (x - x0) / (x1 - x0)
        for y in range(top - round(t * 3 * k), base + 1):
            if g.getpixel((x, y)) == pl.BLACK and rnd.random() < 0.92 * (1 - t) ** 1.6:
                g.putpixel((x, y), pl.RED if rnd.random() < 0.25 else pl.AQUA)
    for x in list(range(px(52), px(59))) + list(range(px(67), px(69))):
        if g.getpixel((x, base)) == pl.BLACK:
            g.putpixel((x, base), pl.AQUA)


def flat(width):
    img = pl.pixel_grid(width, bar=False, shape=pl.ITALICS["italic"]).copy()
    if width == 96:
        pl.dissolve(img, **pl.DISSOLVES["line"])
    else:
        dissolve(img, width / 96)
    return img.convert("RGB")


def shaded(img, depth, gradient=False):
    """light on the top and left edges, shadow on the bottom and right, and `depth` pixels of side wall"""
    W, H = img.size
    src = img.load()
    out = Image.new("RGB", (W + depth + 2, H + depth + 2))
    put = out.load()
    inside = lambda x, y: 0 <= x < W and 0 <= y < H and src[x, y] in TONES
    # crumbs of the dissolve stay flat: a bevel on one pixel is only noise
    k = W / 96
    crumb = lambda x, y: round(50 * k) <= x < round(59 * k) and round(28 * k) <= y
    # the side walls first, deepest at the back
    for d in range(depth, 0, -1):
        for y in range(H):
            for x in range(W):
                if inside(x, y) and not crumb(x, y):
                    put[x + d + 1, y + d + 1] = TONES[src[x, y]][3 if d > depth // 2 else 2]
    for y in range(H):
        for x in range(W):
            if not inside(x, y):
                continue
            face, light, mid, _ = TONES[src[x, y]]
            if crumb(x, y):
                put[x + 1, y + 1] = face
                continue
            c = face
            if gradient:  # the face itself fades down toward the mid tone, in three flat steps
                step = min(2, y * 3 // H)
                c = tuple(round(a + (b - a) * step * 0.28) for a, b in zip(face, mid))
            if not inside(x, y - 1) or not inside(x - 1, y):
                c = light
            elif not inside(x, y + 1) or not inside(x + 1, y):
                c = mid
            put[x + 1, y + 1] = c
    return out


rows = (
    ("Now", flat(96)),
    ("1  bevel", shaded(flat(128), 0)),
    ("2  bevel and depth", shaded(flat(128), 3)),
    ("3  gradient and depth", shaded(flat(128), 4, gradient=True)),
)
font = ImageFont.truetype("C:/Windows/Fonts/segoeui.ttf", 30)
CW, CH = 1200, 500
sheet = Image.new("RGB", (CW * 2 + 20, CH * 2 + 20), (60, 60, 60))
for n, (name, img) in enumerate(rows):
    k = 8 if name != "Now" else 8
    big = img.resize((img.width * k, img.height * k), Image.NEAREST)
    cell = Image.new("RGB", (CW, CH), "black")
    cell.paste(big, ((CW - big.width) // 2, 56 + (CH - 56 - big.height) // 2))
    ImageDraw.Draw(cell).text((20, 8), name, font=font, fill=(235, 235, 235))
    sheet.paste(cell, ((n % 2) * (CW + 20), (n // 2) * (CH + 20)))
sheet.save(HERE / "depth.png")
print([r[1].size for r in rows])
