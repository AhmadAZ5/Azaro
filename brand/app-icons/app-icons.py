# Run: python brand/app-icons/app-icons.py   draws terminal icon directions and a first icon idea for every Azaro app, writes brand/app-icons/compare-*.png
import importlib.util
from pathlib import Path
from PIL import Image, ImageDraw

HERE = Path(__file__).parent
spec = importlib.util.spec_from_file_location("pdf_icon", HERE.parent / "pdf-icon" / "pdf-icon.py")
pi = importlib.util.module_from_spec(spec)
spec.loader.exec_module(pi)  # reuses its Grid and palette, it also rewrites its own compare sheets (same pixels every run)
Grid, SHAPE, K12, img = pi.Grid, pi.SHAPE, pi.K12, pi.img
N = 32


def poly(g, pts, c):
    m = Image.new("L", (N, N))
    ImageDraw.Draw(m).polygon(pts, fill=255)
    for y in range(N):
        for x in range(N):
            if m.getpixel((x, y)):
                g.px(x, y, c)


def lean(pts, base):
    return [(x + K12 * (base - y), y) for x, y in pts]


def shade(g, x0, y0, x1, y1, c="c", e=2):
    g.rect(x1 - e + 1, y0, x1, y1, c)
    g.rect(x0, y1 - e + 1, x1, y1, c)


def corner(g, at=48, span=12, keep="K", seed=1, push=(2, 2)):
    g.dissolve(lambda x, y: x + y >= at, lambda x, y: (x + y - at) / span, seed, keep=keep, push=push, red_mix=0.4)


def rounded(g, x0, y0, x1, y1, c, r=2):
    g.rect(x0, y0, x1, y1, c)
    for i in range(r):
        for j in range(r - i):
            for x, y in ((x0 + j, y0 + i), (x1 - j, y0 + i), (x0 + j, y1 - i), (x1 - j, y1 - i)):
                g.px(x, y, ".")


# Terminal directions
def t1():  # window: yellow title bar, black prompt cut in
    g = Grid(N)
    rounded(g, 1, 3, 30, 29, "C")
    shade(g, 1, 3, 30, 29)
    g.rect(2, 3, 29, 8, "Y"); g.rect(28, 4, 29, 8, "y")
    g.line(6, 13, 11, 18, "K", w=3); g.line(11, 18, 6, 23, "K", w=3)
    g.rect(14, 22, 22, 23, "K")
    corner(g, at=49)
    return g


def t2():  # the prompt is the shape: italic yellow > and an aqua cursor block that dissolves
    g = Grid(N)
    poly(g, lean([(2, 3), (8, 3), (20, 15), (8, 27), (2, 27), (14, 15)], 27), "Y")
    poly(g, lean([(8, 27), (2, 27), (14, 15), (20, 15)], 27), "y")
    g.rect(19, 22, 30, 28, "C"); g.rect(19, 27, 30, 28, "c")
    g.dissolve(lambda x, y: x >= 24 and y >= 20, lambda x, y: (x - 24) / 7, 3, push=(1, 1), red_mix=0.45)
    return g


def t3():  # old screen: aqua monitor, black screen with a yellow prompt, yellow stand
    g = Grid(N)
    rounded(g, 1, 2, 30, 23, "C")
    shade(g, 1, 2, 30, 23)
    g.rect(4, 5, 26, 19, "K")
    g.line(7, 8, 11, 12, "Y", w=2); g.line(11, 12, 7, 16, "Y", w=2)
    g.rect(14, 15, 20, 16, "Y")
    g.rect(12, 24, 19, 26, "y"); g.rect(7, 27, 24, 29, "Y"); g.rect(7, 29, 24, 29, "y")
    g.dissolve(lambda x, y: y <= 23 and x + y >= 44, lambda x, y: (x + y - 44) / 9, 4, keep="KY", push=(2, 2), red_mix=0.4)
    return g


def t4():  # the logo's italic A woven with an aqua bar that runs on into a cursor
    g = Grid(N)
    A = lambda pts: lean(pts, 27)
    poly(g, A([(1, 27), (6, 27), (12, 8), (11, 4), (8, 4)]), "Y")
    g.rect(0, 15, 31, 17, "C"); g.rect(0, 17, 31, 17, "c")
    poly(g, A([(8, 4), (11, 4), (19, 27), (14, 27)]), "y")
    g.rect(22, 25, 31, 27, "C")
    g.dissolve(lambda x, y: x >= 22 and y >= 14, lambda x, y: (x - 22) / 9, 5, keep="Yy", push=(1, 1), red_mix=0.45)
    return g


def tblack(outline=False, edge=False, italic=False, bar_shade=False):
    """Window with the colours moved: black inside, aqua title bar, yellow prompt"""
    g = Grid(N)
    rounded(g, 1, 3, 30, 29, "C" if outline or edge else "K")
    if outline:
        g.rect(2, 4, 29, 28, "K")
    if edge:
        g.rect(1, 4, 28, 27, "K")
        shade(g, 1, 3, 30, 29)
    g.rect(2, 3, 29, 8, "C"); g.rect(1, 4, 30, 8, "C")
    if bar_shade:
        g.rect(1, 8, 30, 8, "c"); g.rect(29, 4, 30, 8, "c")
    if italic:
        g.line(8, 13, 12, 18, "Y", w=3); g.line(12, 18, 6, 23, "Y", w=3)
    else:
        g.line(6, 13, 11, 18, "Y", w=3); g.line(11, 18, 6, 23, "Y", w=3)
    g.rect(14, 22, 22, 23, "Y")
    g.dissolve(lambda x, y: x + y >= 49, lambda x, y: (x + y - 49) / 12, 1, keep="Y", push=(2, 2), red_mix=0.55)
    return g


# One idea per app

def repo():  # git branch: aqua trunk with two commits, a yellow branch going off
    g = Grid(N)
    g.rect(7, 4, 10, 27, "C")
    g.line(10, 21, 22, 12, "Y", w=3, h=3)
    rounded(g, 4, 1, 13, 9, "C"); shade(g, 4, 1, 13, 9)
    rounded(g, 4, 22, 13, 30, "C"); shade(g, 4, 22, 13, 30)
    rounded(g, 19, 4, 28, 12, "Y"); shade(g, 19, 4, 28, 12, "y")
    g.dissolve(lambda x, y: x >= 24 and y <= 13, lambda x, y: (x - 24) / 5, 6, push=(1, -1), red_mix=0.45)
    return g


def tree():  # yellow folder with a black tree cut in
    g = Grid(N)
    g.rect(1, 4, 12, 9, "Y"); g.px(12, 4, "."); g.px(11, 4, ".")
    g.rect(1, 8, 30, 28, "Y"); shade(g, 1, 8, 30, 28, "y")
    g.rect(6, 12, 7, 24, "K")
    for y in (15, 23):
        g.rect(6, y, 13, y + 1, "K"); g.rect(15, y - 2, 22, y + 3, "C")
    g.rect(15, 14, 22, 16, "C")
    corner(g, at=47, span=11, keep="KC")
    return g


def media():  # italic play triangle, the tip dissolves
    g = Grid(N)
    poly(g, lean([(4, 2), (28, 16), (4, 30)], 30), "C")
    poly(g, lean([(4, 30), (28, 16), (25, 16), (4, 27)], 30), "c")
    poly(g, lean([(9, 10), (17, 16), (9, 22)], 30), "Y")
    g.dissolve(lambda x, y: x >= 23, lambda x, y: (x - 23) / 7, 7, keep="Y", push=(1, 1), red_mix=0.45)
    return g


def video():  # clapperboard with yellow and black stripes
    g = Grid(N)
    g.rect(2, 12, 29, 29, "C"); shade(g, 2, 12, 29, 29)
    poly(g, [(2, 4), (27, 1), (28, 7), (3, 10)], "Y")
    for x in range(0, N, 7):
        poly(g, [(x + 4, 1), (x + 7, 1), (x + 5, 10), (x + 2, 10)], "K")
    poly(g, [(0, 0), (31, 0), (31, 1), (27, 1), (2, 4), (0, 4)], ".")
    poly(g, [(3, 10), (28, 7), (31, 7), (31, 11), (0, 11), (0, 10)], ".")
    g.rect(2, 11, 29, 11, ".")
    g.rect(6, 16, 25, 17, "K"); g.rect(6, 21, 18, 22, "K")
    corner(g, at=48, keep="K")
    return g


def distro():  # three stacked layers, the system
    g = Grid(N)
    for o, c in ((14, "c"), (12, "C"), (7, "c"), (5, "C"), (0, "y")):
        poly(g, [(16, 3 + o), (30, 10 + o), (16, 17 + o), (2, 10 + o)], c)
    poly(g, [(16, 2), (30, 9), (16, 16), (2, 9)], "Y")
    g.dissolve(lambda x, y: x + y >= 41, lambda x, y: (x + y - 41) / 10, 8, push=(2, 2), red_mix=0.4)
    return g


def azaroify():  # equalizer bars, the last one flies off upward
    g = Grid(N)
    for i, (h, c) in enumerate(((13, "C"), (23, "Y"), (17, "C"), (27, "Y"), (19, "C"))):
        x = 1 + i * 6
        top = 29 - h
        g.rect(x, top, x + 4, 29, c)
        g.rect(x + 4, top, x + 4, 29, c.lower() if c in "CY" else c)
    g.dissolve(lambda x, y: x >= 25 and y <= 16, lambda x, y: (16 - y) / 6, 9, push=(1, -1), red_mix=0.5)
    return g


# Code directions
def c1():  # italic </>, aqua brackets shaded on their lower half, yellow slash
    g = Grid(N)
    for x0, x1 in ((12, 4), (19, 27)):
        g.line(x0, 6, x1, 15, "C", w=4); g.line(x1, 16, x0, 25, "c", w=4)
    g.line(20, 2, 12, 29, "Y", w=3); g.line(22, 2, 14, 29, "y")
    corner(g, at=45, span=10, keep="Yy")
    return g


def c2():  # Terminal 5's window with a yellow </> where the prompt was, so the two read as siblings
    g = Grid(N)
    rounded(g, 1, 3, 30, 29, "K")
    g.rect(2, 3, 29, 8, "C"); g.rect(1, 4, 30, 8, "C")
    g.line(11, 12, 6, 17, "Y", w=2); g.line(6, 17, 11, 22, "Y", w=2)
    g.line(18, 11, 14, 24, "Y", w=2)
    g.line(20, 12, 25, 17, "Y", w=2); g.line(25, 17, 20, 22, "Y", w=2)
    g.dissolve(lambda x, y: x + y >= 49, lambda x, y: (x + y - 49) / 12, 1, keep="Y", push=(2, 2), red_mix=0.55)
    return g


def c3():  # italic { } in aqua with a yellow cursor between them
    s = Grid(N)
    for m in (lambda x: x, lambda x: N - 1 - x):  # left brace, then mirrored for the right one
        for x0, y0, x1, y1 in ((8, 3, 13, 5), (7, 5, 9, 26), (4, 14, 6, 16), (8, 26, 13, 28)):
            for y in range(y0, y1 + 1):
                for x in range(min(m(x0), m(x1)), max(m(x0), m(x1)) + 1):
                    s.px(x, y, "C" if y <= 15 else "c")
    s.rect(15, 9, 16, 22, "Y")
    # lean the whole drawing row by row around the middle, leaning each stroke on its own left the curves jagged
    g = Grid(N)
    for y in range(N):
        for x in range(N):
            if s.p[y][x] != ".":
                g.px(x + round(K12 * (16 - y)), y, s.p[y][x])
    corner(g, at=46, span=10, keep="Y")
    return g


def c4():  # editor page: aqua line number gutter, code lines in yellow and aqua, the last line still being typed
    g = Grid(N)
    rounded(g, 1, 2, 30, 29, "K")
    g.rect(1, 4, 5, 27, "C"); g.rect(2, 2, 5, 29, "C"); g.rect(5, 2, 5, 29, "c")
    for y, x0, x1, c in ((6, 8, 19, "Y"), (10, 11, 25, "C"), (14, 11, 21, "C"), (18, 14, 27, "Y"), (22, 11, 17, "C")):
        g.rect(x0, y, x1, y + 1, c)
    g.rect(8, 25, 9, 27, "Y")
    g.dissolve(lambda x, y: x + y >= 46, lambda x, y: (x + y - 46) / 12, 2, keep="", push=(2, 2), red_mix=0.55)
    return g


CODE = [("Code", [("1 italic </>", c1), ("2 Terminal's sibling", c2), ("3 braces and a cursor", c3), ("4 editor page", c4)])]
PDF = pi.img((Path(HERE.parent / "logo" / "pdf32.txt")).read_text(), SHAPE)
ROWS = [("Terminal", [("1 window", t1), ("2 the prompt is the shape", t2), ("3 old screen", t3), ("4 A with a cursor bar", t4)]),
        ("Terminal, black inside", [("5 plain", tblack), ("6 aqua outline", lambda: tblack(outline=True)),
                                    ("7 aqua shaded edge", lambda: tblack(edge=True, bar_shade=True)),
                                    ("8 shaded, italic prompt", lambda: tblack(edge=True, bar_shade=True, italic=True))]),
        ("Every app", [("PDF (done)", None), ("Code (done)", c4), ("Repo", repo), ("Tree", tree),
                       ("Media", media), ("Video Editor", video), ("Distro", distro), ("Azaroify", azaroify)])]
def make_sheet(ROWS, out, k=5):
  pad, lab = 20, 18
  tile = N * k
  cols = max(len(r[1]) for r in ROWS)
  H = pad + sum(lab + 2 * tile + 4 + 40 + pad for _ in ROWS) + 30 * len(ROWS)
  sheet = Image.new("RGB", (pad + cols * (tile + pad), H), (0x50, 0x50, 0x50))
  d = ImageDraw.Draw(sheet)
  top = pad
  for title, items in ROWS:
      d.text((pad, top), title, fill=(255, 255, 255))
      top += 24
      for i, (name, fn) in enumerate(items):
          if fn:
              text = fn().text()
              assert all(len(r) == N for r in text.split()) and len(text.split()) == N
              (HERE / f"{title.split()[0].lower()}-{name.split()[0].lower()}.txt").write_text(text)
              pic = img(text, SHAPE)
          else:
              pic = PDF
          x = pad + i * (tile + pad)
          d.text((x, top), name, fill=(255, 255, 255))
          for r, bg in enumerate(((0x20, 0x20, 0x20), (0xF3, 0xF3, 0xF3))):
              box = Image.new("RGBA", (tile, tile), bg + (255,))
              box.alpha_composite(pic.resize((tile, tile), Image.NEAREST))
              sheet.paste(box.convert("RGB"), (x, top + lab + r * (tile + 4)))
          small = Image.new("RGBA", (tile, 40), (0x20, 0x20, 0x20, 255))
          small.alpha_composite(pic, ((tile - N) // 2, 4))  # real size
          sheet.paste(small.convert("RGB"), (x, top + lab + 2 * (tile + 4)))
      top += lab + 2 * (tile + 4) + 40 + pad + 6
  sheet.save(HERE / out)
  print("wrote", HERE / out)


make_sheet(ROWS, "compare-app-icons.png")
make_sheet(ROWS[:2], "compare-terminal-icons.png", k=8)
make_sheet(CODE, "compare-code-icons.png", k=8)


# The picked terminal (5 plain) drawn natively at every size Windows asks for, same sizes as the PDF icon
def term_at(n):
    rnd, s = pi.rnd, n / 32
    g = Grid(n)
    e = max(1, rnd(n / 16))
    x0, x1, y0, y1 = rnd(s), n - 1 - rnd(s), rnd(3 * s), n - 1 - rnd(2 * s)
    rounded(g, x0, y0, x1, y1, "K", r=e)
    g.rect(x0 + e, y0, x1 - e, y0 + rnd(6 * s) - 1, "C"); g.rect(x0, y0 + e, x1, y0 + rnd(6 * s) - 1, "C")
    w = max(1, rnd(3 * s) if n >= 24 else 1)
    g.line(rnd(6 * s), rnd(13 * s), rnd(11 * s), rnd(18 * s), "Y", w=w)
    g.line(rnd(11 * s), rnd(18 * s), rnd(6 * s), rnd(23 * s), "Y", w=w)
    g.rect(rnd(14 * s), rnd(22 * s), rnd(22 * s), rnd(22 * s) + max(1, rnd(2 * s)) - 1, "Y")
    at, span = rnd(49 * s), rnd(12 * s)
    g.dissolve(lambda x, y: x + y >= at, lambda x, y: (x + y - at) / span, n, keep="Y", push=(e, e), red_mix=0.55)
    return g


# The picked Code icon (4 editor page) drawn natively at the same sizes, straight into brand/logo where make-logo.py reads it
def code_at(n):
    rnd, s = pi.rnd, n / 32
    g = Grid(n)
    e = max(1, rnd(2 * s))
    x0, x1, y0, y1 = rnd(s), n - 1 - rnd(s), rnd(2 * s), n - 1 - rnd(2 * s)
    rounded(g, x0, y0, x1, y1, "K", r=e)
    gw = max(3, rnd(5 * s))
    for y in range(n):  # the gutter takes over the body's left columns, so it keeps the rounded corners
        for x in range(x0, x0 + gw):
            if g.p[y][x] == "K":
                g.px(x, y, "c" if x == x0 + gw - 1 else "C")
    h = max(1, rnd(2 * s))
    for y, a, b, c in ((6, 8, 19, "Y"), (10, 11, 25, "C"), (14, 11, 21, "C"), (18, 14, 27, "Y"), (22, 11, 17, "C")):
        g.rect(rnd(a * s), rnd(y * s), rnd(b * s), rnd(y * s) + h - 1, c)
    bottom = min(rnd(27 * s), y1 - e)
    g.rect(rnd(8 * s), min(rnd(25 * s), bottom - 1), rnd(8 * s) + h - 1, bottom, "Y")
    at, span = rnd(46 * s), max(1, rnd(12 * s))
    g.dissolve(lambda x, y: x + y >= at, lambda x, y: (x + y - at) / span, n, push=(e, e), red_mix=0.55)
    return g


def sizes_strip(folder, prefix, out):
    strip = Image.new("RGB", (20 + sum(n * 4 + 20 for n in sizes), 2 * (48 * 4 + 20) + 80), (0x50, 0x50, 0x50))
    x = 20
    for n in sizes:
        pic = img((folder / f"{prefix}{n}.txt").read_text(), SHAPE)
        for r, bg in enumerate(((0x20, 0x20, 0x20), (0xF3, 0xF3, 0xF3))):
            box = Image.new("RGBA", (n * 4, n * 4), bg + (255,))
            box.alpha_composite(pic.resize((n * 4, n * 4), Image.NEAREST))
            strip.paste(box.convert("RGB"), (x, 20 + r * (48 * 4 + 20)))
        small = Image.new("RGBA", (n + 8, n + 8), (0x20, 0x20, 0x20, 255))
        small.alpha_composite(pic, (4, 4))
        strip.paste(small.convert("RGB"), (x, 2 * (48 * 4 + 20) + 10))
        x += n * 4 + 20
    strip.save(HERE / out)
    print("wrote", HERE / out)


sizes = (16, 20, 24, 30, 32, 36, 40, 48)
for n in sizes:
    for draw, folder, prefix in ((term_at, HERE, "term"), (code_at, HERE.parent / "logo", "code")):
        t = draw(n).text()
        assert all(len(r) == n for r in t.split()) and len(t.split()) == n
        (folder / f"{prefix}{n}.txt").write_text(t)
sizes_strip(HERE, "term", "compare-terminal-icon-sizes.png")
sizes_strip(HERE.parent / "logo", "code", "compare-code-icon-sizes.png")
