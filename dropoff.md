# Dropoff

Where work stopped each time I said stop. Newest on top, each entry only has what's new since the one below it. App notes live in my vault under Azaro

## 3 Dec 2026, Azaro Files icon picked and committed

### Done
1- picked the Files icon: 1c, the yellow folder with a bevel and an aqua card, only the card has a line on it
2- grids at 16 to 48 px, `.ico`, Linux PNGs and black on white set in `brand/logo/apps/files` and `bw/apps/files`, two new yellows (`#FFFB8F`, `#A87B00`) in `palette.md`
3- icon wired into the exe, window and taskbar, 5 tests pass, new build in `Apps/Azaro Files/dist/Azaro Files.exe`
4- committed on `azaro-pdf-v0.2`: `e2b2de0` (Files v0.1 and its icon) and `28b5e2b` (brand work: Code icon, folder icon, drafts sorted into folders), not pushed

### State
a- Files was opened once for me to try, no feedback yet, icon not checked by eye in Explorer or the taskbar
b- still uncommitted: the PDF work, `Apps/Azaro Zwake/` (not from this session), `dropoff.md` and two tracked `__pycache__` files under `brand/`
c- PDF, Terminal and Code grids are still loose in `brand/logo`, only Files keeps them in its `apps/` folder

### Next
1- try Azaro Files and fix what feels wrong
2- folder button and clickable file paths in Azaro Terminal
3- Files v0.2 (file ops, recursive search)
4- push `azaro-pdf-v0.2`

## 3 Dec 2026, Azaro Files v0.1 and icon options

### Done
1- renamed `Apps/Azaro Tree` to `Apps/Azaro Files` across `README.md`, `Apps/README.md`, and `docs/Azaro Brand Product Requirements Document.md`, wrote v1 PRD at `Apps/Azaro Files/docs/Azaro Files Product Requirements Document.md`, committed and pushed on `azaro-pdf-v0.2` (`7c1bc80`)
2- built Azaro Files v0.1 in Rust (`Cargo.toml`, `build.rs`, `src/font.rs`, `src/fs.rs`, `src/platform.rs`, `src/draw.rs`, `src/main.rs`): pure GUI window (`winit` + `softbuffer` + `tiny-skia` + `ttf-parser`), drives/pins/lazy folder tree, breadcrumbs and editable path bar, live filter, natural sort, virtualized list view, single-instance named pipe (`\\.\pipe\AzaroFilesOpen`) with `--select <file>`, smart opening into `Azaro Reader.exe` / `Azaro Code.exe` / OS default, and `Open in Terminal`
3- 5 unit tests pass, release built (`Apps/Azaro Files/dist/Azaro Files.exe`, 1,129,472 bytes, uses fallback `brand/logo/app/azaro.ico`), smoke tested (`--select` + IPC folder switch, 11.58 MB private RAM)
4- generated 4 icon options in `brand/app-icons/compare-files-icons.png` (via `brand/app-icons/files-icons.py`, grids `files-1.txt` to `files-4.txt`) compared side-by-side against `PDF (done)`, `Terminal (done)`, and `Code (done)`

### State
a- on branch `azaro-pdf-v0.2`; uncommitted from this session: `Apps/Azaro Files/` (`README.md`, `.gitignore`, `Cargo.toml`, `Cargo.lock`, `build.rs`, `src/`), `brand/app-icons/` (`files-icons.py`, `files-1..4.txt`, `compare-files-icons.png`), plus `dropoff.md`
b- `Apps/Azaro Files/dist/Azaro Files.exe` is built (not in git)
c- `brand/logo/apps/files/` is not created yet, waiting for icon pick (1, 2, 3, or 4) from `brand/app-icons/compare-files-icons.png`

### Next
1- pick icon 1, 2, 3, or 4 from `brand/app-icons/compare-files-icons.png`, generate `brand/logo/apps/files/azaro-files.ico` (+ `bw/` and `hicolor` PNGs), wire into `Apps/Azaro Files/build.rs`, and commit v0.1
2- wire folder button + clickable file paths (`Reveal in Azaro Files` / `Open`) in `Apps/Azaro Terminal`
3- Azaro Files v0.2 (file ops + recursive search), v0.3 (tabs + thumbnail grid), and `Azaro Photos` spike for PNGs

## 3 Dec 2026, Azaro Code parked

### Done
1- research copied into the repo (`Apps/Azaro Code/docs`): Editor Research, Languages, Markdown, Notebooks, links in `docs/research/Sources.md`, all linked from `docs/README.md`. The vault notes stay as they were
2- my test files in `D:\Dev\scratch` deleted (js-spike, reader-zip, reader-test.png and zwake are other sessions', left alone)

### State
a- Code is parked: the editor test build, tree-sitter grammar DLLs and the markdown reader and preview are all committed on `azaro-pdf-v0.2`
b- the exe and DLLs in `Apps/Azaro Code/dist` are not in git, `cargo build --release` and `./build-grammars.sh` make them again

### Next
1- when I come back to Code: talk through the plan first, then v0.1 (folder sidebar, tabs, undo, selection, the other 14 grammars, then LSP with rust-analyzer)

## 3 Dec 2026, Azaro Reader HTML engine spikes (JS + CSS)

### Done
1- found why my lectures show only text: every ML lecture (`D:\Uni\Y3S1\Machine Learning\Material\Html`) has a `<script>` and 6 draw on `<canvas>`, our HTML engine has no JS
2- JS spike in `D:\Dev\scratch\js-spike` (throwaway, not in the repo): Boa vs QuickJS vs V8 on all 9 lectures
   a- QuickJS wins: lecture 08 loads in 144 ms, 4 ms per click, 11 to 13 MB RAM, about 1 MB exe
   b- Boa is 4 to 5x slower and adds 10 MB, WebView2 would be 80 to 150 MB per tab
3- CSS spike (`src/css.rs` in the same folder): own parser, cascade and `var()` plus taffy for flex/grid, a whole lecture lays out in under 8 ms, a JS change relayouts in 0.03 ms
4- results in `Apps/Azaro PDF/docs/HTML Engine Spike.md` and `docs/research/HTML Engine Spike Raw.md`, linked from `docs/README.md`
5- Azaro docs go in the app's `docs/` from now on, not the vault (moved the spike notes out of `Azaro/PDF` in the vault)

### State
a- new uncommitted files: `Apps/Azaro PDF/docs/HTML Engine Spike.md`, `docs/research/HTML Engine Spike Raw.md`, plus the `docs/README.md` link
b- reader source untouched by this session, the earlier `src/html.rs` table/block fix plan and the WebView2 plan are parked
c- open question for me: add an Azaro exception to global claude rule 6 (vault vs app docs)

### Next
1- phased build plan for our own HTML engine on QuickJS + taffy (DOM tree, CSS + layout, canvas, widgets, events), written in `docs/`, each phase with a lecture that must work
2- then build phase 1

## 3 Dec 2026, Azaro Reader single-instance, blue link text, 1-row ribbon, and page nav

### Done
1- Finished and verified all WIP items in `Apps/Azaro PDF/src/viewer.rs` (with `Cargo.toml`, `src/platform.rs`, `src/main.rs`, `src/html.rs`):
   - single-instance Windows named-pipe IPC (`\\.\pipe\AzaroReaderOpen`, plus Unix socket) opens files/tabs in the existing window and focuses it instead of duplicating `session.txt`
   - compact/collapse ribbon chevron on the tab bar (`Act::CompactRibbon`)
   - floating right-click dark context menu (replaces right-click pan; Middle-click and Pan tool keep panning)
   - clickable links render as blue text (`#2563EB`) without forced blue lines: `tint_text()` in `src/ui.rs` recolors dark PDF link glyphs while preserving light backgrounds/colors, and `src/html.rs` keeps clickable `<a>` text `#2563EB` without forced underlines
2- Fixed ribbon resizing & overflow (`src/viewer.rs`, `I_MORE` in `src/ui.rs`):
   - ribbon stays strictly 1 row tall with an overflow `»` dropdown (`Act::Overflow`) instead of wrapping vertically into many rows, auto-hides when window vertical space is too tight, and avoids crowding narrow tabs
3- Added brief bottom-right floating navigation widget (`src/viewer.rs`):
   - `^` / `v` buttons step page-by-page (`PrevPage` / `NextPage`), appearing for 2s on scroll or bottom-right corner hover
   - extra-step `⋯` (`NavMore`) opens a secondary card with labeled **Top** and **Bottom** buttons (`Alt+Left` returns via `back_stack`)
4- Verified with `cargo test` (**29 passed, 0 failed**), built `cargo build --release`, and deployed to `Apps/Azaro PDF/dist/Azaro Reader.exe` (`2,374,656` bytes)

### State
a- on branch `azaro-pdf-v0.2`; uncommitted in `Apps/Azaro PDF/`: `Cargo.toml`, `README.md`, `docs/Azaro PDF Product Requirements Document.md`, `docs/README.md`, `docs/HTML Engine Spike.md`, `docs/research/`, `linux/install.sh` (staged), `linux/azaro-reader.desktop`, `src/annot.rs`, `src/document.rs`, `src/html.rs`, `src/main.rs`, `src/platform.rs`, `src/render.rs`, `src/text.rs`, `src/ui.rs`, `src/viewer.rs`, `src/worker.rs`
b- latest `dist/Azaro Reader.exe` (`2,374,656` bytes) is built and deployed, waiting for live manual test of the 1-row overflow ribbon and Page Up/Down + Top/Bottom widget
c- `Apps/Azaro PDF` folder rename to `Apps/Azaro Reader` still deferred while shells/agents run inside it

### Next
1- test the deployed `Apps/Azaro Reader.exe` manually (single-row resize/overflow, blue link text, single-instance tab opening, brief Page Up/Down + extra Top/Bottom nav)
2- plan Phase B before coding: side-by-side blank notes/drawing page, and bookmarks & bookreminders (plus folder rename `Apps/Azaro PDF` -> `Apps/Azaro Reader` when unlocked, and commit the `azaro-pdf-v0.2` work)

## 3 Dec 2026, Azaro Reader HTML/links, ribbon, and single-instance WIP

### Done
1- `Apps/Azaro Students/README.md` created and pushed (`a3cd0e0` on `azaro-pdf-v0.2`), plus status survey of `Apps/`
2- Phase A & polish verified earlier (27 tests pass, release exe built at `Apps/Azaro PDF/dist/Azaro Reader.exe`):
   - smooth cursor-anchored zoom, UI glyph atlas cache (`src/ui.rs`), whitespace text selection fixes (`src/text.rs`)
   - palette color dropdown & named colors (`src/annot.rs`), wrapped/resizable toolbar ribbon (`src/viewer.rs`)
   - initial HTML reader (`src/html.rs`, `src/worker.rs`) and clickable links + PDF `/Text` sticky-note fallback (`src/document.rs`, `src/render.rs`)
3- Started approved batch (`"compact and yes and go"`), written on disk but NOT compiled/tested yet:
   - single-instance Windows named-pipe IPC (`Cargo.toml`, `src/platform.rs`, `src/main.rs`)
   - bright blue links (`0x2563EB`) and static `<svg>` chart/diagram rendering + test in `src/html.rs`

### State
a- on branch `azaro-pdf-v0.2`; uncommitted in `Apps/Azaro PDF/`: `Cargo.toml`, `README.md`, `docs/Azaro PDF Product Requirements Document.md`, `linux/install.sh` (staged), `linux/azaro-reader.desktop`, `src/annot.rs`, `src/document.rs`, `src/html.rs`, `src/main.rs`, `src/platform.rs`, `src/render.rs`, `src/text.rs`, `src/ui.rs`, `src/viewer.rs`, `src/worker.rs`
b- UNVERIFIED edits sitting in `Cargo.toml`, `src/platform.rs`, `src/main.rs`, and `src/html.rs` (stopped before wiring `src/viewer.rs` and compiling)
c- note: static `<svg>` charts will render in `src/html.rs`, while interactive JS charts still use the "Open in browser" button (no JS engine)
d- `Apps/Azaro PDF` folder rename to `Apps/Azaro Reader` still deferred until shells/agents are outside that path

### Next
1- finish the current approved edits in `Apps/Azaro PDF/src/viewer.rs`:
   - wire single-instance `AppEvent::Open` listener into `EventLoop::<AppEvent>` and focus window
   - draw blue underlines / light-blue hover tint on openable PDF `/Subtype /Link` areas
   - replace right-click pan with a floating right-click context menu (keep middle-click drag and Pan tool)
   - add a compact/collapse ribbon toggle button on the tab bar
2- run `cargo test` and `cargo build --release`, then copy `D:\Dev\cargo-target\release\azaro-reader.exe` to `Apps/Azaro PDF/dist/Azaro Reader.exe` (when reader is closed)
3- plan Phase B before coding: side-by-side blank note/draw page, and bookmarks & bookreminders (and `Apps/Azaro PDF` -> `Apps/Azaro Reader` rename when unlocked)

## 30 Nov 2026, Azaro Code markdown reader and preview

### Done
1- md files open with colours: headings, bold, italic, code, links, quotes, list marks, tables, code fences in their own language's colours
2- preview with Ctrl+Shift+V (my pick: toggle, one view at a time), each view opens where the other was. Big headings, bold, slanted italic, strikethrough, code blocks, nested lists, task boxes, quotes, tables, rules, links and `[[wikilinks]]`
3- single line breaks stay line breaks like Obsidian, so my `1-` and `a-` lists show one item a line
4- `"Azaro Code.exe" --preview <file>` opens straight into the preview
5- one `pulldown-cmark` parse drives both views (new dependency, MIT), 14.5 MB with the PRD in the preview, 8 tests pass
6- PRD section 6 and vault note `Code Markdown` updated, new exe in `dist`

### State
a- still nothing committed, same as the entry below
b- not in the preview yet: images (alt text shows), clicking links, a proportional font. Source view doesn't wrap long lines
c- helper scripts in `D:\Dev\scratch` (md_wire.py, md_fix.py, md_docs.py), safe to delete

### Next
1- talk through the Azaro Code plan together before v0.1
2- then the v0.1 build plan and commit the Code work on its own branch

## 30 Nov 2026, Azaro Code research, PRD and first spike

### Done
1- research: VS Code here is 1.2 GB in 12 processes, Zed 190 MB with a folder open, reviews put Lite XL at 20 to 40 MB and Helix about 30 MB
2- PRD at `Apps/Azaro Code/docs/Azaro Code Product Requirements Document.md`: 40 MB target with the repo and 20 files open (language servers counted apart), 18 languages, v0.1 colours + LSP, notebooks view and edit first, spark = PySpark, no VS Code extensions
3- colour engine test: giallo (TextMate) dropped, C++ alone 31 MB, no partial re-colour, EUPL licence. tree-sitter picked, each grammar its own DLL loaded on first use
4- first editor exe `Apps/Azaro Code/dist/Azaro Code.exe` (2.7 MB) with `dist/grammars/rust.dll`, `python.dll`, `javascript.dll`: opens a file from the command line, colours, typing, Ctrl+S. 12 to 14 MB with one file, 1 to 2 ms key to screen
5- uses the Code icon from the other session (`brand/logo/apps/code/azaro-code.ico`), 5 tests pass
6- vault: `Azaro/Code/` index plus Editor Research, Code Language Support, Code Notebooks, Code Stack, Colour Engine Spike, sources in `Research/`

### State
a- nothing committed: all of `Apps/Azaro Code` (Cargo.toml, build.rs, build-grammars.sh, grammar/, src/, examples/, docs), Apps README status changed to Planning
b- my test keys leaked into another Claude session (top left pane, `D:\AZ\Azaro`): `x = 1  2 # typed` sitting unsent in its input box, clear it
c- test files and downloads in `D:\Dev\scratch` (samples, tm-grammars, screenshots), safe to delete
d- Rust row timings not read, the new icon not looked at on screen
e- the other session also edits the vault note `Azaro Code.md`

### Next
1- v0.1 build plan for my go: folder sidebar, tabs, undo, selection, side scrolling, open dialog, the other 15 grammars
2- then LSP (rust-analyzer first, it's already installed)
3- commit the Code work on its own branch

## 30 Nov 2026, Terminal stats, rings, sound and settings

### Done
1- PC stats in the sidebar: CPU, GPU and RAM rings and a RAM pie (Azaro, agents, other apps, free), Show/Hide stats button and Ctrl+Shift+S, reads every 2 s only while open and visible. GPU from Windows' own counters, no nvidia-smi
2- green ring when an agent works 3 s or more then goes quiet while I look elsewhere, so Claude rings with no setup. Yellow ring stays for notifications, rings are 3 px now
3- Windows notification sound on every ring, at most once every 2 s
4- Settings panel (button at the sidebar bottom, Ctrl+Shift+,) with sound, green rings, stats and sidebar switches, saved in `azaro-terminal-data/settings.txt` next to the exe. Palette shows as swatches, editing it comes later
5- hide sidebar button at its top left, show button in the top left pane header while hidden
6- fixed: a window opened in the background thought it had focus, which blocked rings
7- 10 tests pass, `dist/Azaro Terminal.exe` is the new build, README and vault note updated

### State
a- nothing from the terminal is committed yet (v0.3 to v0.5): Cargo.toml, README, docs, draw.rs, font.rs, main.rs, pane.rs, platform.rs changed, procmem.rs, settings.rs, stats.rs and status.rs new
b- green ring and sound not seen live yet, only the status test covers them
c- my RAM was at 93% in the stats, the Claude MCP cleanup in `~/.claude.json` still waits for my ok
d- other sessions have PDF and Code work uncommitted in the same tree

### Next
1- try the green ring and sound with two real Claude sessions side by side, then commit the terminal
2- palette editing in Settings
3- cmux phase 2: tabs inside a pane, find, `azaro notify` for Claude hooks, session restore, drag dividers

## 30 Nov 2026, PDF smooth scrolling and Linux

### Done
1- PDF scroll stutter fixed: pages render on a second thread (`src/worker.rs`) three quarters of a screen ahead in the scroll direction, a quarter behind, so scrolling never waits for a page (a page takes 200 to 400 ms, the old code froze that long every half screen)
2- mouse wheel, arrows and Page Up/Down glide with easing at the screen refresh rate, touchpads unchanged
3- thumbnails render on the worker too, page copy to the window goes row by row
4- `opt-level = 3`: renders about 25% faster, exe 2.0 MB (was 1.8)
5- RAM on the same PDF: peak while scrolling 36 MB (old 31 to 34), after idle trim 17 to 21 MB (old 16 to 18). The worker drops its copy of the file after 5 s idle
6- Linux: compiles clean for `x86_64-unknown-linux-gnu` (target added in `D:\Dev\rustup`), X11 window icon, Wayland app id, settings in `~/.config/azaro-reader`, `linux/azaro-reader.desktop` and `linux/install.sh`, README has the Linux steps
7- search box shows "Search" when "Search (Ctrl+F)" doesn't fit a narrow window
8- new exe copied into `dist/Azaro Reader.exe`, 21 tests pass, PRD viewer row updated

### State
a- PDF work not committed: Cargo.toml, README, PRD, main.rs, platform.rs, viewer.rs changed, worker.rs and `linux/` new (`install.sh` is staged only to keep it executable)
b- Linux never run for real, WSL Ubuntu's disk is on C so I parked it
c- Linux binary is `azaro-reader`, menu shows "Azaro Reader", rule 7 kept for the Windows exe only
d- not tried by hand: sidebar open while scrolling, edits while scrolling, zoomed in side scrolling

### Next
1- commit the PDF work
2- move WSL Ubuntu to D (`wsl --manage Ubuntu --move D:\WSL\Ubuntu`), build and run the reader there with WSLg
3- Linux toolbar icons show text labels (no Segoe icon font), pick an icon font or draw them
4- Android APK is its own planned version later (touch, file picker, NDK on D)

## 30 Nov 2026, Azaro Terminal (cmux for Windows)

### Done
1- research: Herdr is Rust with Zed's GPUI, Ghostty's engine and QuickJS mods, about 210 MB on my PC. Claude sessions are about 1.5 GB each, half of it MCP servers run through npx. Vault notes Herdr internals, Claude RAM and cmux features
2- picked option b, our own terminal from scratch in Rust, not a Herdr wrapper. `alacritty_terminal` engine, winit and softbuffer window like Azaro PDF
3- v0.1 one shell, v0.2 cmux phase 1 (workspaces sidebar, splits, yellow notification rings from OSC 9, 99, 777 and bell, notification panel, folder and git branch), both went into `50d3e2a` from the icon session
4- v0.3 (uncommitted): pane headers with status dot, title, RAM and split, split down and close buttons, sidebar + New workspace, close and Notifications buttons, agent status (working aqua, needs you yellow, done green, idle grey), only changed panes redrawn at most 60 fps, title bar never shows the powershell.exe path, window fits the screen
5- shortcuts are Ctrl+Shift in place of cmux's Cmd, full list in the app README
6- RAM 31 MB with 4 panes (was 38), about 3 MB per pane is the engine's fixed buffers
7- 7 tests pass (keys, split tree, OSC, git branch, status, process RAM)

### State
a- v0.3 not committed: Cargo.toml, README, docs, draw.rs, font.rs, main.rs, pane.rs changed, procmem.rs and status.rs new
b- `dist/Azaro Terminal.exe` is still v0.2 because I had it open, the v0.3 build is in `D:\Dev\cargo-target\release\azaro-terminal.exe`
c- Claude MCP cleanup in `~/.claude.json` (about 530 MB saved per session) waiting for my ok since it's on C
d- for Claude rings: `"preferredNotifChannel": "iterm2"` in `~/.claude/settings.json`, not set yet
e- not tried by hand yet: green done status, rename, a real Claude session inside it

### Next
1- copy v0.3 into dist, try it with real Claude sessions, commit
2- cmux phase 2: tabs inside a pane, find, `azaro notify` command for hooks, session restore, drag dividers
3- Shift+Enter newline for Claude (ConPTY sends a plain Enter, needs research)
4- cut RAM under 30 MB with 4 panes (would mean patching the engine's buffers)

## 30 Nov 2026, app icons and exe names

### Done
1- black on white logo in `brand/logo/bw` (red dissolve turns blue), `D:\AZ\Azaro` folder has the logo as its icon
2- Azaro PDF icon: a solid aqua page with a yellow fold, black italic A and red pixels flying off the corner, no black box. Drawn at every Windows size (16 to 48), sheets in `brand/compare-pdf-icon-*.png`
3- Azaro Terminal icon: black window, aqua tab, yellow `>_` (5 plain in `brand/compare-terminal-icons.png`), drawn at every size too
4- first icon ideas for Code, Repo, Tree, Media, Video Editor, Distro and Azaroify in `brand/compare-app-icons.png`
5- exes ship as `Azaro Reader.exe` and `Azaro Terminal.exe` with the name inside the exe, rule 7 in CLAUDE.md, rule 6 says each app gets its own icon
6- two new shades for icons only in `brand/palette.md`: dark aqua `#00A8A2` and dark yellow `#D9A400`
7- committed in 3 commits on `azaro-pdf-v0.2` (`d34938f` brand, `0449d87` PDF, `50d3e2a` Terminal), not pushed

### State
a- nothing uncommitted, nothing pushed
b- the Terminal commit has Terminal code from another session (draw.rs, layout.rs, pane.rs and more)
c- CLAUDE.md (rules 6 and 7) is excluded from git on this machine
d- copying into `dist` under the new name is by hand, cargo doesn't do it
e- brand PRD still says "No logo is fixed yet"

### Next
1- push and merge `azaro-pdf-v0.2` into main
2- pick icons for the other apps, Repo and terminal 4 need real work
3- title bar icon may look soft, load the 20 px size for it in viewer.rs and main.rs
4- update the brand PRD logo section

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
