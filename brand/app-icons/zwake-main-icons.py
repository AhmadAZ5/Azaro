# Run: python brand/app-icons/zwake-main-icons.py
# Generates Operations Compass pixel grids (16, 20, 24, 30, 32, 36, 40, 48) in brand/logo/apps/zwake-main/
import random
from pathlib import Path

HERE = Path(__file__).parent
OUT_DIR = HERE.parent / "logo" / "apps" / "zwake-main"
SIZES = (16, 20, 24, 30, 32, 36, 40, 48)


class Grid:
    def __init__(self, n):
        self.n = n
        self.p = [["."] * n for _ in range(n)]

    def px(self, x, y, c):
        if 0 <= x < self.n and 0 <= y < self.n:
            self.p[y][x] = c

    def get(self, x, y):
        if 0 <= x < self.n and 0 <= y < self.n:
            return self.p[y][x]
        return "."

    def rect(self, x0, y0, x1, y1, c):
        for y in range(y0, y1 + 1):
            for x in range(x0, x1 + 1):
                self.px(x, y, c)

    def dissolve(self, at, span, seed, keep="KCAc", red_mix=0.45, step=2):
        rnd = random.Random(seed)
        gone = [
            (x, y, self.p[y][x])
            for y in range(self.n)
            for x in range(self.n)
            if self.p[y][x] not in "." + keep and x + y >= at
        ]
        for x, y, _ in gone:
            self.p[y][x] = "."
        for x, y, c in gone:
            t = min(1.0, max(0.0, (x + y - at) / max(1.0, span)))
            if rnd.random() < 0.88 * (1.0 - t) ** 1.35:
                nx = x + step * rnd.randint(0, 1)
                ny = y + step * rnd.randint(0, 1)
                if 0 <= nx < self.n and 0 <= ny < self.n and self.p[ny][nx] == ".":
                    self.p[ny][nx] = "R" if rnd.random() < red_mix + 0.4 * t else c

    def text(self):
        return "\n".join("".join(r) for r in self.p) + "\n"


def build_compass(n):
    g = Grid(n)
    margin = 1 if n <= 24 else 2
    x0, y0 = margin, margin
    x1, y1 = n - 1 - margin, n - 1 - margin
    t = 2 if n <= 20 else 3

    # Dark interior backing inside the compass frame
    g.rect(x0 + 1, y0 + 1, x1 - 1, y1 - 1, "K")

    # Chamfered yellow frame with top-left highlight (L) and bottom-right bevel (y, d)
    for y in range(y0, y1 + 1):
        for x in range(x0, x1 + 1):
            # Chamfer outer 1px corners
            if (x in (x0, x1) and y in (y0, y1)):
                continue
            on_outer = (
                x < x0 + t
                or x > x1 - t
                or y < y0 + t
                or y > y1 - t
            )
            if not on_outer:
                continue
            if x == x0 or y == y0 or (x + y == x0 + y0 + 1):
                g.px(x, y, "L")
            elif x >= x1 - (t // 2) or y >= y1 - (t // 2):
                g.px(x, y, "d" if (x == x1 or y == y1) else "y")
            elif x < x0 + t and y < y1:
                g.px(x, y, "Y")
            elif y < y0 + t and x < x1:
                g.px(x, y, "Y")
            else:
                g.px(x, y, "y" if (x > x1 - t + 1 or y > y1 - t + 1) else "Y")

    # Clean 1px corner inner chamfer in dark K
    for cx, cy in ((x0 + 1, y0 + 1), (x1 - 1, y0 + 1), (x0 + 1, y1 - 1), (x1 - 1, y1 - 1)):
        if g.get(cx, cy) not in (".", "K"):
            g.px(cx, cy, "L" if cy == y0 + 1 and cx == x0 + 1 else "Y")

    # Cardinal compass ticks (N, S, E, W)
    mid = (n - 1) // 2
    tick_half = 0 if n < 24 else 1
    for off in range(tick_half + 1):
        cx = mid + off
        cy = mid + off
        # Outer tips reaching toward canvas edge
        g.px(cx, 0, "L")
        if margin > 1:
            g.px(cx, 1, "Y")
        g.px(cx, n - 1, "y")
        if margin > 1:
            g.px(cx, n - 2, "y")
        g.px(0, cy, "L")
        if margin > 1:
            g.px(1, cy, "Y")
            g.px(x0, cy, "Y")
        g.px(n - 1, cy, "y")
        if margin > 1:
            g.px(n - 2, cy, "y")
        # Inner cardinal pointers pointing toward the Z core
        in_len = 1 if n < 30 else 2
        for k in range(in_len):
            g.px(cx, y0 + t + k, "y")
            g.px(cx, y1 - t - k, "y")
            g.px(x0 + t + k, cy, "y")
            g.px(x1 - t - k, cy, "y")

    # Centered Azaro Aqua Z core (strictly no dot above the Z)
    pad_in = t + (1 if n <= 20 else 3 if n < 36 else 4)
    zx0 = x0 + pad_in
    zx1 = x1 - pad_in
    zy0 = y0 + pad_in
    zy1 = y1 - pad_in
    if n == 16:
        stroke, diag_w = 1, 1
    elif n <= 24:
        stroke, diag_w = 2, 2
    elif n <= 36:
        stroke, diag_w = 2, 3
    else:
        stroke, diag_w = 3, 4

    # Top bar (slight right lean like Azaro italic)
    lean = 1 if n >= 20 else 0
    g.rect(zx0 + lean, zy0, zx1, zy0 + stroke - 1, "C")
    if stroke >= 2:
        g.rect(zx0 + lean, zy0, zx1, zy0, "A")

    # Bottom bar
    g.rect(zx0, zy1 - stroke + 1, zx1 - lean, zy1, "C")
    if stroke >= 2:
        g.rect(zx0, zy1, zx1 - lean, zy1, "c")

    # Diagonal bar from top-right to bottom-left
    diag_top_x = zx1 - diag_w + 1
    diag_bot_x = zx0
    span_y = max(1, (zy1 - zy0))
    for y in range(zy0, zy1 + 1):
        frac = (y - zy0) / span_y
        bx = round(diag_top_x + (diag_bot_x - diag_top_x) * frac)
        for dx in range(diag_w):
            px = bx + dx
            if zx0 <= px <= zx1:
                cur = g.get(px, y)
                if cur == "K":
                    g.px(px, y, "c" if dx == diag_w - 1 and diag_w >= 2 else "C")

    # Red dissolve sparks on the bottom-right corner of the frame
    at = round(n * 1.56)
    span = max(4, round(n * 0.30))
    step = 1 if n < 24 else 2
    g.dissolve(at=at, span=span, seed=17 + n, keep="CAc", red_mix=0.55, step=step)

    # Guarantee at least two crisp R sparks on small grids if dissolve rolled low
    if sum(row.count("R") for row in g.p) < 2:
        g.px(n - 2, n - 3, "R")
        g.px(n - 3, n - 1, "R")

    return g


def main():
    OUT_DIR.mkdir(parents=True, exist_ok=True)
    for s in SIZES:
        g = build_compass(s)
        path = OUT_DIR / f"zwake-main{s}.txt"
        path.write_text(g.text(), encoding="utf-8")
        print(f"wrote {path} ({s}x{s})")


if __name__ == "__main__":
    main()
