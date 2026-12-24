# Run: python brand/app-icons/polish-icons.py
# Draws the Azaro Polish icon (option 1: white page, yellow folded corner, aqua heading, yellow sparkle,
# red and aqua dissolve) as pixel grids at the sizes Windows asks for, into brand/logo/apps/polish/polish<size>.txt.
# The master is drawn at 32 px. Other sizes sample that master, so the shape stays the same.
import random
from pathlib import Path

HERE = Path(__file__).parent
OUT = HERE.parent / "logo" / "apps" / "polish"
MASTER = 32
SIZES = [16, 20, 24, 30, 32, 36, 40, 48]


def master():
    N = MASTER
    g = [["."] * N for _ in range(N)]
    rnd = random.Random(3)

    def put(x, y, c):
        if 0 <= x < N and 0 <= y < N:
            g[y][x] = c

    # page: white face, light top and left edge, grey bottom and right edge, folded top-right corner
    X0, X1, Y0, Y1, F = 5, 25, 2, 29, 7
    for y in range(Y0, Y1 + 1):
        for x in range(X0, X1 + 1):
            dx, dy = x - (X1 - F), y - Y0
            if dx >= 0 and dy <= F and dx > dy:
                continue
            put(x, y, "W")
    for y in range(Y0, Y1 + 1):
        if g[y][X0] != ".":
            put(X0, y, "g")
        if g[y][X1] != ".":
            put(X1, y, "g")
    for x in range(X0, X1 + 1):
        if g[Y0][x] != ".":
            put(x, Y0, "g")
        put(x, Y1, "g")
    # the fold: yellow flap with a grey diagonal edge
    for dy in range(F + 1):
        for dx in range(F + 1):
            if dx <= dy:
                put(X1 - F + dx, Y0 + dy, "Y" if dx < dy else "g")
    for dy in range(F + 1):
        put(X1 - F, Y0 + dy, "W")
    for dx in range(F + 1):
        put(X1 - F + dx, Y0 + F, "g")

    # aqua heading, black body lines
    for x in range(9, 18):
        put(x, 8, "e")
        put(x, 9, "e")
    for y, x_end in [(13, 21), (16, 21), (19, 16)]:
        for x in range(9, x_end + 1):
            put(x, y, "K")
    # the two lowest lines dissolve into red and aqua
    for y, x_end in [(22, 21), (25, 15)]:
        for x in range(9, x_end + 1):
            if rnd.random() < 0.6 - (x - 9) * 0.03:
                put(x, y, "R" if rnd.random() < 0.6 else "C")

    # the family corner: bottom right breaks into red pixels
    for y in range(N):
        for x in range(N):
            if g[y][x] != "." and x + y >= 47 and rnd.random() < 0.55 + (x + y - 47) * 0.05:
                c = g[y][x]
                g[y][x] = "."
                nx, ny = x + rnd.randint(0, 1) * 2, y + rnd.randint(0, 1) * 2
                if 0 <= nx < N and 0 <= ny < N and g[ny][nx] == ".":
                    g[ny][nx] = "R" if rnd.random() < 0.5 else c

    # yellow sparkle on the lower right of the page, a small one outside the left edge
    def star(cx, cy, r):
        for d in range(-r, r + 1):
            col = "L" if abs(d) <= 1 else "Y"
            put(cx + d, cy, col)
            put(cx, cy + d, col)
        for sx, sy in [(-1, -1), (1, -1), (-1, 1), (1, 1)]:
            put(cx + sx, cy + sy, "y")
        put(cx, cy, "L")

    star(22, 19, 5)
    star(3, 7, 2)
    return g


def sample(g, S):
    """Size S taken from the master: each pixel takes the master cell under its centre, so the shape is kept"""
    return ["".join(g[int((y + 0.5) * MASTER / S)][int((x + 0.5) * MASTER / S)] for x in range(S)) for y in range(S)]


def main():
    OUT.mkdir(parents=True, exist_ok=True)
    g = master()
    for S in SIZES:
        (OUT / f"polish{S}.txt").write_text("\n".join(sample(g, S)) + "\n", encoding="utf-8")
    print("wrote", len(SIZES), "grids to", OUT)


if __name__ == "__main__":
    main()
