# Preview of Azaro Polish option a (yellow page, text lines, aqua sparkle), 32 px grid, test only
import random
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


# Page body, a rectangle with a folded top-right corner
X0, X1, Y0, Y1, FOLD = 6, 25, 3, 28, 6
for y in range(Y0, Y1 + 1):
    for x in range(X0, X1 + 1):
        if x > X1 - FOLD and y < Y0 + FOLD and (x - (X1 - FOLD)) + (Y0 + FOLD - y) > FOLD:
            continue
        put(x, y, "Y")
# Bevel: light top-left edge, dark bottom-right edge
for y in range(Y0, Y1 + 1):
    put(X0, y, "L")
    put(X1, y, "y")
for x in range(X0, X1 + 1):
    put(x, Y0, "L")
    put(x, Y1, "y")
# Fold triangle in dark yellow
for i in range(FOLD):
    put(X1 - FOLD + i, Y0 + i, "y")
    for j in range(0, FOLD - i):
        pass
for y in range(Y0, Y0 + FOLD):
    for x in range(X1 - FOLD, X1 + 1):
        if (x - (X1 - FOLD)) + (Y0 + FOLD - y) <= FOLD:
            put(x, y, "y" if (x - (X1 - FOLD)) + (y - Y0) >= FOLD - 1 else "L")

# Text lines: the top two are solid black, the lower two turn into red dissolve
rnd = random.Random(11)
for y, x_end in [(10, 21), (14, 21), (18, 17)]:
    for x in range(10, x_end + 1):
        put(x, y, "K")
        put(x, y + 1, "K") if y == 10 else None
for y, x_end in [(22, 21), (25, 17)]:
    for x in range(10, x_end + 1):
        if rnd.random() < 0.5:
            put(x, y, "R" if rnd.random() < 0.6 else "C")

# Aqua sparkle, a four-point star top right on the page
cx, cy = 23, 9
for d in range(-4, 5):
    put(cx + d, cy, "C" if abs(d) > 1 else "L")
    put(cx, cy + d, "C" if abs(d) > 1 else "L")
for dx, dy in [(-1, -1), (1, -1), (-1, 1), (1, 1)]:
    put(cx + dx, cy + dy, "c")

# Red dissolve in the bottom-right corner, the family mark
for y in range(N):
    for x in range(N):
        if g[y][x] != "." and x + y >= 46 and rnd.random() < 0.5:
            g[y][x] = "."
            nx, ny = x + rnd.randint(0, 1) * 2, y + rnd.randint(0, 1) * 2
            if 0 <= nx < N and 0 <= ny < N and g[ny][nx] == ".":
                g[ny][nx] = "R" if rnd.random() < 0.6 else "c"


def render(scale, bg, name):
    img = Image.new("RGBA", (N * scale, N * scale), bg)
    px = img.load()
    for y in range(N):
        for x in range(N):
            if g[y][x] == ".":
                continue
            c = PAL[g[y][x]]
            for sy in range(scale):
                for sx in range(scale):
                    px[x * scale + sx, y * scale + sy] = c
    img.save(OUT / name)


render(12, (0x1E, 0x1E, 0x1E, 255), "polish-a-dark.png")
render(12, (0xF2, 0xF2, 0xF2, 255), "polish-a-white.png")
render(1, (0x1E, 0x1E, 0x1E, 255), "polish-a-32.png")
print("ok")
