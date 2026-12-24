# Run: python brand/logo/make-logo.py   builds every Azaro logo file in this folder from the italic 4 pixels
import importlib.util
import json
from pathlib import Path
from PIL import Image, ImageFilter

HERE = Path(__file__).parent
spec = importlib.util.spec_from_file_location("pixel_logo", HERE.parent / "pixel-logo.py")
pl = importlib.util.module_from_spec(spec)
spec.loader.exec_module(pl)
BLACK, YELLOW, AQUA, RED, WHITE = pl.BLACK, pl.YELLOW, pl.AQUA, pl.RED, pl.WHITE
BLUE = (0x4D, 0x9D, 0xFF)  # app palette blue, takes the red's place in the black on white logo
AQUA_SHADE, YELLOW_SHADE = (0x00, 0xA8, 0xA2), (0xD9, 0xA4, 0x00)  # edges and shadows of the shaped app icons
YELLOW_LIGHT, YELLOW_DARK = (0xFF, 0xFB, 0x8F), (0xA8, 0x7B, 0x00)  # bevel of the Files and Reader icons
AQUA_LIGHT, AQUA_DARK = (0xA0, 0xFF, 0xF9), (0x00, 0x70, 0x6C)  # depth of the Reader icon
GREY = (0xB8, 0xB8, 0xB8)  # the page edge of the Polish icon, the white page itself is WHITE
CLEAR = (0, 0, 0, 0)

# The three masters, all straight from the logo you picked (compare-final.png, italic 4)
clean = pl.pixel_grid(96, bar=False, shape=pl.ITALICS["italic"])
WORD = clean.copy()
pl.dissolve(WORD, **pl.DISSOLVES["line"])        # Azaro wordmark, 96 x 39
AZ = pl.az_only(clean)                           # AZ clean, for icons
AZ_DISSOLVE = pl.az_only(WORD)                   # AZ with the red dissolve, for big square spots


def grid(name, bg=BLACK):
    """Hand placed pixel map: . background, K black, Y yellow, C aqua, R red, y and c their shades, L light and d dark yellow, A light and e dark aqua"""
    rows = (HERE / name).read_text().split()
    pal = {".": bg, "K": BLACK, "Y": YELLOW, "C": AQUA, "R": RED, "y": YELLOW_SHADE, "c": AQUA_SHADE, "L": YELLOW_LIGHT, "d": YELLOW_DARK, "A": AQUA_LIGHT, "e": AQUA_DARK, "W": WHITE, "g": GREY}
    if bg == CLEAR:
        pal = {k: c if len(c) == 4 else c + (255,) for k, c in pal.items()}
    out = Image.new("RGBA" if bg == CLEAR else "RGB", (len(rows[0]), len(rows)))
    for y, row in enumerate(rows):
        for x, ch in enumerate(row):
            out.putpixel((x, y), pal[ch])
    return out


FAV16 = grid("fav16.txt")  # hand placed 16 px AZ, auto drawing is mush at this size
# Azaro Reader, shaped with no box around it so it has a silhouette like other apps (row 1 in brand/pdf-icon/compare-pdf-icon-shape.png).
# Brand spots (folder, favicon, social) stay on black
APPS = {app: {int(p.stem[len(app):]): grid(p.relative_to(HERE), CLEAR) for p in (HERE / where).glob(f"{app}[0-9]*.txt")}  # <app><size>.txt
        for app, where in (("pdf", "."), ("term", "."), ("code", "."), ("files", "apps/files"), ("voice", "apps/voice"), ("zwake-main", "apps/zwake-main"), ("polish", "apps/polish"))}  # pdf drawn by brand/pdf-icon/pdf-icon.py, term and code by brand/app-icons/app-icons.py, files by files-icons.py, voice by voice-icons.py, zwake-main by zwake-main-icons.py, polish by polish-icons.py


def scale(img, k):
    return img.resize((img.width * k, img.height * k), Image.NEAREST)


def fit(img, w, h, fill=0.9):
    """img scaled by the biggest whole number that fits fill of w x h, centred on black. Whole numbers keep pixels square"""
    k = max(1, min(int(w * fill) // img.width, int(h * fill) // img.height))
    out = Image.new(img.mode, (w, h), BLACK if img.mode == "RGB" else CLEAR)
    big = scale(img, k)
    out.paste(big, ((w - big.width) // 2, (h - big.height) // 2))
    return out


def icon(S, src=AZ):
    if S == 16:
        return FAV16
    if S < 64:
        return pl.az_native(S)  # below 64 the AZ is redrawn at that size: shrinking pixel art blurs it
    return fit(src, S, S)


def ringed(img):
    """1 px black outline around the shape, so yellow still reads on a white Explorer. The canvas grows 1 px each side"""
    out = Image.new("RGBA", (img.width + 2, img.height + 2), CLEAR)
    shape = Image.new("RGBA", out.size, CLEAR)
    shape.alpha_composite(img, (1, 1))
    out.paste(BLACK + (255,), mask=shape.getchannel("A").filter(ImageFilter.MaxFilter(3)))
    out.alpha_composite(shape)
    return out


def folder_icon(S):
    """AZ with no box, as wide as the square: 16 hand placed, 24 to 48 redrawn, 64 and up a 64 px AZ scaled"""
    if S == 16:
        return grid("fav16.txt", CLEAR)  # already full width, a ring would eat the letters
    w = (S if S < 64 else 64) - 2
    W = round(w * pl.VW / 720)
    while (az := pl.az_only(pl.pixel_grid(W, bar=False, shape=pl.ITALICS["italic"]))).width > w:
        W -= 1
    a = az.convert("RGBA")
    a.putdata([CLEAR if c[:3] == BLACK else c for c in a.get_flattened_data()])
    a = ringed(a)
    if S >= 64:  # the 96 master fits 256 only at 2x (192 wide), a 64 wide AZ fills it at 4x
        a = scale(a, S // 64)
    out = Image.new("RGBA", (S, S), CLEAR)
    out.alpha_composite(a, ((S - a.width) // 2, (S - a.height) // 2))
    return out


def app_icon(app, S):
    # Windows at 125% and 150% asks for 20, 30, 36 and 40, so those are drawn too. Bigger sizes scale the biggest grid that divides evenly
    grids = APPS[app]
    if S in grids:
        return grids[S]
    n = max((n for n in grids if S % n == 0), default=None) or max(n for n in grids if n <= S)
    return fit(grids[n], S, S, fill=1)


def ink(img, colour):
    """One colour logo on a transparent background: black for white pages, white for dark ones"""
    a = Image.eval(img.convert("L"), lambda v: 255 if v else 0)
    out = Image.new("RGBA", img.size, colour + (0,))
    out.putalpha(a)
    return out


def bw(img):
    """Black on white version: background white, red dissolve pixels blue, everything else black"""
    out = Image.new(img.mode, img.size)
    if img.mode == "RGBA":  # shaped icon: the shape goes black, its cut-outs and yellow (fold, A bar) white, the background stays clear
        swap = {CLEAR: CLEAR, BLACK + (255,): WHITE + (255,), YELLOW + (255,): WHITE + (255,), RED + (255,): BLUE + (255,), WHITE + (255,): WHITE + (255,)}
        out.putdata([swap.get(c, BLACK + (255,)) for c in img.get_flattened_data()])
        return out
    out.putdata([WHITE if c == BLACK else BLUE if c == RED else BLACK for c in img.get_flattened_data()])
    return out


def save(img, rel):
    p = HERE / rel
    p.parent.mkdir(parents=True, exist_ok=True)
    shaped = rel.startswith(("apps/", "bw/apps/"))
    if rel.startswith("bw/"):
        allowed = {WHITE, BLACK, BLUE}
    elif img.mode == "RGB" or shaped:
        allowed = {BLACK, YELLOW, AQUA, RED} | ({AQUA_SHADE, YELLOW_SHADE, YELLOW_LIGHT, YELLOW_DARK, AQUA_LIGHT, AQUA_DARK, WHITE, GREY} if shaped else set())
    else:
        allowed = {(0, 0, 0, 0), (0, 0, 0, 255), (255, 255, 255, 0), (255, 255, 255, 255)}
    if shaped:
        allowed = {c + (255,) for c in allowed} | {CLEAR}
    assert {c for _, c in img.getcolors(1 << 24)} <= allowed, f"{rel}: off-palette pixels"
    img.save(p)
    if (img.mode == "RGB" or shaped) and not rel.startswith("bw/"):  # every colour file gets its black on white twin under bw/
        save(bw(img), "bw/" + rel)


def save_ico(rel, sizes, black_on_white=False, draw=icon, twin=bw):
    if not black_on_white:
        save_ico("bw/" + rel, sizes, True, draw, twin)
    p = HERE / rel
    p.parent.mkdir(parents=True, exist_ok=True)
    imgs = [twin(draw(S)) if black_on_white else draw(S) for S in sizes]
    imgs[-1].save(p, sizes=[(S, S) for S in sizes], append_images=imgs[:-1])
    with Image.open(p) as ico:  # every size must be our own pixels, not one big image resampled by Pillow
        assert sorted(ico.info["sizes"]) == [(S, S) for S in sizes], f"{rel}: sizes {ico.info['sizes']}"
        for S, img in zip(sizes, imgs):
            ico.size = (S, S)
            assert ico.convert(img.mode).tobytes() == img.tobytes(), f"{rel}: {S} px was resampled"


def svg(img, rel, colour=None, bg=BLACK):
    """Pixel squares merged into runs per row, so the file scales to any size without blur"""
    if colour is None and bg == BLACK:
        svg(bw(img), "bw/" + rel, bg=WHITE)
    w, h = img.size
    hexc = lambda c: "#%02X%02X%02X" % c
    rects = []
    for y in range(h):
        x = 0
        while x < w:
            c = img.getpixel((x, y))
            if c == bg:
                x += 1
                continue
            x0 = x
            while x < w and img.getpixel((x, y)) == c:
                x += 1
            rects.append(f'<rect x="{x0}" y="{y}" width="{x - x0}" height="1" fill="{hexc(colour or c)}"/>')
    bg = "" if colour else f'<rect width="{w}" height="{h}" fill="{hexc(bg)}"/>'
    p = HERE / rel
    p.parent.mkdir(parents=True, exist_ok=True)
    p.write_text(f'<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {w} {h}" shape-rendering="crispEdges" role="img" aria-label="Azaro">'
                 f'<title>Azaro</title>{bg}{"".join(rects)}</svg>\n')


# Website
save_ico("web/favicon.ico", [16, 32, 48])
for S in (16, 32, 48):
    save(icon(S), f"web/favicon-{S}.png")
save(icon(180), "web/apple-touch-icon.png")
save(icon(192), "web/icon-192.png")
save(icon(512), "web/icon-512.png")
save(fit(WORD, 1200, 630), "web/og-image.png")
for folder, theme in (("web", "#000000"), ("bw/web", "#FFFFFF")):
    (HERE / folder / "site.webmanifest").write_text(json.dumps({
        "name": "Azaro", "short_name": "Azaro",
        "icons": [{"src": "icon-192.png", "sizes": "192x192", "type": "image/png"},
                  {"src": "icon-512.png", "sizes": "512x512", "type": "image/png"}],
        "theme_color": theme, "background_color": theme, "display": "standalone"}, indent=2) + "\n")

# Apps: Windows .ico and Linux hicolor theme sizes
save_ico("app/azaro.ico", [16, 24, 32, 48, 64, 128, 256])
for S in (16, 22, 24, 32, 48, 64, 128, 256, 512):
    save(icon(S), f"app/hicolor/{S}x{S}/apps/azaro.png")

# App icons, each in apps/<folder>/azaro-<folder>.ico
for app, folder in (("pdf", "pdf"), ("term", "terminal"), ("code", "code"), ("files", "files"), ("voice", "voice"), ("zwake-main", "zwake-main"), ("polish", "polish")):
    save_ico(f"apps/{folder}/azaro-{folder}.ico", [16, 20, 24, 30, 32, 36, 40, 48, 64, 128, 256], draw=lambda S: app_icon(app, S))
    for S in (16, 22, 24, 32, 48, 64, 128, 256, 512):
        save(app_icon(app, S), f"apps/{folder}/hicolor/{S}x{S}/apps/azaro-{folder}.png")

# Black on white has no shades, so the Reader twin is made from its flat grids, not from the shaded ones
FLAT_PDF = {int(p.stem[4:]): grid(p, CLEAR) for p in (HERE.parent / "pdf-icon").glob("page[0-9]*.txt")}


def flat_pdf(S):
    n = S if S in FLAT_PDF else max((n for n in FLAT_PDF if S % n == 0), default=None) or max(n for n in FLAT_PDF if n <= S)
    return fit(FLAT_PDF[n], S, S, fill=1)


save_ico("bw/apps/pdf/azaro-pdf.ico", [16, 20, 24, 30, 32, 36, 40, 48, 64, 128, 256], True, draw=flat_pdf)
for S in (16, 22, 24, 32, 48, 64, 128, 256, 512):
    save(bw(flat_pdf(S)), f"bw/apps/pdf/hicolor/{S}x{S}/apps/azaro-pdf.png")



# The Voice bars have no cut-outs, so their twin is solid. The usual swap would turn the yellow bars white on white
def solid(img):
    out = Image.new("RGBA", img.size)
    out.putdata([CLEAR if c == CLEAR else (BLUE if c == RED + (255,) else BLACK) + (255,) for c in img.get_flattened_data()])
    return out


save_ico("bw/apps/voice/azaro-voice.ico", [16, 20, 24, 30, 32, 36, 40, 48, 64, 128, 256], True, draw=lambda S: app_icon("voice", S), twin=solid)
for S in (16, 22, 24, 32, 48, 64, 128, 256, 512):
    save(solid(app_icon("voice", S)), f"bw/apps/voice/hicolor/{S}x{S}/apps/azaro-voice.png")

# The icon of .pdf files opened by Reader: the same page with text lines instead of the A. Resource 2 in the exe
def by_size(grids, S):
    n = S if S in grids else max((n for n in grids if S % n == 0), default=None) or max(n for n in grids if n <= S)
    return fit(grids[n], S, S, fill=1)


FILE_PDF = {int(p.stem[7:]): grid(p.relative_to(HERE), CLEAR) for p in HERE.glob("pdffile[0-9]*.txt")}
FLAT_FILE = {int(p.stem[4:]): grid(p, CLEAR) for p in (HERE.parent / "pdf-icon").glob("file[0-9]*.txt")}
SIZES_ICO = [16, 20, 24, 30, 32, 36, 40, 48, 64, 128, 256]
save_ico("apps/pdf/azaro-pdf-file.ico", SIZES_ICO, draw=lambda S: by_size(FILE_PDF, S))
save_ico("bw/apps/pdf/azaro-pdf-file.ico", SIZES_ICO, True, draw=lambda S: by_size(FLAT_FILE, S))

# Windows folder icon
save_ico("folder/folder.ico", [16, 24, 32, 48, 64, 128, 256], draw=folder_icon, twin=lambda img: ink(img, BLACK))
for folder in ("folder", "bw/folder"):
    (HERE / folder / "desktop.ini").write_text("[.ShellClassInfo]\r\nIconResource=folder.ico,0\r\n")

# Social
save(fit(AZ_DISSOLVE, 400, 400), "social/avatar-400.png")
save(fit(WORD, 1500, 500), "social/x-banner-1500x500.png")
save(fit(WORD, 1280, 640), "social/github-social-1280x640.png")
save(fit(WORD, 1584, 396), "social/linkedin-banner-1584x396.png")

# Plain PNGs at whole number scales, in colour on black and as one colour ink
for k in (1, 2, 4, 8, 16):
    save(scale(WORD, k), f"png/wordmark-{k}x.png")
    save(ink(scale(WORD, k), BLACK), f"png/wordmark-black-{k}x.png")
    save(ink(scale(WORD, k), WHITE), f"png/wordmark-white-{k}x.png")
for name, src in (("mark", AZ), ("mark-dissolve", AZ_DISSOLVE)):
    save(icon(512, src), f"png/{name}-512.png")
    save(ink(fit(src, 512, 512), BLACK), f"png/{name}-black-512.png")
    save(ink(fit(src, 512, 512), WHITE), f"png/{name}-white-512.png")

# SVG
svg(WORD, "svg/wordmark.svg")
svg(WORD, "svg/wordmark-black.svg", BLACK)
svg(square := pl.square(AZ, 64), "svg/mark.svg")
svg(square, "svg/mark-black.svg", BLACK)
svg(pl.square(AZ_DISSOLVE, 64), "svg/mark-dissolve.svg")

# Overview sheet of the main pieces, each at a whole number scale
tiles = [(scale(FAV16, 4), "favicon 16"), (scale(icon(32), 2), "32"), (scale(icon(48), 2), "48"),
         (icon(256), "app icon 256"), (fit(AZ_DISSOLVE, 256, 256), "avatar (dissolve)"),
         (scale(WORD, 8), "wordmark 8x")]
pad = 24
W = pad + sum(t.width + pad for t, _ in tiles[:5])
row_h = 256 + pad + tiles[5][0].height + pad
sheet = Image.new("RGB", (W, pad + 2 * row_h), (0x80, 0x80, 0x80))  # grey so the white tiles show their edges
for r, conv in enumerate((lambda i: i, bw)):
    top, x = pad + r * row_h, pad
    for t, _ in tiles[:5]:
        sheet.paste(conv(t), (x, top + (256 - t.height) // 2))
        x += t.width + pad
    sheet.paste(conv(tiles[5][0]), (pad, top + 256 + pad))
sheet.save(HERE / "overview.png")
print("logo pack written to", HERE)
