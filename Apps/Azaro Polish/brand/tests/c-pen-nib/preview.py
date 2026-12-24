# Preview of Azaro Polish option c (pen nib writing a line), 32 px grid, scratch only
import math, random
from pathlib import Path
from PIL import Image

OUT = Path(__file__).parent
N = 32
PAL = {
    "K": (0, 0, 0, 255),
    "Y": (0xFF, 0xF6, 0x01, 255),
    "y": (0xD9, 0xA4, 0x00, 255),
    "L": (0xFF, 0xFB, 0x8F, 255),
    "C": (0x00, 0xF1, 0xE7, 255),
    "c": (0x00, 0xA8, 0xA2, 255),
    "R": (0xFF, 0x4D, 0x5E, 255),
    ".": (0x1E, 0x1E, 0x1E, 255),
}

g = [["."] * N for _ in range(N)]

def put(x, y, c):
    if 0 <= x < N and 0 <= y < N:
        g[y][x] = c

# Nib axis from top-right shoulder to the tip at bottom-left
ax0, ay0 = 25.0, 4.0
tx, ty = 7.0, 24.0
dx, dy = tx - ax0, ty - ay0
L = math.hypot(dx, dy)
ux, uy = dx / L, dy / L

for y in range(N):
    for x in range(N):
        px, py = x - ax0, y - ay0
        t = (px * ux + py * uy) / L          # 0 at shoulder, 1 at tip
        if t < 0 or t > 1:
            continue
        perp = abs(-px * uy + py * ux)
        # wide shoulder, tapering to a point at the tip
        w = 6.0 * (1 - t) ** 0.6 + 0.4 if t < 0.85 else 0.4 + (1 - t) * 14
        if perp <= w:
            c = "L" if (perp < w * 0.35 and t < 0.6) else "Y"
            if perp > w * 0.7:
                c = "y"
            put(x, y, c)

# Slit down the middle of the nib, from the breather hole to the tip
for i in range(0, 17):
    t = i / 16
    x = ax0 + dx * (0.25 + 0.7 * t)
    y = ay0 + dy * (0.25 + 0.7 * t)
    put(round(x), round(y), "K")

# Breather hole
for x, y in [(21, 9), (22, 9), (21, 10), (22, 10)]:
    put(x, y, "K")

# Writing line from the tip: red dissolve on the left, solid aqua on the right
rnd = random.Random(7)
ly = 26
for x in range(4, 30):
    if x >= 15:
        put(x, ly, "C")
        put(x, ly + 1, "c")
    else:
        t = (15 - x) / 11
        if rnd.random() < 0.85 * (1 - t * 0.5):
            put(x, ly + rnd.randint(0, 2), "R" if rnd.random() < 0.6 else "C")
for x in range(15, 30):
    if rnd.random() < 0.15:
        put(x, ly + 2, "c")

def render(scale, bg, name):
    img = Image.new("RGBA", (N * scale, N * scale), bg)
    px = img.load()
    for y in range(N):
        for x in range(N):
            c = PAL[g[y][x]]
            if g[y][x] == ".":
                continue
            for sy in range(scale):
                for sx in range(scale):
                    px[x * scale + sx, y * scale + sy] = c
    img.save(OUT / name)

render(12, (0x1E, 0x1E, 0x1E, 255), "polish-c-dark.png")
render(12, (0xF2, 0xF2, 0xF2, 255), "polish-c-white.png")
render(1, (0x1E, 0x1E, 0x1E, 255), "polish-c-32.png")

sheet = Image.new("RGBA", (12 * N + 40, 12 * N + 40), (0x50, 0x50, 0x50, 255))
sheet.paste(Image.open(OUT / "polish-c-dark.png"), (10, 10))
sheet.paste(Image.open(OUT / "polish-c-white.png"), (10 + 12 * N // 1 - 0 + 0, 10))
sheet.save(OUT / "polish-c-sheet.png")
print("ok")
