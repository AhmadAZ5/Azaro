# Azaro Zwake

A team of AI coding agents in one terminal, with one set of rules and a chat you can read. Run it with `zwake`

## Status

Claude and Gemini work. Codex can be set up but does not run yet. [PRD](docs/Azaro%20Zwake%20Product%20Requirements%20Document.md)

## Use

```
cd your-project
zwake            opens HQ in the terminal you are in
```

Right click a folder and pick `Open in Zwake` (Windows 11: under `Show more options`). `.\install-menu.ps1` adds it, `.\install-menu.ps1 -Remove` takes it away

1. A title screen with a slow sunrise, moving waves and the Zwake logo (it stays top left in HQ when the window is at least 102 wide) that stays until `enter` (`enter` during the rise finishes it first, `Ctrl+C` quits). Then HQ: a desk per AI, the chat you are in, your inbox when someone needs you, your line at the bottom
2. The team box opens first: arrows pick, `space` kills or wakes, `m` picks a model (live from `claude`, `agy models`, `codex debug models`), `enter` starts. `F2` brings it back
3. Tabs: `GLOBAL`, then a private chat per AI. `Tab` and `Shift+Tab` switch, `•` is something new, `!` needs you
4. In global everyone alive answers, one after the other, and each reads what the others said as information, not orders. `@claude` or `@gemini` picks one. A private chat is never handed to anyone else
5. `NEED ENG.AWNI`: `y` allows, `n` refuses. `y` only counts once the end of the request has been on screen and your line is empty. Reading and read only commands run without asking. **This is Claude only**
6. Each desk shows what is left of its limits and when they reset: 5 hours and week for Claude and Gemini, Codex's free plan only has a 30 day one. Checked on start, after every turn and with `/limits`, no message is sent to a model
7. **Gemini runs with `--dangerously-skip-permissions`**: it edits, deletes and runs anything, `git push` included, without asking, and is not limited to this folder. Its desk says `NO APPROVALS`. Claude's user settings are not loaded
8. `/new` gives the chat you are in a fresh memory, `/stop` or `/quit` closes, mouse wheel or arrows scroll, `PgUp` and `PgDn` jump. Replies are shown as plain text
9. `NO_COLOR` turns off colours and the title screen

## What it keeps

In your project, made on first run and used after that. It ignores itself in git

```
.zwake/
  settings.json      who is alive, models
  rules.md           extra rules for this project
  skills/            skills for this project
  global/chat.md     the global chat
  claude/            chat.md (private), memory.json
  gemini/            chat.md (private), memory.json
  codex/             chat.md, empty until Codex is wired
```

Next to the app, for every project: `azaro-zwake-data/shared/` with `rules.md`, `vocab.md` and `skills/`. If `vocab.md` is just the path of a file, that file is read

Each AI has two memories per project, global and private. A `.zwake` that Zwake did not make there asks for your trust first

Private is not locked: reading files does not ask, so an AI could open another one's `chat.md` if it went looking. It is told not to

Build: `cargo test` then `cargo build --release`, copy `azaro-zwake.exe` to `dist/Azaro Zwake.exe`. `cargo test -- --ignored` runs real turns, set `ZWAKE_SANDBOX` to an empty folder first

## Principles

- Built from scratch, with small dependencies only for low level parts.
- Light on RAM and battery.
- Works on Windows and Linux.

## Free and open source

Released under the [MIT License](../../LICENSE).

Part of [Azaro](../../README.md).
