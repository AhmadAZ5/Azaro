# Dropoff

Where work stopped each time I said stop. Newest on top, each entry only has what's new since the one below it. App notes live in my vault under Azaro

## 29 Nov 2026, PDF reader stop

### Done
1- Azaro PDF v0.2 committed and pushed on branch `azaro-pdf-v0.2` (`6aff672`), this dropoff file added there too (`f30ac82`)
2- dropoff moved from the vault into this repo root
3- global rules: "stop" updates the root `dropoff.md`, "continue from last dropoff" reads the dropoff, code and plans then asks me a, b or c, copied into my vault note Claude Rules
4- VOCAB updated

### State
a- `azaro-pdf-v0.2` is not merged into main yet
b- `Apps/Azaro PDF/src/viewer.rs` changed and `Apps/Azaro PDF/build.rs` is new, both from the logo session (exe icon), not committed
c- `brand/`, `Apps/Azaro Terminal/herdr/` and the root `.gitignore` are still uncommitted
d- clickable links plan still waiting for my go

### Next
1- merge `azaro-pdf-v0.2` into main once the icon work lands
2- clickable links, then CCITT scans, then Type1 outlines and copy text

## 29 Nov 2026, logo

### Done
1- picked the Azaro logo: pixel art from k3 kufi, italic AZ, kufi aro, red dissolve with a thin line (italic 4 in `brand/compare-final.png`)
2- `brand/logo/` has every size and type: wordmark and AZ mark as SVG and PNG, web favicons and manifest, Windows .ico, Linux hicolor icons, folder icon with desktop.ini, social avatar and banners, README with where each file goes
3- 16 px favicon is hand placed (`brand/logo/fav16.txt`), every PNG and .ico is checked for palette colours and exact pixels
4- `brand/pixel-logo.py` builds all the compare sheets, `brand/logo/make-logo.py` builds the pack
5- `brand/palette.md` says the logo is chosen and red is only for the dissolve

### State
a- nothing committed, brand folder and logo pack are all new files
b- brand PRD still says "No logo is fixed yet"

### Next
1- update the brand PRD logo section and commit
2- test the icons in a browser tab, Explorer and a Linux desktop
3- hand place 22 and 24 px icons if they look rough
4- put `app/azaro.ico` into the Azaro PDF exe

## 29 Nov 2026

### Done
1- Azaro PDF is an exe now: `D:\AZ\Azaro\Apps\Azaro PDF\dist\azaro-reader.exe` (v0.2, 1.7 MB)
2- renderer: JPEG and Flate images with masks, blend modes, annotations already in a file get drawn
3- fonts: system fonts in place of fonts that aren't embedded (fixed WikiPath showing empty), real CFF glyphs (kasprzak paper), ToUnicode for search, symbolic TrueType subsets from LibreOffice (fixed my CV showing no letters)
4- UI in the Azaro palette: tabs, toolbar, thumbnails sidebar, status bar with live RAM
5- Ctrl+O dialog, Ctrl+G go to page, typed zoom, session restore (tabs, page, zoom) saved next to the exe, nothing on C
6- search (Ctrl+F) across all pages with yellow highlights, orange for the current match
7- edits: highlight, underline, strike, ink, box, ellipse, sticky note, undo and redo, Ctrl+S saves into the PDF without touching the original bytes, asks before closing with unsaved edits
8- a page that crashes the engine shows blank instead of closing the app
9- RAM: 16 to 21 MB on a 191 page PDF, idle trim after 10 s
10- 21 tests pass, PRD, README and the Azaro PDF vault note updated

### State
a- nothing committed yet, all of it sits as changes in the repo
b- plan for clickable links is written and waiting for my go (links.rs, hover hand cursor, only http, https and mailto open)

### Next
1- clickable links
2- CCITT for black and white scans (Milliken book is blank)
3- real Type1 outlines, copy text, move or delete saved annotations
4- crash journal for unsaved edits, the 15 PDF RAM test
