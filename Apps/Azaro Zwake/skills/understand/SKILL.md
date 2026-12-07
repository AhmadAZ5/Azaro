---
name: understand
description: >
  Lean Zwake codebase mapper and guided tour. Maps architecture, modules,
  data flows, and entry points into a short tour or standalone HTML/SVG visual
  in docs/visuals/ without external Node plugins or bash scripts. Use for
  /understand, "explain this repo", "map this codebase", or architecture tours.
argument-hint: "[path] [--full|--graph|--visual]"
---

# Understand (Zwake Edition)

## Zwake and Eng.Awni rules (always win)

Adapted and trimmed from `understand-anything` for Azaro Zwake and Eng.Awni's projects (over 90% smaller to save tokens).

1- **Plain chat for Eng.Awni.** Talk in plain English, a few short sentences, no markdown, headings, lists, bold, code names, file paths, or line numbers unless he asks for details.
2- **Writing and docs.** Never use em dashes or tildes anywhere. Docs and files stay black and white only; use `1-`, `2-`, `3-` or `a-`, `b-`, `c-` for lists.
3- **Azaro brand.** Dark-first UI (`#000000` background, `#EDEDED` text, `#FFF601` yellow accent, `#00F1E7` aqua working state) and real logos from `brand/logo` (`bw/` on white), never a generated or glowing logo.
4- **D drive only.** Keep all code, tools, caches, and build outputs on `D:` (`D:\AZ\Azaro` and `D:\Dev\`), never write to `C:`.
5- **Zwake team rules.** Show a plan and wait for `go` before editing, claim files and never edit a file another AI claimed or touch another AI's `.zwake` folder, and never `git push` without being asked.

## What this skips on purpose

No Node/pnpm plugin, no bash scripts, no C-drive cache folders, and no multi-pass LLM subagent fan-out. Everything runs with normal file search and small targeted reads.

## Fast 4-step workflow

### 1- Pre-flight and index (no full-file dumps)

1- Resolve target folder (default: current project root).
2- Check if an existing map/visual exists in `docs/` (for Azaro apps) or `D:\AZ\Obsidian\Files\Plans` (outside Azaro). Unless `--full` is passed, check `git status` or `git diff --name-only` first and update only what changed.
3- List source files while skipping `dist/`, `target/`, `node_modules/`, `.git/`, `.zwake/`, `saves/`, `.env*`, and credential files.

### 2- Map layers and connections

Group files into clear architectural layers and trace only the key edges (`imports`, `calls`, `reads_from`, `writes_to`, `routes`):
1- **Entry**: CLI, main loop, UI entry, routes
2- **Core**: domain state, rules, business logic
3- **Storage and external**: disk persistence, IPC, external CLI/API adapters
4- **UI and docs**: screens, widgets, tests

Read only signatures, exports, and targeted slices (`StartLine`..`EndLine`) instead of whole large files.

### 3- Build the guided tour

Order 4 to 8 stops from entry point outward so someone new can read the codebase in one pass:
1- Where execution starts
2- How state or data moves through core modules
3- Where data is saved or external tools are called
4- Where tests and edge-case guards live

### 4- Write the output

1- **Default (doc map):** Write a concise black-and-white architecture map and guided tour to `docs/` (inside Azaro apps) or `D:\AZ\Obsidian\Files\Plans` (outside Azaro, using `[[wikilinks]]`).
2- **Visual (`--visual` or paired with `/visualise`):** Write one self-contained HTML file in `docs/visuals/` using inline CSS and SVG (no external scripts or network calls) showing the layers, edges, and clickable tour stops.
3- **JSON graph (`--graph` only when asked):** Write compact nodes (`file`, `module`, `service`, `endpoint`) and edges (`imports`, `calls`, `reads_from`, `writes_to`) to `.ua/knowledge-graph.json`.

Reply to Eng.Awni in a few plain sentences summarizing the shape of the codebase, where it starts, and what changed if incremental.
