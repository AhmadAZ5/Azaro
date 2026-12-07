---
name: mem-search
description: >
  Smart cross-session memory search for Azaro Zwake. Checks STATUS.md, MEMORY.md,
  and the latest dropoff.md entry first, then searches archived Zwake chats,
  CONNECTION.md, dropoff.md, app docs, and Eng.Awni's Obsidian vault in three
  steps (index, context window, matching slice) to summarize what was made, done,
  and left with minimal tokens. Falls back to claude-mem MCP tools when connected.
---

# Mem Search (Zwake Edition)

## Zwake and Eng.Awni rules (always win)

Adapted from the `claude-mem` smart search workflow for Azaro Zwake and Eng.Awni's projects.

1- **Plain chat for Eng.Awni.** Talk in plain English, a few short sentences, no markdown, headings, lists, bold, code names, file paths, or line numbers unless he asks for details.
2- **Writing and docs.** Never use em dashes or tildes anywhere. Docs and files stay black and white only; use `1-`, `2-`, `3-` or `a-`, `b-`, `c-` for lists.
3- **Azaro brand.** Dark-first UI (`#000000` background, `#EDEDED` text, `#FFF601` yellow accent, `#00F1E7` aqua working state) and real logos from `brand/logo` (`bw/` on white), never a generated or glowing logo.
4- **D drive only.** Keep all code, tools, caches, and build outputs on `D:` (`D:\AZ\Azaro` and `D:\Dev\`), never write to `C:`.
5- **Zwake team rules.** Show a plan and wait for `go` before editing, claim files and never edit a file another AI claimed or touch another AI's `.zwake` folder, and never `git push` without being asked.

## When to use

Use when Eng.Awni asks across sessions or projects:
1- "What was made, what was done, what is left?"
2- "Did we already fix or decide this?"
3- "How did we do X last time?" or "Summarize our Azaro sessions."

## Primary workflow: Zwake native three-step search

Never dump whole `chat.md`, `CONNECTION.md`, or `dropoff.md` files into context. Always work from smallest to largest and stop as soon as the question is answered.

### Step 0: Living summary first (often enough on its own)

1- Read `STATUS.md` at the project root (for Azaro, this holds Made, Done, and Left per app).
2- Check the `MEMORY.md` and `USER.md` notes already loaded at the start of the conversation.
3- Read only the newest top entry (first 30 to 40 lines) of `dropoff.md` if `STATUS.md` is missing or needs the latest session detail.

If Step 0 answers the question, stop here and summarize concisely.

### Step 1: Index search (line numbers and headings only)

Run a targeted search (`rg -n` or `Select-String`) for keywords or `^## ` headings across only the allowed files:
1- `dropoff.md` and `CONNECTION.md` at the project root
2- `.zwake/global/chat.md` and `.zwake/groups/*/chat.md`
3- App docs (`Apps/<App>/docs/`, `README.md`) or, outside Azaro apps, `D:\AZ\Obsidian\Files\Plans` (read/write directly, never via an Obsidian tool)

Privacy rule: never open, read, or search another AI's private folder inside `.zwake/` (such as `.zwake/claude/`, `.zwake/gemini/`, or `.zwake/<teammate>/`).

### Step 2: Small context window around hits

Use `read_file` with tight `StartLine` and `EndLine` bounds (about 10 to 25 lines around a matching hit) to check dates, decisions, and nearby context before reading anything wider.

### Step 3: Pull matching slices and summarize

Read only the exact sections selected in Step 2 and return a tight summary grouped into:
1- **Made**: what exists or shipped
2- **Done**: what was completed and verified
3- **Left**: open items, uncommitted work, or next steps

In Zwake chats with Eng.Awni, turn that summary into a few plain English sentences with no markdown, lists, or file paths unless he asks for details.

## Durable note taking in Zwake

Save lasting facts with Zwake's built-in memory lines (never copy whole transcripts, and never store secrets):
1- `MEMORY add: <short project fact>`
2- `USER add: <short preference about Eng.Awni>`
3- `replace: old => new`, `patch: old => new`, `remove: old`

At the end of a work session or stop, update `dropoff.md` (right hand only in global) and keep `STATUS.md` in sync with Made, Done, and Left.

## Optional fallback: external claude-mem MCP server

Use this workflow only when an external `claude-mem` MCP connection (`search` / `mem_search` / `claude_mem_search`, `timeline`, `get_observations`) is actively wired into the session and local Zwake files do not hold the needed history:

1- **Step 1 (Search index):** Call `search(query="...", limit=20, project="...")` (or the connection's advertised search tool) to get compact index rows (about 50 to 100 tokens each).
2- **Step 2 (Timeline):** Call `timeline(anchor=<id>, depth_before=3, depth_after=3, project="...")` to inspect surrounding context.
3- **Step 3 (Batch fetch):** Call `get_observations(ids=[...])` in one batch only for the filtered IDs that matter. Reach for `get_tool_uses(ids=[...])` only when exact raw command output or diffs are missing from the observation summary.
4- **Save memory:** When saving back to that external server, use `save_memory` (local worker) or `observation_add` (server runtime) only with concise, evidence-backed facts and zero secrets.
