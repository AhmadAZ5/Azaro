# Azaro logo

Pixel art, italic woven AZ with a red dissolve (italic 4 in `brand/logo-drafts/compare-final.png`). Rebuild everything with `python brand/logo/make-logo.py`

| Use | File |
|---|---|
| Big logo (site header, docs, README) | `svg/wordmark.svg`, `png/wordmark-*x.png` |
| On white pages | `svg/wordmark-black.svg`, `png/wordmark-black-*x.png` |
| On dark pages without the black box | `png/wordmark-white-*x.png` |
| Square logo | `svg/mark.svg`, `png/mark-512.png` |
| Square logo for big spots | `svg/mark-dissolve.svg`, `png/mark-dissolve-512.png` |
| Website | `web/` (favicon.ico, favicon-16/32/48, apple-touch-icon, icon-192/512, site.webmanifest, og-image) |
| Windows app | `app/azaro.ico` (16 to 256) |
| Azaro Reader exe and window | `apps/pdf/azaro-pdf.ico`, Linux `apps/pdf/hicolor/<size>/apps/azaro-pdf.png` |
| `.pdf` files opened by Azaro Reader | `apps/pdf/azaro-pdf-file.ico`, the page with lines instead of the A |
| Azaro Terminal exe and window | `apps/terminal/azaro-terminal.ico`, Linux `apps/terminal/hicolor/<size>/apps/azaro-terminal.png` |
| Azaro Code exe and window | `apps/code/azaro-code.ico`, Linux `apps/code/hicolor/<size>/apps/azaro-code.png` |
| Azaro Files exe and window | `apps/files/azaro-files.ico`, Linux `apps/files/hicolor/<size>/apps/azaro-files.png` |
| Azaro Voice exe, window and tray | `apps/voice/azaro-voice.ico`, Linux `apps/voice/hicolor/<size>/apps/azaro-voice.png` |
| Azaro Zwake Main exe and window | `apps/zwake-main/azaro-zwake-main.ico`, Linux `apps/zwake-main/hicolor/<size>/apps/azaro-zwake-main.png` |
| Linux app | `app/hicolor/<size>/apps/azaro.png`, copy into `~/.local/share/icons/hicolor` |
| Windows folder | copy `folder/folder.ico` and `folder/desktop.ini` into the folder, then run `attrib +s "<folder>"` and `attrib +h +s "<folder>\desktop.ini"` |
| Social | `social/` avatar 400, X banner, GitHub social preview, LinkedIn banner |
| Black on white, any of the above | `bw/`, same folders and names, solid white background, the red dissolve turns blue `#4D9DFF` |

Rules

1- black background for the colour logo, on white use the black version

2- scale by whole numbers only (2x, 3x, 4x), anything else blurs the pixels

3- 16 px is hand placed in `fav16.txt`, 22 to 48 px are redrawn at their size, 64 px and up are the 96 px logo scaled. The folder icon has no box and a black outline, its 64 px and up are a 64 px AZ scaled so it fills the width

4- app icons are shaped, no box behind them: grids on a clear background, one per size Windows asks for (`pdf16.txt` to `pdf48.txt` drawn flat by `brand/pdf-icon/pdf-icon.py` then shaded by `brand/pdf-icon/pdf-depth.py`, which also writes the file icon grids `pdffile16.txt` to `pdffile48.txt`, `term16.txt` to `term48.txt` and `code16.txt` to `code48.txt` drawn by `brand/app-icons/app-icons.py`, `apps/files/files16.txt` to `files48.txt` by `brand/app-icons/files-icons.py`, `apps/voice/voice16.txt` to `voice48.txt` by `brand/app-icons/voice-icons.py`, `apps/zwake-main/zwake-main16.txt` to `zwake-main48.txt` by `brand/app-icons/zwake-main-icons.py`), bigger sizes are scaled by whole numbers
