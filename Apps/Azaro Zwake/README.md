# Azaro Zwake

A team of AI coding agents in one terminal, with one set of rules and a chat you can read. Run it with `zwake`

## Status

v0.4.0: Enter shows your message at once (the task filter runs in the background) and you can queue more while someone works. Parallel agents now get your full rules, settings edits always ask, and pings from Zwake Main count once per interval. New: `zwake foreman <folder> <goal>` runs one cheap agent per sub folder at the same time, read only, checks every SOURCE line by code, gives 3 tries then one Foreman try, and writes one report. v0.3.0: when the right hand hands tasks to two or more group members, each works at once in its own worktree (group-member), the right hand hears back once all are done, and /worktree merge decides what is kept. v0.2.1: /par runs a teammate in parallel in its own worktree, a plan missing sections is sent back up to 3 times, the Foreman writes its status file and obeys stop from Zwake Main. v0.2.0: neutral agent plug (`src/agent.rs`), parallel turns in separate worktrees, enforced doors (`src/doors.rs`, answer-list policy in `docs/answer-list-policy.md`), Foreman status registry (`src/registry.rs`, `src/foreman.rs`), full `ZWAKE.md` rules delivery (core every turn, raised cap), and Operations tab cards in Zwake Main. Claude and Gemini work, any number of teammates. Codex can be set up but does not run yet. [PRD](docs/Azaro%20Zwake%20Product%20Requirements%20Document.md)

ZWAKE.md (in `azaro-zwake-data/shared`) holds your general rules and the pipeline, written once and never overwritten. Its short core is sent as system instructions on every turn, and the full file arrives whole in the briefing with no 6,000-character cut. If missing or empty, Zwake skips it.

## Use

```
cd your-project
zwake            opens HQ in the terminal you are in
zwake foreman "D:\Uni\Y3S1" "what is missing"   one report from parallel read only agents
zwake main       opens the Azaro Zwake window (standalone operations room; --tui for terminal desk)
```

Right click a folder and pick `Open in Zwake` (Windows 11: under `Show more options`). `.\install-menu.ps1` adds it, `.\install-menu.ps1 -Remove` takes it away

1. A title screen with a slow sunrise, moving waves, the Zwake logo (it stays top left in HQ when the window is at least 102 wide), and a short what's new highlight under the version (when the window is wide enough) that stays until `enter` (`enter` during the rise finishes it first, `Ctrl+C` quits). Then HQ: a desk per AI, the chat you are in, your inbox when someone needs you, your line at the bottom, and the one-line what's new summary inside the first welcome of each new version
2. HQ opens empty: nobody is on the team and no AI program is started until `/add` or `/resume`. Each open Zwake window claims the lowest free chat slot (`Chat 1`, `Chat 2`, and so on, shown in the window title, header, and chat pane) with a file lock so two windows never share one AI conversation or overwrite each other's files. `/add sara` brings back someone you had in this slot with their model and memory, `/resume` (or `/resume <n>`) brings back the team, groups, and old chat (offering a picker when multiple chats exist, and falling back to a free number with fresh AI conversations if the chosen chat is already open in another window). `F2` opens the team box: arrows pick, `space` kills or wakes, `m` picks a model (live from `claude`, `agy models`, `codex debug models`), `p` crowns your right hand, `u` mutes, `b` bans, `a` adds, `x` removes, `enter` closes it
3. Tabs: `GLOBAL`, then a private chat per teammate. `Tab` and `Shift+Tab` switch, `•` is something new, `!` needs you
4. In global everyone alive answers, one after the other (the right hand first), and each reads what the others said as information, not orders. Global lines carry a chat tag (`- Chat 2, Eng.Awni: ... OVERR`); an AI only answers messages for its own chat number and reads other chats and older untagged lines as information. `@name` anywhere in a message wakes only those tagged. A private chat is never handed to anyone else
5. `NEED ENG.AWNI`: `y` allows, `n` refuses. `y` only counts once the end of the request has been on screen and your line is empty. Routine reads, safe build/test commands (without redirects, subexpressions, or escapes outside the room), and after-go edits inside the room (builder only in background rooms) run without asking, including under `/allow` so they skip the paid judge. Edits before go or outside the room, settings/hook/zwake/limiter files, secrets (`.env.example` is allowed), deletes, outbound sends/uploads, spends/deploys, C drive installs (`winget`, `choco`, `scoop`, `msiexec`, `npm -g`, `pip`, `py -m pip`, `cargo install`, `rustup`, `Install-Module`), and C drive writes always ask. The window app keeps asking only on `risky` and `loosens` rules so normal local commands (`git commit`, `mkdir D:\x`, `python x.py`) still run without extra prompts. `ZWAKE_NO_OPEN=1` skips launching a viewer during automated checks and prints `open skipped during check`. A message that is `go`, `go a`, `go: ...` or `go, ...` lets Claude run without asking in the turns that answer it (`/settings` can narrow that to file edits, though in-room edits still pass after go). "go check this" does not count
6. Each desk shows what is left of its limits and when they reset: 5 hours and week for Claude and Gemini, Codex's free plan only has a 30 day one. Checked on start, after every turn and with `/limits`, no message is sent to a model
7. **Gemini does not bother you**: it runs with skip permissions, so it never asks, and Zwake only warns when a call looks risky, it cannot stop it. Its desk says `WARNS IF RISKY`. It is not limited to this folder, and allow rules in your own `agy` settings never reach Zwake. Claude's user settings are not loaded
A paste of several lines stays one message, `Enter` sends it

## Typing and reading

1. A long message wraps and the box grows downward to 6 rows, then scrolls. `Home` and `End` jump to the start and end of the row, `← →` and `Delete` work, and with more than one row `↑ ↓` move inside it. Past the first or last row `↑ ↓` bring back what you sent before in this project
10. `Ctrl+Z` undoes, `Ctrl+Y` redoes, `Ctrl+A` selects everything you typed (typing replaces it, `Ctrl+X` cuts it), `Ctrl+← →` jump a word, `Ctrl+W` or `Ctrl+Backspace` and `Ctrl+Delete` delete one
11. In your own line the mouse works too: click puts the cursor, drag or double click marks, `Ctrl+C` copies what is marked (with nothing marked it still stops them). In Azaro Terminal the mark shows when you let go. After `/add name ` or `/model name ` the models of both programs are listed with their provider
2. Typing `/` lists the matching commands with a hint each, `↑ ↓` pick, `Tab` or `Enter` fills it in, `Esc` closes the list. Teammates, models, groups and skills are suggested after a command, and `@` suggests `@all` (in global and groups) and teammates
3. The chat shows only what they say. A reply where they did something ends with `...`, click it (or `Ctrl+O` for the last one) to see the files, commands and what was allowed. Kept while Zwake is open
4. Zwake takes the mouse for clicks and the wheel, so hold `Shift` and drag to select text. Clicking needs an Azaro Terminal from 4 Dec 2026 or later
8. `/new` gives the chat you are in a fresh memory inside its own chat slot while keeping its number (`Chat 2` stays `Chat 2`, other windows and `global/chat.md` stay untouched), `/stop` or `/quit` closes (releasing the slot lock and saving metadata for `/resume`), the mouse wheel scrolls, `PgUp` and `PgDn` jump. Replies are shown as plain text
9. `NO_COLOR` turns off colours and the title screen

## Autopilot

On by default. `/fullsecurity` turns it off and `go` works the way it did before, again turns it back on

1. For a job that changes files they first ask you only about the product, with choices, then give a short plan
2. You say `go` (or `go: <job>`). A reviewer checks the plan and writes the rubric: your base lines in `azaro-zwake-data/shared/rubric.md` plus one line per requested item worded as a visible result (never just "no errors"), and names a check command that prints what it verified
3. A builder, Gemini or another cheaper one when there is one, plans, builds and writes the report. A Claude only reviews and scores, on low effort and Sonnet unless you named a model. Zwake runs the test command itself, so nobody can just say it passed. Every build starts with empty memories
4. The reviewer puts your original ask next to the result (flagging missing items or unrequested extras) and scores the changed files against the rubric. A check with no output or zero tests, or any line without proof, counts as a fail. A failed test or score goes back to the builder naming the missed ask, after two failures the reviewer repairs, up to 3 repairs, then it asks you
5. **Per-model learning and free OmniRoute swarm** (`learn.rs`, `omni.rs`, `pipeline.rs`): after `go` in global, Zwake checks whether OmniRoute and Gemini are ready (starting them if needed and reporting plain errors without keys), can route normal/cheap jobs to free OmniRoute models (`pick.rs`, `/pick free`), runs up to 3 free models capped on time and tokens, scores them by rubric, and falls back to `haiku`, `sonnet` or `opus` when none passes. After each build, `learn.rs` records pass/fail, repair count, and job type (`quick`, `build`, `team`, `complex`) in `.zwake/learn.json`. Once a model reaches at least 3 runs, Zwake ranks proven builders first and attaches up to 3 short fixed prompt tips.
6. **System instructions, faster send, caps, and right hand check-in**:
   - Claude (`--append-system-prompt`) and Gemini (`_meta.antigravity.systemPrompt.append`) now receive Zwake's rules as real system instructions on every turn instead of pasted inside the chat message
   - Pressing Enter shows your message right away and returns in under 100 ms: unsure model classification and rules, memory, and history reads run off the screen thread (and `go` save points run in the background too)
   - Rules, vocab, project rules, skills list, and per-turn chat handover are capped cleanly on word or line boundaries (never cutting mid-word), large chat logs and prompt history read only the tail, and `CONNECTION.md` rotates at 1 MB
   - Small polish requests (`polish`, `tweak`, `tidy`, `small`, `tiny`, `minor`, `spacing`, `padding`, `wording`) stay small (`haiku`), and the right hand's first reply on a work request must restate what it understood and ask for `go` before changing any files (with edits forced to ask until `go`, even on trusted Gemini teammates)
   - **Auto team suggestion without a right hand**: even when no right hand is promoted (including a solo chat), the lead receives the built-in team-hire instruction on non-quick asks and any `TEAM` line it outputs turns into a `go` choice that creates the group with those models; quick one-line asks (`hi`, quick questions, typos, small polish) stay solo with no team suggestion. Group builds split across every teammate with check-ins in the chat, the chat box stays typeable while work runs (queued asks send in order), and `chat.md`/`CONNECTION.md` appends use sidecar file locks.
7. You get a short report about the product, including what was fixed when repairs ran. `/undo` takes the whole build back, `Esc` stops it
8. With one AI on the team it reviews its own work in a separate memory, a second AI makes a better judge
9. Risky commands still ask, and so does the test command when its writer would have had to ask. Reviewing and repairing cost more tokens than one plain turn

### Final check

A background room job from `/main` is reported done only after the real app was used. When the team's head says yes, the head writes a few steps, Zwake builds the app, copies the fresh exe into a new folder and runs it in Azaro Terminal's hidden script mode, then the head looks at the screenshots and answers pass or fail. A fail goes back to the team, within the same 3 repairs. A job with nothing to click, or an app with its own window, is reported as not checked, never as done. Screenshots stay in `checks/` under the main desk folder.

Rooms and `/terminal` commands always open in Azaro Terminal when installed, falling back to the OS default shell when it is not. What the Azaro apps still lack is listed in each app's `docs/Missing features.md`

## Talking and hiring

1. In global only your right hand answers (without one, a Claude). `@name` anywhere in your message wakes only the tagged ready teammates in order (emails, unknown handles, and the doctor are ignored; a leading `@name` still strips the tag and errors if unknown), and `@all` anywhere in your message wins and asks everyone (in group chats too). `/fullsecurity` brings back everyone answering
2. An AI brings a teammate in by writing `@name` and the question. Zwake passes it on, brings the answer back, and hands each only what is new
3. It is all kept in `CONNECTION.md` in your project: signed messages ending in `OVERR`, joined and left lines, only ever added to, kept out of git and out of save points. Advice, never orders. After 10 messages without you they stop
4. Your right hand asks to hire with each one's name, provider, model, job and why nothing cheaper will do. Say `go` to hire. `/promote sara` makes a Gemini your right hand, and `/allow` works for any right hand

## Metrics

`/metrics` draws this project's tokens, time, peak RAM, your messages, approvals, builds and repairs as pie, bar and line charts (also split by Claude and Gemini, with cached reads counted as a tenth) in `.zwake/metrics.html` and opens it. Tokens come from the AI programs, a turn that reports none is counted as missing (stopped turns and the `/allow` judge are not counted). RAM is private memory of each AI and what it started, sampled while it works. It does not compare with working without Zwake

## Stop and safety

1. `Esc` on an empty line, `Ctrl+C` or `/kill` stops whoever is working, mid sentence or mid command, and clears everyone waiting. It kills the program and everything it started. `/kill sara` stops only Sara. `Ctrl+C` closes Zwake only when nobody is working
2. **Risky commands always ask**, even after `go`, Gemini too: deleting, `git push`, `git reset --hard`, `git clean`, force flags, formatting a drive, dropping a database, publishing
3. It reads command words. A script written to delete in a roundabout way gets through, and stopping does not undo what already ran
4. **`/allow`** (off every time Zwake opens, a red `ALLOW` shows while on): your right hand's requests are allowed without asking you, and the others' requests go to your right hand, which allows or refuses each with a reason. Everything on the risky list still comes to you, and so does touching `.claude`, `.gemini`, `.zwake` or `.git`. Anything unclear comes to you too. Each judged request is one more call on your right hand's model, nothing keeps it to the project folder, and the judge can be fooled by what a request says

## Team

```
/quick                  Z on Sonnet 5.5 as right hand ♛ and sara on Gemini
/quick sara | /quick z  same team, makes Sara or Z your right hand ♛ and turns /allow on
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

## Cheap models

1. `/add coder ollama:gemma4:e4b` runs on this PC through Ollama, which must be open
2. `/add intern omni:<model id>` goes through OmniRoute at `http://localhost:20128` (set `ZWAKE_OMNI_URL` for another address). `/omni on` starts it, `/omni off` stops it, `/omni` shows which. Every model they offer shows when you type `/add name ` or pick with `m` in F2 on a teammate that runs on them: only text models that can use tools, free ones first It keeps running after Zwake closes and writes its own data where it always has. Its key is read from `OMNIROUTE_API_KEY` and never saved
3. They run on Claude Code, so they read and edit files and ask permission like Claude. They get no MCP, are outside `/limiter`, and never judge for `/allow`. In autopilot they build and a real Claude judges when there is one
4. Your Claude sign in is never sent to them. What goes through OmniRoute reaches whichever provider serves the model
5. Local models: raise the context length in Ollama's settings to at least 16k, the usual 4k forgets the job. A local model must be able to call tools: `gemma4:e4b` did in a test, `qwen2.5-coder:7b` did not
6. Switching a teammate between Claude, Ollama and OmniRoute starts their conversation fresh

## Start Menu

`/apps` puts every built Azaro app in the Start Menu so Windows search finds it, `/apps off` takes them away. It runs `Apps\install-apps.ps1`, which adds a shortcut for each `Apps\<name>\dist\<name>.exe`, so a new app needs nothing extra: build it and type `/apps` again. The exe carries its own logo. The shortcuts sit in your Start Menu folder on C, nothing else is written there

## Group chats

1. Give your right hand a job in its private chat. When it needs more people it names the smallest team, which models, and why
2. Say `go` there. Zwake adds anyone new, makes the group tab `#name` and the right hand runs it: it hands tasks with `@name`, checks them and keeps them going
3. It reports to you in its private chat and pings you. You can open the group and write in it any time, `@name` someone, or use `@all` anywhere in your message to wake everyone in the group
4. A group pauses after 30 turns (`/settings`). Members handed tasks together work at once, each in its own worktree, or one at a time when the folder is not a git repo. The team and token numbers are the right hand's estimate, not a measurement

## Plan and compare

1. `/plan <job>`: your right hand (or Claude) writes the plan into `docs/plans`, changes nothing else and waits for `go`
2. `/compare <question>`: everyone who can answer does so without seeing the others, then one answer puts them side by side and picks

## Memory

The AIs keep short notes that every new conversation starts with: `USER.md` about you, for all projects (1375 characters), and `MEMORY.md` about this project (2200 characters). Both are plain text you can edit, entries separated by a line with only `§`

1. An AI saves by putting `MEMORY add: fact` or `USER add: fact` alone on a line of its reply, also `replace: old => new`, `patch: old => new` and `remove: old`. Zwake says on screen what was saved or refused, no yes is asked, the lines of one reply go in together or not at all
2. Notes that look like prompt injection, data theft, hidden characters or a hardcoded secret are refused. One typed into the file by hand is shown to the AIs as `[BLOCKED ...]`. The check matches known wording, a reworded attack can get through
3. A conversation gets the notes when it starts and keeps them, so the prompt cache holds. Later changes show after `/new` or in a new conversation
4. A file with an entry longer than its whole limit is copied to `.bak.<time>` before anything in it is removed, and takes no new text until tidied

Memory rules ported from [NousResearch/hermes-agent](https://github.com/NousResearch/hermes-agent), MIT License, Copyright (c) 2025 Nous Research ([license](docs/hermes-license.txt))

## Saving tokens

```
/limiter                your daily Claude limit and how much of it today used
/limiter 20             20% of your weekly Claude allowance a day (1 to 100, it starts at 15)
/limiter off            no daily limit
/compact [name]         swaps a long conversation for a short summary
/pick [tier|auto] [job] override the task filter (`haiku`, `sonnet`, `opus`, `team`, `auto`)
```

1. **Daily limit**: 15 means 15 points of the weekly figure on the desk, not 15% of what is left. Zwake adds up how far that figure rises from the first reading of the day, including use outside Zwake after that reading, and `/limiter` says since when it counted. Use before it is not seen, the figure is in whole percents so small amounts show late, and the day starts again at local midnight. The count is shared by all projects
2. You are warned once at 80%. At the limit no new Claude turn or Claude `/allow` judge call starts (requests come to you), a turn already running finishes so it can go a little over, Gemini carries on and queued Claude teammates are skipped. Autopilot waits and keeps the job: raise the limit, then say `go` in its chat
3. Only you change it with `/limiter`, and a request from an AI that names its file `limiter.json` always asks. If the figure can't be read, Zwake says so once and carries on
4. **Long chats**: past 100 thousand tokens a message Zwake suggests `/compact`, once per conversation (Claude only, Gemini reports no size). It never compacts on its own. `/compact` costs one turn, uses the right hand in global and the lead in a group unless you name someone, and keeps the old conversation if no summary comes back
5. **Cheaper model**: in `/settings`, off by default. Claude teammates on opus or the program default run on sonnet, haiku stays haiku, saved models don't change
6. **Shorter test output**: when Zwake runs the test command, passing and progress lines are dropped so the reason it failed is what gets sent back. Commands the AIs run themselves are not touched
7. **Task filter**: ordinary tasks in global and `/main` pass through one shared filter (`pick.rs`) before reaching the right hand or main desk agent. Plain rules run first at zero cost (quick answers to `haiku`, normal builds to `sonnet`, free-model jobs to OmniRoute when free models are available, multi-part jobs to a small team via `TEAM`, and `opus` only on explicit security, architecture or big refactor rules). Only when rules are unsure (and `/limiter` allows it), a short-timeout one-word `haiku` call classifies (`cheap`, `normal`, or `team`, never `opus`), falling back to `sonnet` on failure without blocking the message. Bare `go`, slash commands and room-question answers skip it. Zwake shows one plain line saying who got the job and why, and `/pick` lets you override it

## Files and git

```
/save [label]           copies the project to .zwake/saves/<date> label, a plain folder you can open
/undo [n]               back to the newest save point, or the n-th. Shows the files first, y to do it
/setup                  a menu of modes (below), pick one to prepare this folder
/setup <mode>           the same without the menu: research, game, studying, hackathon, important, extra, public
/setup private          the normal layout and a private GitHub repo (what /setup alone did before)
/setup <mode> public    a public repo instead, for game, hackathon and important
/worktree [cmd] [name]  isolated git worktree per chat/group (`new`, `list`, `use`, `merge`, `discard`, `off`)
/diff [commit|pr]       scrollable diff review, approve and merge worktrees, local commit, or PR prep
/remote [on|lan|off]    token-protected phone/browser bridge for live chat, diffs and approvals
/send <file>            offer a file to the paired phone
```

Every mode adds AGENTS.md (with CLAUDE.md and GEMINI.md pointing to it), README.md, dropoff.md and .gitignore. The normal layout is docs/plans, brand and Main Code

| Mode | Folders | GitHub |
|---|---|---|
| Research | docs/research, docs/sources, docs/plans | none |
| Game development | normal, docs/design, assets/art, assets/audio | private |
| Studying | material, notes, docs/study | none |
| Hackathons | normal, docs/research, pitch, dev (ignored by git) | private |
| Important projects | normal, docs/decisions, and a save point | private |
| Extra | normal | none |
| Public | normal | public |

1. A save point is also taken before every `go`. `/undo` saves the current files first, so an undo can be undone
2. Save points skip `.env` files and, in a git project, whatever git ignores. Nothing outside the folder is saved, and a push can't be taken back. The newest 20 are kept
3. `/setup` shows what it would make and every file that would go up, then waits for `y`. It never overwrites a file (an AGENTS.md you have stays, without the mode notes). For GitHub modes it refuses files that look like secrets, leaves a folder that already has commits alone apart from adding what is missing, and needs `git` and a signed in `gh`. Research, Studying and Extra never run either
4. `/remote` is off until you start it. `/remote on` listens on `127.0.0.1` only; `/remote lan` uses plain HTTP so others on the same Wi-Fi could read the token, so use it only on a trusted network or over Tailscale. Phone approvals are tied to the active question, and phone merge or discard asks for confirmation and refuses if an AI is busy or the worktree changed since the diff you saw
   On a phone: the page looks like Zwake, and the browser menu's "Add to Home screen" gives it the Zwake icon. Over plain HTTP, Android usually adds a shortcut that still shows the browser bar. The phone stays paired across restarts until you run `/remote rotate`, then open the new link (or paste it into the page). `/remote lan` is remembered until `/remote off`, so the next Zwake you open is reachable (the first open window serves the phone). The phone app has two tabs: Zwake (the window app, port 7750: chat, jobs, approvals, tasks) and Code (port 7730). Each works while its app is open. The Phone page in the Zwake window switches the link on or off, shows the pairing link, and passes messages and files both ways with no AI in between. Drop photos or files into `D:\AZ\Zwake Inbox\To phone` and they show under From PC on the phone.
   Phone app: build it with `android/build.ps1`, install `dist/Azaro Zwake.apk`, then paste the link. After that the app updates itself from the PC each time `build.ps1` makes a newer version (Android asks you to allow it the first time, and the app closes to update, open it again). To reach the PC from any network, run Tailscale on both and use the `100.x` link. The PC has to be on and awake. `+` attaches a file: with a message it goes to the agent (`.zwake/inbox`), without one it lands in `D:\AZ\Zwake Inbox`.
5. Isolated worktrees, diff review, and local remote bridge ideas are adapted under MIT from [pingdotgg/t3code](https://github.com/pingdotgg/t3code) ([license](docs/t3code-license.txt)); Azaro Zwake is unofficial and uses only Azaro branding

## Understanding, brand and skills

```
/simplify <something>   a file, an error or an idea, explained in plain words
/visualise [part]       one page of diagrams of the code in docs/visuals/, opened in your browser
/study [topic or date]  a study plan from the material in the folder, in docs/study/, with a page opened by whatever opens .html on your PC
/brand [idea]           a logo and brand for the project, made in steps the way Azaro's was
/skilladd [name|folder] [here]   gives every AI a skill (a copy), alone it lists them
/skilldel <name> [here]          removes Zwake's copy, your original stays
```

`/simplify`, `/visualise`, `/study` and `/brand` are done by your right hand, or Claude, and use its limits. `/study` reads your material without changing it, writes a dated plan each time, and says so when there is nothing to study

## Other

```
/settings               ping, sound, rings, what go allows, default models, group turn limit, colour theme, cheaper Claude models
/metrics                charts of tokens, time, RAM and builds
/fullsecurity           autopilot off or on
/mcp [enable|disable claude|gemini]   Claude gets only the Supabase MCP (on by default), Gemini none, saved for all projects
/doctor [problem]       quick checks, then an agent that knows Zwake looks at it
/copy [all]             the last reply, or the whole chat, to your clipboard
/limits   /help
/main                   open the standalone Azaro Zwake Main desk (or enter the terminal desk)
/drop <path>            copy a file into DropPoint and use it in chat
/task /remind /timer /cal /room /open   manage main desk items
/terminal [cmd]         open Azaro Terminal in this folder (falls back to default shell)
```

1. Rings: a yellow desk needs you, a green one is done and not read. With ping on, Zwake sends `OSC 9`, so Azaro Terminal rings the pane and flashes the taskbar when someone needs you or your right hand writes
2. `/doctor` opens its own tab. The checks cost no model limits, the agent does (Sonnet by default). It asks before changing anything, `go` does not apply to it. Errors are kept in `.zwake/zwake.log`
3. In `/main`, the desk agent delegates room work in the background with `RUN: room => goal`: the room's team resumes or initializes (asking first if the folder is untrusted), runs autopilot with main-only allow permissions while pausing in `/main` for risky commands (`guard::risky`, `guard::loosens`) or product choices, asks only the room head whether it does the job for Eng.Awni, and wakes the desk agent to update the desk and report back in plain words. `Esc`, `/kill`, or closing Zwake stops active room jobs cleanly

## What it keeps

In your project, made on first run and used after that. It ignores itself in git

```
.zwake/
  chats/<n>/         per-window slot (lock, meta.json, team.json, groups.json, limiter.json, learn.json, <name>/memory.json); unheld slots unused for 30 days are cleaned up
  settings.json      shared project team catalog (load-merge-write under lock)
  groups.json        shared project group catalog (load-merge-write under lock)
  groups/<name>/     chat.md of a group
  rules.md           extra rules for this project
  MEMORY.md          notes the AIs keep about this project
  skills/            skills for this project
  global/chat.md     the global chat (lines tagged with Chat N)
  claude/            chat.md (private)
  gemini/            chat.md (private)
  codex/             chat.md, empty until Codex is wired
  <name>/            the same for every teammate you add
  zwake.log          errors, for /doctor
  stage/             autopilot stage contract (CONTEXT.md, plan.md, rubric.md, check.md)
  metrics.jsonl      the numbers behind /metrics
  prompts.jsonl      what you sent, for the up arrow
```

Next to the app, for every project: `azaro-zwake-data/shared/` with `rules.md`, `vocab.md`, `rubric.md`, `USER.md` and `skills/` (seeded from `skills/` next to the app: `icm-architect`, `ponytail`, `prompt-master`, `i-have-adhd`, `unslop`, `copywriting`, `brag-slim`, `brag`, `mem-search`, `understand`, and `codixel` (pixel art from a reference image, by mankidev, MIT), all tuned for Zwake and Azaro; skills load only on demand). Existing skills and an already-edited `rules.md` are never overwritten, so use a new data folder or remove `rules.md` to pick up new default rules. If `vocab.md` is just the path of a file, that file is read

Colour themes (Default, Midnight, Paper, Amber, Forest): pick one in Azaro Zwake Main under Menu, More, Colour theme, or in `/settings`. Both save it in `options.json`, and an unknown name uses Default. Design notes and rendered frames are in `docs/research/`.

`azaro-zwake-data/options.json` keeps `/settings`, outside the project so a project folder can't loosen your approvals. `limiter.json` beside it keeps the daily limit and today's count, and `seen.txt` marks which version's what's new note was already shown in the chat welcome

Each AI has two memories per project, global and private. A `.zwake` that Zwake did not make there asks for your trust first

Private is not locked: reading files does not ask, so an AI could open another one's `chat.md` if it went looking. It is told not to

Build: `cargo test` then `cargo build --release`, copy `D:\Dev\cargo-target\release\azaro-zwake.exe` (not the one in this folder's `target`) to `dist/Azaro Zwake.exe`, renaming a running one first. `cargo test -- --ignored` runs real turns, set `ZWAKE_SANDBOX` to an empty folder first

## Principles

- Built from scratch, with small dependencies only for low level parts.
- Light on RAM and battery.
- Works on Windows and Linux.

## Free and open source

Released under the [MIT License](../../LICENSE).

Part of [Azaro](../../README.md).
