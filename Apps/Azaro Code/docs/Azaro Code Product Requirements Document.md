# Azaro Code: Product Requirements Document

Nov 30, 2026 · @Eng Awni

## 1. Overview

Azaro Code is a light code editor for Windows and Linux that works like VS Code (folder sidebar, tabs, command palette, autocomplete, errors, notebooks) but uses a small part of its RAM and close to no CPU when idle. Written in Rust from scratch, same window stack as Azaro Reader and Azaro Terminal

1- **Why:** VS Code on this PC is 12 processes and 1.2 GB of private RAM with one window open. Zed is 190 MB with a folder open and no file. The owner codes all day on Windows and is moving to Linux for RAM and battery
2- **Who:** students and developers on low RAM laptops who work in many languages (uni work in Python and notebooks, Rust, web, C family, Java, Dart)
3- **Where:** `Apps/Azaro Code`, cargo package `azaro-code`, ships as `Azaro Code.exe` (rule 7). Uses `app/azaro.ico` until it gets its own glyph in `brand/logo/apps/code`

Research behind this PRD is in the vault: Azaro, Code, Editor Research

## 2. Goals, non-goals and hard limits

| Limit | Target | Bug threshold |
| --- | --- | --- |
| Editor private RAM, Azaro repo open, 20 files open | 40 MB | over 60 MB |
| Editor private RAM, empty window | 15 MB | over 25 MB |
| CPU while idle (no typing, no server output) | 0% | any timer that wakes every frame |
| Start to first frame | under 150 ms | over 300 ms |
| Keypress to letter on screen | under 8 ms | over 16 ms |
| Exe size (grammars are separate files) | under 8 MB | over 12 MB |
| One grammar file | under 3 MB | over 6 MB |

Language servers run as their own programs and are not counted in the editor's RAM. Their RAM is shown apart in the status bar (like the Terminal's per pane RAM) so the owner sees what each one costs. rust-analyzer alone can reach several GB on big projects, that is the server, not the editor

40 MB is between Lite XL (20 to 40 MB in reviews) and Helix (about 30 MB), and about 5 times less than Zed. If a measurement says it can't be met, cut caches first, never raise the budget

**Goals**

1- open a folder, browse it, open files in tabs, edit, save, undo and redo
2- colours for all 18 languages (section 5)
3- autocomplete, hover, go to definition, errors and format through each language's LSP server
4- open `.ipynb` notebooks as cells: edit code and markdown cells, see saved outputs, save without breaking the file
5- command palette and quick open, the two things VS Code users reach for first
6- same look as the other Azaro apps (black chrome, yellow accent, palette in `brand/palette.md`)

**Non-goals**

1- VS Code extensions. They need Node and the VS Code API, that is where the RAM goes. Languages are added as config rows, not extensions
2- a built in browser or HTML preview through WebView2 (100 MB or more)
3- auto installing language servers. The editor finds them on PATH or in settings and shows the install command when one is missing (keeps rule 1, nothing written to C)
4- AI chat inside the editor in v0.x (Azaro Terminal already runs agents)

## 3. Platforms, stack and build rules

1- Rust, edition 2024, Windows first, Linux from the same code (same way as Azaro Reader)
2- window and pixels: `winit` and `softbuffer`, drawing with `tiny-skia`, letters with `ttf-parser` and a glyph cache like the Terminal's `font.rs`. CPU drawing, no GPU, the same reason Lite XL is the lightest editor in every review
3- text: `ropey` rope (about 10% over the file size in memory)
4- colours: tree-sitter (MIT). Each grammar is its own DLL (`.so` on Linux) in `grammars/` next to the exe with its `highlights.scm`, loaded the first time a file of that language opens, so an unused language costs nothing. The tree is kept per open file and reparsed after each key, only the visible lines get queried for colours. LSP semantic tokens paint over them when a server is running. The tree also gives folding, smart select and an outline later
5- LSP: JSON-RPC over stdio to each server, one server per language per folder, started on the first file of that language, stopped when its last tab closes
6- notebooks: `serde_json` keeping key order and unknown fields so a saved notebook only changes where you edited
7- build output on D (`CARGO_TARGET_DIR`), settings in `azaro-code-data` next to the exe on Windows, `~/.config/azaro-code` on Linux

## 4. Memory architecture requirements

1- only visible lines get coloured. Colour state is saved every 100 lines so scrolling into the middle of a big file doesn't colour it from the top
2- grammars load when a file of that language opens, not at start
3- closed tabs drop their rope and colours, reopening reads the file again
4- only changed parts of the window get redrawn (Terminal already does this per pane), nothing runs while idle
5- files over 50 MB open read only with colours off, a banner says why
6- server messages (completion lists, diagnostics) are kept for open files only

## 5. Languages

| Language | Colours | LSP server | Found on this PC |
| --- | --- | --- | --- |
| Rust | TextMate | rust-analyzer | yes, `D:\Dev\cargo\bin` |
| Python | TextMate | basedpyright (or pyright) | Python yes, server no |
| PySpark | Python grammar | Python server, pyspark ships its types | through Python |
| Notebooks (.ipynb) | per cell language | Python server per cell in v0.2 | Jupyter yes |
| C# | TextMate | csharp-ls (needs the .NET SDK) | dotnet yes, server no |
| Markdown | pulldown-cmark, also drives the preview (done) | marksman | no |
| C, C++ | TextMate | clangd | no (MinGW gcc only) |
| Java | TextMate | jdtls (needs Java 21 or newer) | Java 8 only |
| JavaScript, TypeScript | TextMate | typescript-language-server | Node yes, server no |
| HTML (and CSS) | TextMate | vscode-html-language-server | no |
| R | TextMate | languageserver (R package) | no |
| SQL | TextMate | sqls | no |
| Go | TextMate | gopls | no |
| PHP | TextMate | intelephense | no |
| Dart | TextMate | `dart language-server` | yes, Flutter in `D:\Work\Flutter` |

Each row is one entry in `languages.toml` built into the exe: file endings, grammar, server command and arguments, comment marks. A 19th language is a new row and a grammar file, no code. Settings can change any server command

## 6. Functional requirements

**Editor**
1- cursor, selection, mouse and keyboard, word moves, line moves, auto indent, matching brackets, tabs or spaces per file
2- undo and redo grouped by typing pauses, find and replace in the file with regex
3- tabs with unsaved dot, Ctrl+Tab, split view in v0.2
4- line numbers, current line, error squiggles from the server

**Workspace**
1- folder sidebar, lazy loaded, `.gitignore` respected
2- quick open (Ctrl+P) by fuzzy file name, command palette (Ctrl+Shift+P)
3- status bar: language, line and column, editor RAM, each server's RAM, errors count
4- session restore: last folder, open tabs, cursor spots

**LSP**
1- completion, hover, signature help, go to definition, find references, diagnostics, format document, rename in v0.2
2- a missing server shows one line with its install command, the file still opens with colours

**Markdown (done 30 Nov 2026)**
1- source view colours headings, bold, italic, code, links, quotes, list marks and tables, code fences in their own language's colours
2- preview with Ctrl+Shift+V, one view at a time, each opening where the other was: big headings, bold, slanted italic, strikethrough, inline code, code blocks, nested lists, task boxes, quotes, tables, rules, links and `[[wikilinks]]`. Images show their alt text for now
3- single line breaks stay line breaks like Obsidian, so `1-` and `a-` lists keep one item a line
4- `"Azaro Code.exe" --preview <file>` opens straight into the preview
5- 14.5 MB with the PRD open in the preview

**Notebooks (v0.1 view and edit)**
1- cells as blocks: markdown cells shown formatted (headings, bold, italic, code, lists, links), code cells with colours
2- saved outputs: text, stream, errors with their colours, PNG images. HTML outputs show their text version
3- add, delete, move cells, change cell type, save back as nbformat 4 with the same indent and key order
4- running cells with a real kernel is v0.2

## 7. Phases with acceptance criteria

| Phase | What | Done when |
| --- | --- | --- |
| Spike (done 30 Nov 2026) | colour engine measured (section 8), then window, rope and tree-sitter colours for Rust, Python and JS from grammar DLLs | met: 3037 line Python file at 13.7 MB, reparse 0.33 ms, key to screen 1.2 ms. Exe 2.7 MB, grammar DLLs 0.4 to 1.1 MB |
| v0.1 | editor, sidebar, tabs, palette, colours for all 18, LSP basics, notebook view and edit | Azaro repo open with 20 files under 40 MB, rust-analyzer works on Azaro Terminal, a uni notebook saves with no diff when untouched |
| v0.2 | terminal panel (Azaro Terminal's engine), run notebook cells with a Python kernel, multi cursor, find in folder, split view, markdown preview, git changes in the gutter | Python notebook runs end to end, terminal panel costs about 3 MB |
| v0.3 | run and debug (DAP) for Rust, Python, C and C++, rename and code actions, Linux build tried for real | breakpoint hit in a Rust and a Python program |
| Phase 2 AI Workspace (planned 7 Dec 2026) | desktop GUI workspace reusing Zwake's `worktree.rs` (isolated worktrees, diff review, merge/PR prep) and `web.rs` state/phone bridge alongside the editor tabs | open any Zwake worktree, inspect inline diffs, approve/merge or steer chats from one sub-40 MB window |

## 8. Colour engine spike (30 Nov 2026)

Each language measured alone in its own process, same files, private RAM of the whole process

| File | giallo (TextMate) | tree-sitter | tree-sitter reparse after a key |
| --- | --- | --- | --- |
| Rust, 1020 lines | 5 MB | 4 MB | 0.4 ms |
| Python, 3037 lines | 9 MB | 5 MB | 1.2 ms |
| JavaScript, 588 lines | 14 MB | 3 MB | 0.1 ms |
| C++ grammar, 400 lines | 31 MB | 2 MB | 0.5 ms |
| C++ grammar, 8404 lines | 47 MB, 650 ms a pass | 10 MB, 43 ms first parse | 5.6 ms |

Part 2, the editor window with grammar DLLs, one file open, typed into:

| File | Private RAM | Reparse after a key | Key to screen |
| --- | --- | --- | --- |
| Rust, 1020 lines | 12.7 MB | not read | not read |
| Python, 3037 lines | 13.7 MB | 0.33 ms | 1.2 ms |
| JavaScript, 588 lines | 12.4 MB | 0.16 ms | 1.8 ms |

giallo was dropped: all 220 built in grammars load at once (30 MB before any file), the C++ grammar alone is 31 MB, it can't resume colouring in the middle of a file, and it is EUPL licensed. Its pure Rust regex engine is fine for small grammars and blows up on the very long C++ patterns

## 9. Testing, risks and publishing

**Tests:** rope edits and undo, colour state resume in the middle of a file, LSP message parsing, notebook load and save round trip on real `.ipynb` files (no diff when nothing changed), RAM measured and written in each release note

**Risks**
1- a grammar DLL built for the wrong tree-sitter ABI fails to load: the loader checks the ABI version and falls back to plain text with a one line warning
2- LSP servers differ in small ways, test each one on a real project before marking its row done
3- no text shaping in `ttf-parser`: code fonts are fine, Arabic comments show unjoined letters until shaping lands
4- notebook outputs with HTML or widgets (pandas tables, plots in plotly) show as text, matplotlib PNGs show fine

**Publishing:** same as the other apps, MIT, README with the RAM numbers, exe copied into `dist/Azaro Code.exe` by hand

## 10. Phase 2 AI Workspace handoff (7 Dec 2026)

How Azaro Code picks up Phase 2 from Zwake's Phase 1 modules without adding Node, Electron, or WebView2, keeping the window under 40 MB private RAM:

1- **Reusable Zwake modules in `Apps/Azaro Zwake/src/`:**
   - `worktree.rs`: `list`, `create`, `discard`, `diff_report` (with `DiffReport.fingerprint` over HEAD, base ref, full diff, and untracked files), `commit_dir` (blocks `.env` / secrets), `approve_and_merge` (refuses when `MERGE_HEAD`/`REBASE_HEAD`/`CHERRY_PICK_HEAD` exists, enforces shared checkout dirty-file guard, aborts only a merge it started), and `pr_prep`. Worktrees live under `<repo>/.zwake/worktrees/<name>` on branches `zwake/<name>`
   - `web.rs`: localhost/LAN HTTP + JSON bridge (`Bridge`, `RemoteSnapshot`, `RemoteAction`, `RemoteAsk`, `RemoteRoom`, `RemoteMember`). Endpoints: `GET /api/state`, `POST /api/send`, `POST /api/ask` (requires `id` and `allow`), `POST /api/diff` (`refresh`, `merge` with `confirm` and `fingerprint`, `discard` with `confirm`). Auth via `?token=`, `Authorization: Bearer`, `X-Zwake-Token`, or `zwake_tok` `HttpOnly` cookie
   - `docs/t3code-license.txt`: MIT credit notice for T3 Code workflow concepts; keep all UI and branding Azaro only
2- **Integration path in `Apps/Azaro Code/src/`:**
   - First slice: share `worktree.rs` (via a shared local crate or file) and add a worktree sidebar + inline diff tab rendered directly with Azaro Code's existing `winit` + `softbuffer` + `tiny-skia` + `ropey` + `syntax.rs` stack so any `.zwake/worktrees/<name>` folder opens and edits with zero extra process RAM
   - Second slice: add an optional localhost client against Zwake's `/remote on` bridge (`127.0.0.1:<port>`) using the token so the editor shows live rooms, busy status, `RemoteAsk` approvals (`id`-bound), and merge/discard buttons
3- **Safety invariants to keep in Phase 2:**
   - Tie every Allow/Deny action to `ask.id` and reject stale or repeated answers
   - Never merge or discard while Zwake reports `busy`, without explicit user confirmation, when the diff `fingerprint` changed since viewed, or when the main checkout already has a merge/rebase/cherry-pick or dirty-file collision
   - Keep the remote bridge off by default, localhost-only by default, and warn that LAN mode uses plain HTTP (trusted network or Tailscale only)
4- **Done when:** open any Zwake worktree from Azaro Code's sidebar, inspect syntax-coloured inline diffs, approve/merge safely or steer a running Zwake chat, with total editor private RAM still under 40 MB
