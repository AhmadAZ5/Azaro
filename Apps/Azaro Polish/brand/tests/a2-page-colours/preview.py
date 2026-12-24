# Option a, second pass: cleaner fold, bigger sparkle, more detail, five colour treatments. Test only
import random
from pathlib import Path
from PIL import Image, ImageDraw

OUT = Path(__file__).parent
N = 32
K = (0, 0, 0, 255)
YEL, YEL_L, YEL_D = (0xFF, 0xF6, 0x01, 255), (0xFF, 0xFB, 0x8F, 255), (0xD9, 0xA4, 0x00, 255)
AQ, AQ_L, AQ_D = (0x00, 0xF1, 0xE7, 255), (0xA0, 0xFF, 0xF9, 255), (0x00, 0xA8, 0xA2, 255)
RED = (0xFF, 0x4D, 0x5E, 255)
WHT, WHT_D, WHT_L = (0xF4, 0xF4, 0xF4, 255), (0xB8, 0xB8, 0xB8, 255), (255, 255, 255, 255)
INK, INK_L = (0x14, 0x14, 0x14, 255), (0x33, 0x33, 0x33, 255)

# face, light edge, dark edge, flap, heading line, body lines, sparkle, sparkle core, sparkle shade, dissolve mix
VARIANTS = [
    ("1 yellow page, aqua sparkle", dict(face=YEL, lt=YEL_L, dk=YEL_D, flap=YEL_D, head=K, body=K, sp=AQ, core=AQ_L, shade=AQ_D, mix=(RED, AQ))),
    ("2 aqua page, yellow sparkle", dict(face=AQ, lt=AQ_L, dk=AQ_D, flap=AQ_D, head=K, body=K, sp=YEL, core=YEL_L, shade=YEL_D, mix=(RED, YEL))),
    ("3 black page, yellow text", dict(face=INK, lt=AQ, dk=AQ_D, flap=AQ_D, head=YEL, body=AQ, sp=YEL, core=YEL_L, shade=YEL_D, mix=(RED, AQ))),
    ("4 white page, aqua and red", dict(face=WHT, lt=WHT_L, dk=WHT_D, flap=WHT_D, head=AQ_D, body=K, sp=AQ, core=AQ_L, shade=AQ_D, mix=(RED, AQ_D))),
    ("5 yellow page, aqua text", dict(face=YEL, lt=YEL_L, dk=YEL_D, flap=YEL_D, head=AQ_D, body=AQ_D, sp=RED, core=YEL_L, shade=AQ_D, mix=(RED, AQ))),
]


def build(p, seed):
    rnd = random.Random(seed)
    g = [[None] * N for _ in range(N)]

    def put(x, y, c):
        if 0 <= x < N and 0 <= y < N:
            g[y][x] = c

    X0, X1, Y0, Y1, F = 5, 25, 2, 29, 7
    for y in range(Y0, Y1 + 1):
        for x in range(X0, X1 + 1):
            dx, dy = x - (X1 - F), y - Y0
            if dx >= 0 and dy <= F and dx > dy:
                continue  # the cut corner
            put(x, y, p["face"])
    # bevel: light top and left, dark bottom and right
    for y in range(Y0, Y1 + 1):
        if g[y][X0]:
            put(X0, y, p["lt"])
        if g[y][X1]:
            put(X1, y, p["dk"])
    for x in range(X0, X1 + 1):
        if g[Y0][x]:
            put(x, Y0, p["lt"])
        put(x, Y1, p["dk"])
    # folded flap with a dark diagonal edge
    for dy in range(F + 1):
        for dx in range(F + 1):
            if dx <= dy:
                put(X1 - F + dx, Y0 + dy, p["flap"] if dx < dy else p["dk"])
    for dy in range(F + 1):
        put(X1 - F, Y0 + dy, p["lt"])
    for dx in range(F + 1):
        put(X1 - F + dx, Y0 + F, p["dk"])

    # heading, then body lines; the lowest lines are half dissolved (AI text turning human)
    for x in range(9, 18):
        put(x, 8, p["head"])
        put(x, 9, p["head"])
    for y, x_end in [(13, 21), (16, 21), (19, 16)]:
        for x in range(9, x_end + 1):
            put(x, y, p["body"])
    for y, x_end in [(22, 21), (25, 15)]:
        for x in range(9, x_end + 1):
            if rnd.random() < 0.6 - (x - 9) * 0.03:
                put(x, y, p["mix"][0] if rnd.random() < 0.6 else p["mix"][1])

    # family corner: bottom-right fades into red pixels
    for y in range(N):
        for x in range(N):
            if g[y][x] is not None and x + y >= 47 and rnd.random() < 0.55 + (x + y - 47) * 0.05:
                c = g[y][x]
                g[y][x] = None
                nx, ny = x + rnd.randint(0, 1) * 2, y + rnd.randint(0, 1) * 2
                if 0 <= nx < N and 0 <= ny < N and g[ny][nx] is None:
                    g[ny][nx] = p["mix"][0] if rnd.random() < 0.5 else c

    # big sparkle over the lower right of the page, small one outside the left edge
    def star(cx, cy, r):
        for d in range(-r, r + 1):
            col = p["core"] if abs(d) <= 1 else p["sp"]
            put(cx + d, cy, col)
            put(cx, cy + d, col)
        for sx, sy in [(-1, -1), (1, -1), (-1, 1), (1, 1)]:
            put(cx + sx, cy + sy, p["shade"])
        put(cx, cy, p["core"])
    star(22, 19, 5)
    star(3, 7, 2)
    return g


def render(g, scale, bg):
    img = Image.new("RGBA", (N * scale, N * scale), bg)
    d = ImageDraw.Draw(img)
    for y in range(N):
        for x in range(N):
            if g[y][x] is not None:
                d.rectangle([x * scale, y * scale, (x + 1) * scale - 1, (y + 1) * scale - 1], fill=g[y][x])
    return img


S = 6
grids = [build(p, 3 + i) for i, (_, p) in enumerate(VARIANTS)]
W = len(VARIANTS) * (N * S + 12) + 12
sheet = Image.new("RGBA", (W, 2 * (N * S + 12) + 12 + 44), (0x50, 0x50, 0x50, 255))
for i, g in enumerate(grids):
    x = 12 + i * (N * S + 12)
    sheet.paste(render(g, S, (0x1E, 0x1E, 0x1E, 255)), (x, 12))
    sheet.paste(render(g, S, (0xF2, 0xF2, 0xF2, 255)), (x, 12 + N * S + 12))
    small = render(g, 1, (0x1E, 0x1E, 0x1E, 255))
    sheet.paste(small, (x, 2 * (N * S + 12) + 18))
    sheet.paste(small.resize((16, 16), Image.NEAREST), (x + 40, 2 * (N * S + 12) + 18))
sheet.save(OUT / "compare-a2.png")
for i, g in enumerate(grids, 1):
    render(g, 12, (0x1E, 0x1E, 0x1E, 255)).save(OUT / f"a2-{i}-dark.png")
print("ok")
