# Azaro Status

Short living map of what was made, done, and left per app. Updated at each stop by the right hand (or Claude when there is none) alongside `dropoff.md`. Check this before digging into `dropoff.md`, `CONNECTION.md`, or archived chats.

## Built apps

### Azaro Zwake (`Apps/Azaro Zwake`)
- Made: Multi-AI terminal HQ (`dist/Azaro Zwake.exe`, Rust + ratatui) with autopilot, group chats, isolated git worktrees (`/worktree`), diff review & merge/PR prep (`/diff`), token-protected phone/browser bridge (`/remote`), `/metrics`, `/limiter`, `/compact`, `/apps`, `/main` Rema office desk, `/drop` to `DropPoint/`, Hermes-style `MEMORY.md`/`USER.md`, and shared skills.
- Done: Added `worktree.rs` (isolated git worktrees per group/chat, shared checkout guard, secret guard, diff overlay, local commit & PR prep), `web.rs` (token-protected local/LAN/Tailscale HTTP bridge), wired `Job.cwd` across Claude/Gemini adapters, added `docs/t3code-license.txt`, gitignored `DropPoint/`, hid `.zwake` on Windows and moved `CONNECTION.md` + `saves/` inside `.zwake/`, updated the intro highlight (`NEWS`), passed 103 unit tests (5 live tests ignored), and updated `dist/Azaro Zwake.exe`.
- Done (8 Dec): final check for `/main` room jobs (real app driven and photographed in Azaro Terminal's new `--script` mode), rooms open in Azaro Terminal, no helper windows, per app `docs/Missing features.md`, 118 tests, both exes updated (old ones kept as `before-final-check`).
- Left: Restart Zwake and Terminal, try one real `/main` room job, then `/worktree`, `/diff`, and `/remote lan` live; review and commit `Apps/Azaro Zwake`, `Apps/Azaro Rema`, and `Apps/Azaro Code` Phase 2 doc update.

### Azaro Rema (`Apps/Azaro Rema`)
- Made: Standalone transparent right-edge companion (`dist/Azaro Rema.exe`, Rust + `winit` + `tiny-skia`) plus personal office desk inside Azaro Zwake (`zwake main` / `/main` faceless desk, `/rema` launcher/wake) with `DropPoint/`, tracked `art/README.md` placeholder, and private state + local Maeve layers in `art/` (`art/variants/a/` look `a`) and `azaro-zwake-data/main/maeve/` (all private art stays outside git; thank you to the creator of Maeve's Academy).
- Done: Built Phase 2 `Azaro Rema.exe` (layered full-res compositor for look `a`, right-edge DPI-aware transparent window with click-through background, single-instance `/rema` wake, system tray show/hide/quit, click and `Alt+R` chat box routed through `Azaro Zwake --rema-ask` with Claude -> Gemini -> free fallback, multi-page bubble replies, `rema-status.json` mood/clap/worried/sleepy/away animations, and right-click wardrobe card saving only outfit keys in `desk.json`) and kept Zwake `/main` as the faceless desk with draggable borders.
- Left: New art-backed emotions (one at a time) and eye color layers, two-way calendar sign-in, live session routing, and commit `Apps/Azaro Rema` + `Apps/Azaro Zwake` changes (without private art).

### Azaro Reader (`Apps/Azaro Reader`)
- Made: Lightweight Rust PDF and HTML reader (`dist/Azaro Reader.exe`, about 17 to 21 MB idle RAM) with threaded page/thumbnail rendering, smooth scroll, annotations, single-instance IPC, 1-row overflow ribbon, blue link text, and Page Up/Down + Top/Bottom nav.
- Done: v0.2 viewer polish plus QuickJS and taffy HTML engine spikes in `docs/HTML Engine Spike.md`.
- Left: Live manual test of 1-row ribbon and nav widget; Phase B (side-by-side notes/drawing page, bookmarks); QuickJS+taffy HTML engine Phase 1; Linux toolbar icons; commit `azaro-pdf-v0.2` work.

### Azaro Terminal (`Apps/Azaro Terminal`)
- Made: Lightweight Rust terminal (`dist/Azaro Terminal.exe`, `alacritty_terminal` + winit/softbuffer, about 31 MB for 4 panes) with cmux workspaces, splits, agent rings, sound, PC stats (CPU/GPU/RAM), and Settings panel.
- Done: v0.3 to v0.5 stats, green/yellow rings, sound, and settings built (uncommitted).
- Left: Live test of green done ring and sound with real Claude sessions; folder button and clickable file paths; cmux phase 2 (pane tabs, find, `azaro notify`, session restore, drag dividers); commit changes.

### Azaro Files (`Apps/Azaro Files`)
- Made: Lightweight Rust GUI file explorer (`dist/Azaro Files.exe`, about 11.6 MB RAM) with folder tree, breadcrumbs, live filter, single-instance `--select`, smart app launch, and custom `1c` folder icon.
- Done: v0.1 and custom icon committed on `azaro-pdf-v0.2`.
- Left: Try live and check Explorer/taskbar icon; v0.2 (file ops, recursive search); v0.3 (tabs, thumbnail grid).

### Azaro Voice (`Apps/Azaro Voice`)
- Made: Offline Rust voice typing (`dist/Azaro Voice.exe`, Whisper large-v3-turbo via Vulkan) with `Ctrl+Space` hold and double-tap hands-free, personal word list, and Log Keeper (mic + system audio + Ollama summaries to `Plans/Log Keeper`).
- Done: Initial build, double-tap thread fix, icon, and Log Keeper built (uncommitted).
- Left: Live test of double-tap and Log Keeper on a real call (and Arabic check); reduce about 1.4 GB committed memory; commit Voice before removing Wispr Flow.

### Azaro Code (`Apps/Azaro Code`)
- Made: Parked lightweight Rust editor spike (`dist/Azaro Code.exe`, tree-sitter DLLs for Rust/Python/JS, markdown coloring + `Ctrl+Shift+V` preview).
- Done: Research, PRD, and markdown reader/preview committed on `azaro-pdf-v0.2`; added Phase 2 AI Workspace blueprint in PRD reusing Zwake's `worktree.rs` and `web.rs`.
- Left: Parked until resumed (v0.1 plan: sidebar, tabs, undo, selection, remaining 15 grammars, LSP, plus Phase 2 Zwake workspace integration).

## Planned and idea apps
- Azaro Students (`Apps/Azaro Students`): README created; planning.
- Azaro Repo, Azaro Media, Azaro Video Editor, Azaroify, Azaro Distro: concept folders in `Apps/`, no builds yet.
