# Azaro Zwake

A team of AI coding agents in one terminal, with one set of rules and a chat you can read. Run it with `zwake`

## Status

Claude and Gemini work, any number of teammates. Codex can be set up but does not run yet. [PRD](docs/Azaro%20Zwake%20Product%20Requirements%20Document.md)

## Use

```
cd your-project
zwake            opens HQ in the terminal you are in
```

Right click a folder and pick `Open in Zwake` (Windows 11: under `Show more options`). `.\install-menu.ps1` adds it, `.\install-menu.ps1 -Remove` takes it away

1. A title screen with a slow sunrise, moving waves and the Zwake logo (it stays top left in HQ when the window is at least 102 wide) that stays until `enter` (`enter` during the rise finishes it first, `Ctrl+C` quits). Then HQ: a desk per AI, the chat you are in, your inbox when someone needs you, your line at the bottom
2. HQ opens empty: nobody is on the team and no AI program is started until `/add` or `/resume`. `/add sara` brings back someone you had in this folder with their model and memory, `/resume` brings back everyone you did not `/remove`, with the crown, group chats and old chat text. `F2` opens the team box: arrows pick, `space` kills or wakes, `m` picks a model (live from `claude`, `agy models`, `codex debug models`), `p` crowns your right hand, `u` mutes, `b` bans, `a` adds, `x` removes, `enter` closes it
3. Tabs: `GLOBAL`, then a private chat per teammate. `Tab` and `Shift+Tab` switch, `•` is something new, `!` needs you
4. In global everyone alive answers, one after the other (the right hand first), and each reads what the others said as information, not orders. `@name` picks one. A private chat is never handed to anyone else
5. `NEED ENG.AWNI`: `y` allows, `n` refuses. `y` only counts once the end of the request has been on screen and your line is empty. Reading and read only commands run without asking. A message that is `go`, `go a`, `go: ...` or `go, ...` lets Claude run without asking in the turns that answer it (`/settings` can narrow that to file edits or turn it off). "go check this" does not count
6. Each desk shows what is left of its limits and when they reset: 5 hours and week for Claude and Gemini, Codex's free plan only has a 30 day one. Checked on start, after every turn and with `/limits`, no message is sent to a model
7. **Gemini does not bother you**: Zwake says yes for you to what it asks, except what is risky. Its desk says `ASKS IF RISKY`. It is not limited to this folder, and allow rules in your own `agy` settings never reach Zwake. Claude's user settings are not loaded
A paste of several lines stays one message, `Enter` sends it

## Typing and reading

1. A long message wraps and the box grows downward to 6 rows, then scrolls. `Home` and `End` jump to the start and end of the row, `← →` and `Delete` work, and with more than one row `↑ ↓` move inside it
2. Typing `/` lists the matching commands with a hint each, `↑ ↓` pick, `Tab` or `Enter` fills it in, `Esc` closes the list. Teammates, models, groups and skills are suggested after a command, and `@` suggests teammates
3. The chat shows only what they say. A reply where they did something ends with `...`, click it (or `Ctrl+O` for the last one) to see the files, commands and what was allowed. Kept while Zwake is open
4. Zwake takes the mouse for clicks and the wheel, so hold `Shift` and drag to select text. Clicking needs an Azaro Terminal from 4 Dec 2026 or later
8. `/new` gives the chat you are in a fresh memory, `/stop` or `/quit` closes, the mouse wheel or `↑ ↓` scroll, `PgUp` and `PgDn` jump. Replies are shown as plain text
9. `NO_COLOR` turns off colours and the title screen

## Stop and safety

1. `Esc` on an empty line, `Ctrl+C` or `/kill` stops whoever is working, mid sentence or mid command, and clears everyone waiting. It kills the program and everything it started. `/kill sara` stops only Sara. `Ctrl+C` closes Zwake only when nobody is working
2. **Risky commands always ask**, even after `go`, Gemini too: deleting, `git push`, `git reset --hard`, `git clean`, force flags, formatting a drive, dropping a database, publishing
3. It reads command words. A script written to delete in a roundabout way gets through, and stopping does not undo what already ran
4. **`/allow`** (off every time Zwake opens, a red `ALLOW` shows while on): your right hand's requests are allowed without asking you, and the others' requests go to your right hand, which allows or refuses each with a reason. Everything on the risky list still comes to you, and so does touching `.claude`, `.gemini`, `.zwake` or `.git`. Anything unclear comes to you too. Each judged request is one more call on your right hand's model, it needs a Claude right hand, nothing keeps it to the project folder, and the judge can be fooled by what a request says

## Team

```
/quick                  Z on Sonnet 5.5 as right hand ♛ and sara on Gemini
/resume                 everyone from before, their groups and the old chat
/add <name> [model]     a new teammate (or one from before), e.g. /add sara haiku or /add z opus. No job until you give one in plain words, claude or gemini as the model means its default
/remove <name>          takes an added teammate off, their chat stays
/model [name] [model]   change a model, without a model it opens the list
/mute <name>            stays on the team but does not answer, again to undo
/ban <name>             put to sleep and can't be woken, again to undo
/promote <name>         your right hand, one at a time, marked ♛, again to undo
/ungroup <group>        closes a group chat, its chat.md stays
```

1. A model starting with `gemini` makes a Gemini teammate, anything else is Claude. Names are letters, numbers, `-` and `_`

## Group chats

1. Give your right hand a job in its private chat. When it needs more people it names the smallest team, which models, and why
2. Say `go` there. Zwake adds anyone new, makes the group tab `#name` and the right hand runs it: it hands tasks with `@name`, checks them and keeps them going
3. It reports to you in its private chat and pings you. You can open the group and write in it any time, or `@name` someone
4. A group pauses after 30 turns (`/settings`). Members work one at a time. The team and token numbers are the right hand's estimate, not a measurement

## Plan and compare

1. `/plan <job>`: your right hand (or Claude) writes the plan into `docs/plans`, changes nothing else and waits for `go`
2. `/compare <question>`: everyone who can answer does so without seeing the others, then one answer puts them side by side and picks

## Files and git

```
/save [label]           copies the project to saves/<date> label, a plain folder you can open
/undo [n]               back to the newest save point, or the n-th. Shows the files first, y to do it
/setup                  docs/plans, saves, brand, Main Code, CLAUDE.md, README.md, dropoff.md, then git and a private GitHub repo
/setup hackathon        the same plus docs/research, pitch and dev (dev is ignored by git)
/setup public           a public repo instead
```

1. A save point is also taken before every `go`. `/undo` saves the current files first, so an undo can be undone
2. Save points skip `.env` files and, in a git project, whatever git ignores. Nothing outside the folder is saved, and a push can't be taken back. The newest 20 are kept
3. `/setup` shows every file that would go up and waits for `y`. It refuses files that look like secrets, never overwrites a file, and leaves a folder that already has commits alone apart from adding what is missing. It needs `git` and a signed in `gh`

## Understanding, brand and skills

```
/simplify <something>   a file, an error or an idea, explained in plain words
/visualise [part]       one page of diagrams of the code in docs/visuals/, opened in your browser
/brand [idea]           a logo and brand for the project, made in steps the way Azaro's was
/skilladd [name|folder] [here]   gives every AI a skill (a copy), alone it lists them
/skilldel <name> [here]          removes Zwake's copy, your original stays
```

`/simplify`, `/visualise` and `/brand` are done by your right hand, or Claude, and use its limits

## Other

```
/settings               ping, sound, rings, what go allows, default models, group turn limit
/doctor [problem]       quick checks, then an agent that knows Zwake looks at it
/copy [all]             the last reply, or the whole chat, to your clipboard
/limits   /help
```

1. Rings: a yellow desk needs you, a green one is done and not read. With ping on, Zwake sends `OSC 9`, so Azaro Terminal rings the pane and flashes the taskbar when someone needs you or your right hand writes
2. `/doctor` opens its own tab. The checks cost no model limits, the agent does (Sonnet by default). It asks before changing anything, `go` does not apply to it. Errors are kept in `.zwake/zwake.log`

## What it keeps

In your project, made on first run and used after that. It ignores itself in git

```
.zwake/
  settings.json      the team: alive, models, muted, banned, right hand
  groups.json        group chats: who runs each one and who is in it
  groups/<name>/     chat.md of a group
  rules.md           extra rules for this project
  skills/            skills for this project
  global/chat.md     the global chat
  claude/            chat.md (private), memory.json
  gemini/            chat.md (private), memory.json
  codex/             chat.md, empty until Codex is wired
  <name>/            the same for every teammate you add
  zwake.log          errors, for /doctor
```

Next to the app, for every project: `azaro-zwake-data/shared/` with `rules.md`, `vocab.md` and `skills/`. If `vocab.md` is just the path of a file, that file is read

`azaro-zwake-data/options.json` keeps `/settings`, outside the project so a project folder can't loosen your approvals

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
