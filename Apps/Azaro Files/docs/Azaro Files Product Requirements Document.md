# Azaro Files: Product Requirements Document (v1 Plan)

Dec 3, 2026 · @Eng Awni

## 1. Overview

Azaro Files is a light GUI file explorer for Windows and Linux, built from scratch in Rust on the same window stack as Azaro Reader, Azaro Terminal and Azaro Code.

1- **Why:** Windows Explorer gets sluggish on large developer folders, scatters background processes, and does not integrate with Azaro workflows. When an agent in Azaro Terminal finishes a `.png`, `.md` or `.pdf`, jumping to that folder and inspecting the output should take one click, not manual searching.
2- **Who:** Developers and students on low RAM laptops on Windows and Linux who want a fast, clean GUI file manager.
3- **Where:** `Apps/Azaro Files`, cargo package `azaro-files`, ships as `Azaro Files.exe` (rule 7). Uses `app/azaro.ico` until it gets its own icon in `brand/logo/apps/files`.

## 2. Goals, non-goals and hard limits

| Limit | Target | Bug threshold |
| --- | --- | --- |
| Private RAM, normal folder open (list view) | under 25 MB | over 35 MB |
| Private RAM, large folder (10,000 items) or thumbnail grid | under 45 MB | over 65 MB |
| CPU while idle (no active copy, no watcher events) | 0% | any timer waking every frame |
| Cold start to first frame | under 150 ms | over 300 ms |
| Folder open / navigate (1,000 items) | under 30 ms | over 80 ms |
| Exe size | under 5 MB | over 8 MB |

**Goals**

1- Pure GUI file manager: sidebar (drives, pinned folders, quick paths), tabs, breadcrumbs, list view and thumbnail grid view.
2- Fast folder browsing, live type-to-filter, and recursive filename search.
3- Everyday file operations: open, new folder/file, rename, copy, cut, paste, trash/delete, copy path.
4- One-click handoff from Azaro Terminal: open the active pane folder or reveal/highlight a specific generated file (`--select <path>`).
5- Smart Azaro app routing on open, falling back to the OS default handler for other file types.
6- Same look as the other Azaro apps (palette in `brand/palette.md`: `#000000` background, `#0B0B0B` chrome, `#121212` surface, `#FFF601` yellow accent, `#EDEDED` text).

**Non-goals for v1**

1- Terminal / CLI TUI mode inside the app (this is strictly a GUI app).
2- Cloud sync overlays (OneDrive, Dropbox) or SMB/FTP credential UI.
3- Archive creation/editing inside the app (ZIP browsing comes after v1).
4- Full-text file content indexing (v1 searches filenames and paths).
5- Windows Shell namespace extensions or Explorer context menu replacement in v1.

## 3. Platforms, stack and build rules

1- Rust, edition 2024, Windows first, Linux from the same codebase behind a small `platform.rs` layer.
2- Window and pixels: `winit` and `softbuffer`, drawing with `tiny-skia`, text with `ttf-parser` and a glyph cache matching `Azaro Terminal` (`font.rs`, `draw.rs`).
3- Single-instance IPC: Windows named pipe (`\\.\pipe\AzaroFilesOpen`) and Linux Unix socket, matching `Azaro Reader`'s pattern so clicking a folder or file in `Azaro Terminal` opens a tab and focuses the existing window instead of spawning duplicate processes.
4- Small low-level dependencies only: image decoding (PNG/JPEG/WebP thumbnails), `trash` (or native `IFileOperation` / XDG trash), directory watcher (`notify` or `ReadDirectoryChangesW` / `inotify`).
5- Build output on D (`CARGO_TARGET_DIR`). Settings, pins and session saved in `azaro-files-data/` next to the exe on Windows, `~/.config/azaro-files/` on Linux. Never write to C.

## 4. Memory architecture requirements

1- **Virtualized views:** Only visible rows/tiles in the viewport are laid out and painted. A folder with 50,000 entries never allocates UI widgets per file.
2- **Lazy tree expansion:** Sidebar folder tree reads children only when a node is expanded.
3- **Bounded thumbnail cache:** Image thumbnails are decoded on a background worker thread, downscaled immediately to tile size, and stored in a fixed-byte LRU cache (e.g. 16 MB max). Leaving a folder or going idle evicts stale thumbnails.
4- **Redraw only on change:** 0% CPU when nothing changes (no polling loops). Directory watcher events debounce before refreshing the visible listing.
5- **Idle memory trim:** Trim working set after idle/minimize (same pattern as `Azaro Reader`).

## 5. Functional requirements (v1)

**Navigation and layout**
1- **Sidebar:** Drives/mounts, quick pins (Desktop, Downloads, Documents, repo roots), collapsible folder tree rooted at the current drive or pinned root.
2- **Tab bar:** Multiple open folders as tabs, middle-click or `Ctrl+W` to close, `Ctrl+T` new tab, `Ctrl+Tab` switch.
3- **Top bar:** Back / Forward / Up buttons (`Alt+Left`, `Alt+Right`, `Alt+Up`), clickable breadcrumb path bar (`Ctrl+L` switches to editable path input), List/Grid toggle, search/filter box (`Ctrl+F`).
4- **List view:** Name, Size, Modified, Type columns; click headers to sort; folders first option; keyboard navigation (`Up/Down/Enter/Backspace`), multi-select (`Shift+Click`, `Ctrl+Click`, `Ctrl+A`).
5- **Grid / Thumbnail view:** Tile grid with crisp image thumbnails for `.png`, `.jpg`, `.jpeg`, `.webp`, `.gif`, `.bmp` and clean type badges for other files.
6- **Status bar:** Item count, selected count and total selected bytes, current folder path, live private RAM.

**File operations**
1- `Enter` / double-click: open folder or launch file.
2- `F2`: inline rename.
3- `Ctrl+Shift+N`: new folder.
4- `Ctrl+C` / `Ctrl+X` / `Ctrl+V`: OS clipboard file copy/move (background worker with progress bar in status/header for large transfers).
5- `Ctrl+Shift+C`: copy full path(s) as text (handy when pasting back into `Azaro Terminal`).
6- `Del`: move to Recycle Bin / Trash; `Shift+Del`: permanent delete with confirmation prompt.
7- Right-click dark context menu: Open, Open with..., Reveal in Terminal (opens/focuses `Azaro Terminal` at this folder), Copy Path, Rename, Cut, Copy, Paste, Delete.

**Search and filter**
1- Typing directly in the list filters the current folder immediately (or `Ctrl+F` focuses the filter box).
2- Toggle "Subfolders" in the search bar to run a background recursive filename search (cancels cleanly on new keystroke or folder change, respects `.gitignore` optionally).

**Azaro ecosystem integration**
1- **CLI contract:**
   - `Azaro Files.exe` restores last session or opens home/drives.
   - `Azaro Files.exe <dir>` opens `<dir>` in a new tab and focuses the window.
   - `Azaro Files.exe --select <file>` opens `<file>`'s parent folder, scrolls to `<file>`, and highlights it.
2- **Azaro Terminal handoff (wired in Terminal v0.6):**
   - **Pane header folder button:** Clicking the folder icon on a terminal pane launches `Azaro Files.exe "<pane_cwd>"`.
   - **Clickable file paths in terminal output:** When an agent or command prints a file path (relative to `pane.cwd` or absolute), `Ctrl+Click` or right-click gives two direct actions:
     - **Reveal in Azaro Files:** runs `Azaro Files.exe --select "<resolved_path>"`.
     - **Open:** opens directly in the matching Azaro viewer.
3- **Smart Azaro app opening (sibling apps next to exe or configured paths):**
   - `.png`, `.jpg`, `.jpeg`, `.webp`, `.bmp`, `.gif` -> `Azaro Photos.exe` (or OS default if not yet built/installed).
   - `.md` -> `Azaro Code.exe --preview` (configurable to edit mode).
   - `.pdf`, `.html`, `.htm` -> `Azaro Reader.exe`.
   - Source code / config / text -> `Azaro Code.exe`.
   - Anything else -> OS default (`ShellExecuteW` on Windows, `xdg-open` on Linux).

## 6. Phases to v1 with acceptance criteria

| Phase | Scope | Done when |
| --- | --- | --- |
| Phase 1 (v0.1): Core GUI & Browsing | `winit` + `softbuffer` window, Azaro palette, sidebar (drives + pins + lazy tree), breadcrumbs, editable path bar, virtualized list view, keyboard nav, single-instance IPC (`<dir>` and `--select <file>`), smart Azaro/OS file opening | Opening `D:\AZ\AZaro` renders in under 150 ms and under 25 MB RAM; `--select` opens the folder and highlights a specific `.png` or `.md` |
| Phase 2 (v0.2): File Ops & Search | Rename, new folder, copy/cut/paste on worker thread, copy path, Recycle Bin/Trash delete, right-click menu, directory watcher auto-refresh, live filter and background recursive filename search | Can copy, rename, trash, and find any file in `D:\AZ\AZaro` without freezing UI; idle CPU stays 0% |
| Phase 3 (v0.3): Tabs & Thumbnail Grid | Multi-tab bar, Grid view with worker-decoded PNG/JPEG/WebP thumbnails and 16 MB LRU cap, status bar selection stats + live RAM, session restore | Scrolling a folder of 200 PNGs in Grid view stays smooth and under 45 MB RAM; closing/reopening restores tabs |
| Phase 4 (v1.0): Terminal & Photos Handoff | Wire folder button + path click (`Reveal in Azaro Files` / `Open`) in `Azaro Terminal`, pair with `Azaro Photos` (tiny GUI image viewer) for `.png`/images, Linux build verification, Windows shortcut/association docs, release exe in `dist/Azaro Files.exe` | In `Azaro Terminal`, clicking a generated `.png` path or header button opens `Azaro Files` at that exact file/folder, and opening the `.png` launches `Azaro Photos` |

## 7. Testing and risks

**Tests**
- Unit tests for path normalization, natural filename sorting, filter/search matching, IPC argument parsing (`--select`), and LRU cache eviction.
- Benchmark tests: 10,000-file folder listing speed and private RAM; 200-image thumbnail grid RAM peak and idle trim.

**Risks**
1- **Windows thumbnail/icon overhead:** Pulling Windows Shell icons (`SHGetFileInfo`) for thousands of files can leak handles or slow down listing. v1 draws clean vector/pixel type icons via `tiny-skia` and only decodes real image thumbnails in Grid view.
2- **Image viewer dependency:** `Azaro Photos` does not exist yet in `Apps/`. Until `Azaro Photos.exe` is built (can be a tiny sibling spike or first version alongside Phase 4), `Azaro Files` falls back cleanly to the OS default image viewer when `Azaro Photos.exe` is not found.
3- **Locked files / permissions on Windows:** System folders (`System Volume Information`, etc.) deny reads; directory reader must skip/mark unreadable entries cleanly without crashing or stalling.

**Publishing:** MIT license, RAM numbers measured and published in `README.md`, release binary copied to `Apps/Azaro Files/dist/Azaro Files.exe`.
