# Dropoff

Where work stopped each time I said stop. Newest on top, each entry only has what's new since the one below it. App notes live in my vault under Azaro

## 3 Dec 2026, Azaro Code parked

### Done
1- research copied into the repo (`Apps/Azaro Code/docs`): Editor Research, Languages, Markdown, Notebooks, links in `docs/research/Sources.md`, all linked from `docs/README.md`. The vault notes stay as they were
2- my test files in `D:\Dev\scratch` deleted (js-spike, reader-zip, reader-test.png and zwake are other sessions', left alone)

### State
a- Code is parked: the editor test build, tree-sitter grammar DLLs and the markdown reader and preview are all committed on `azaro-pdf-v0.2`
b- the exe and DLLs in `Apps/Azaro Code/dist` are not in git, `cargo build --release` and `./build-grammars.sh` make them again

### Next
1- when I come back to Code: talk through the plan first, then v0.1 (folder sidebar, tabs, undo, selection, the other 14 grammars, then LSP with rust-analyzer)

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
