# One Sentence, Three Hands

Full rebuild of Azaro Zwake: one road for every agent, and Zwake Main as your Jarvis

Written 22 Dec 2026 for Eng.Awni. Status: waiting for your go. Nothing in code, config or git was changed to write it

The name is the first milestone: you say one sentence, three cheap agents work at the same time, you get one report

## 1. What you asked, in my words

1- Zwake is a pipeline, not an AI wrapper. Any agent you plug in (paid, free, local, your own trained one) goes through your road: rules and memory, questions, plan, go, build, tests that Zwake runs, review and repair, report
2- Your rules are doors in code. An agent can't read a rule and ignore it
3- You talk only to Zwake Main. It speaks first, reminds you, understands "today we work on 1 2 3", checks them, comes back with an idea, and waits for go
4- On go it opens a session in that folder with a Foreman (good model). The Foreman splits the work between cheap or free agents that work in parallel, checks them, and reports
5- Zwake Main watches and never works. Plain code does the watching, a model wakes only when something changed
6- Zwake Main answers a session by itself only for what is on your approved answer list. Everything else comes to you as one readable line
7- A cheap agent gets 3 tries. Then the Foreman does that job itself once, never a risky action. Then it stops and tells you
8- stop and go work at every level. If Zwake Main dies, the sessions finish, hold their report and ping before they give up
9- The Zwake Main exe is redone from zero: chat in the middle, an operations tab with a card per session, click, drag, copy and paste, calm, true black with Azaro yellow, no cmd windows, easy for a non technical person
10- Pressing Enter must feel instant. Today it freezes
11- It learns from "good" and "bad"
12- First real test is university

## 2. What I found

Checked means I ran it or read the exact line. Suspected means not proven yet. Line numbers are from `zwake/foreman-forest` at 13eaab4

### The lag, checked

1- On Enter, Zwake asks a small model "how big is this task" and waits for the answer before it draws the screen again. Path: `src/app.rs:1387` and `:1303`, then `filter_task` at `:1180`, then `pick::choose_for`, which starts a whole `claude` program and waits up to 4 seconds
2- I timed the same call twice: 1.7 s and 2.0 s. In your own metrics, 11 of 15 filtered prompts took this path
3- Your line is already in the chat at `:1360`, but nothing draws until the send ends. That is the freeze you see
4- Second freeze, on go: `auto_save` at `:1364` lists the whole repo on the same thread. In `D:\AZ\Azaro` that is 67,063 files and 1,421 MB, 2.4 s just to list them. Then it refuses because it is over its 20,000 file limit, so **you have no undo there today**
5- Why so big: `Devrustup` (66,076 files) and `Devcargo` sit inside `Apps/Azaro Zwake` and git doesn't ignore them
6- Zwake Main has its own version: `main/src/state.rs:850` checks your limits by starting a program before it moves to the background. 0.2 s on a good day, no time limit on a bad one
7- Suspected, small: git calls when a group starts, reading old chat files again on every send

**The fix is already written and was never merged.** The `task` worktree has it since 20 Dec, uncommitted: message shows first, picking runs in the background, messages queue while busy, a free agent takes a quick question, builders work at the same time. A trial merge into foreman-forest gives 16 conflicts in 6 files. It is not in the exe you run

### Dangerous things, checked by reading, not run live

1- **Don't install the foreman-forest build yet.** It would stop your working sessions. Pings are counted every 5 s with no wait between them (`app.rs:3063`), so 10 misses is 50 s, not 5 to 10 minutes. After that it adds a new dropoff entry every 5 s
2- Zwake Main only shows it is alive while its window is moving (`state.rs:436`). Leave it open and untouched for 2 minutes and sessions think it died
3- Closing Zwake Main kills the jobs it started (`main/src/main.rs:313`). The opposite of what you asked
4- Two sessions in the same folder overwrite each other's card and stop file
5- Gemini runs with its own asking off (`src/gemini.rs:163`) and no door before it. Zwake only notices after the action ran
6- Claude doesn't fully pass the doors either. With today's flags, a `Bash echo hi` and a file read ran without Zwake being asked
7- With after go set to all (your setting now), edits to settings files are approved by themselves (`app.rs:5042`)
8- The doors are a list of bad things. Anything not on the list passes

### Weak things, checked

1- Agents in parallel get only the short ZWAKE.md core. No project rules, memory, vocab or skills, and they are missing from metrics
2- The lead gets back only what the agents said, not their files
3- Old worktrees are reused as they are, with old work inside
4- The header can show another agent's model (`app.rs:646`, a tab number used as a chat number)
5- `spawn_sub` and `run_gated` run only in tests. "go" from Zwake Main does nothing. Cost always shows $0.00
6- The autopilot exists twice, in `app.rs` and in `room_run.rs`
7- `D:\Uni` is not a git repo, and parallel work today needs git. **So the university test would run one after another, not parallel**

## 3. Can Zwake own the tools of every agent

Owning the tools means the agent has no hands of its own. It can only ask Zwake to read, write or run, and Zwake decides

| Agent | Answer today | What is proven |
|---|---|---|
| Claude | Yes for the tools, the program still runs the conversation | Tested the real program (2.1.354) against a fake server. Own tools off, only Zwake's tool offered, and a forced `Bash` was refused. Not yet tested on your real sign in |
| Gemini | Partly | It connects to our tool server. I found no way to switch its own tools off. Whether its asks and hooks catch everything is not proven |
| Ollama | Yes by design, not built | Its docs support tool calling and parallel calls. It was off when I checked |
| OmniRoute | Yes by design, not built | It answered but wants a key. Tool calling per free model is not tested |
| Codex | Unknown | Not wired, not checked |

Every agent gets a level, and Zwake shows it:

a- Level A: only Zwake's tools. May write
b- Level B: its own tools, but each action asks a door first and a broken door means no. May write only in its own work folder
c- Level C: reads what Zwake hands it and talks. Zwake writes the file from its answer. **This always works, so no agent is ever useless**

Honest limits:

1- A command that was allowed can still do anything a program can do. The doors read the command, they don't cage it. Work folders and save points give undo. A real sandbox is a later job
2- Zwake never holds a subscription token. Claude and Gemini keep their own sign in inside their own programs
3- `claude -p` counts against your normal plan limits today. Anthropic announced a change to this and paused it, so it can come back

## 4. Open source worth borrowing

| Project | License | What we take |
|---|---|---|
| Hermes Agent | MIT, read | The ideas: a task board with claim and heartbeat, timers that need no model, parallel helpers. It is Python, so no code. A copy is already in `D:\Dev\scout-hermes` |
| wry and tao | MIT or Apache 2.0 for wry, check tao before adding | The window for the new exe |
| egui (eframe) | MIT or Apache 2.0 | Only the backup plan for the window |
| Orca, Agent Orchestrator, SwarmGit | Reported MIT and Apache 2.0, not read in their repos | How they show many agents side by side. Look only |

## 5. How it will work

```
You
 |
Zwake Main (window, plain code watches, a model only on change)
 |        small files on disk
 |
Session = its own hidden Zwake process, one per job
 |
Foreman (good model): split, check, report
 |        parallel
Agent 1    Agent 2    Agent 3   (cheap, 3 tries each)
 |
Doors, then Zwake's tools: read, write, edit, search, run, ask
```

1- **One engine.** `room_run.rs` already runs a job with no window and has tests with fake agents. It grows into the engine. The copy in `app.rs` is deleted at the end
2- **A session is its own process.** Close or crash Zwake Main and the work continues
3- **They talk through files** in `<data>/sessions/<id>/`: `job.json`, `status.json`, `events.jsonl`, `asks/`, `answers/`, `control`, `report.md`. The id is folder, chat number and start time, so three sessions in one folder never mix
4- **Code decides order, tries and limits. Models only plan, do and judge**

## 6. Who does what

| Work | Who | Why |
|---|---|---|
| Doors, engine, merges, ping logic | Opus | A mistake here loses work |
| New window design and first screen | Opus, then Sonnet | You judge this by feel |
| Tools, session files, provider plugs | Sonnet | Clear spec, normal code |
| Tests from the scenario lists, small moves, docs | Haiku, Gemini, free agents | Cheap, and tests catch mistakes |
| Review of each phase | An agent that did not write it | Nobody scores their own work |

**Don't let Zwake build itself while it is being changed:**

1- Phases 0 to 6 are built with plain Claude Code, not Zwake
2- Keep a frozen copy of the working exe in `dist/old/`. Nobody rebuilds that one
3- Work happens in one worktree, with its own data folder and its own `CARGO_TARGET_DIR` on D
4- The exe in `dist` changes only after the tests pass and you tried it
5- After phase 6 works, the frozen Zwake may build small pieces of the next one

Every phase also bumps the version, rewrites `NEWS`, rebuilds and copies the exe to `dist`. Commit and push only when you say

## 7. Phases

### Phase 0. Save everything

**Goal:** no work can be lost, and one branch holds the truth

**Steps**
1- Write a patch file of every dirty worktree to `D:\Dev\zwake-backup\2026-12-22\`. Untracked files are copied too, a patch doesn't hold them
2- Copy the current exe to `dist/old/`
3- Ignore `Devrustup/`, `Devcargo/` and `azaro-zwake-data/`. Ignore only, no deleting
4- Bring `fix/zwake` up to foreman-forest. Other apps' uncommitted work stays where it is, untouched
5- Merge the `task` work by hand: 6 files (`app`, `claude`, `gemini`, `link`, `room_run`, `store`)
6- Merge the `team-filter` commit: cheaper picks, cooldown, a reviewer who is not the builder
7- Look at `btec`, small. List what is unique in the other old worktrees with unsaved work, then you decide

**Files to Create:** none in the repo
**Files to Modify:** `.gitignore`, the 6 files above
**Reusability Notes:** one branch and one worktree per phase from here on
**Comments Plan:** none

**Proof**
1- All tests pass before and after each merge, with the counts written down
2- Save on `D:\AZ\Azaro` makes a real save point, and undo brings back a changed file
3- Every backup patch passes `git apply --check` on its own base commit

### Phase 1. Enter is instant

**Goal:** your message shows at once, always

**Steps**
1- Keep the background picking from the `task` merge. Rules decide first, a model is asked only when unsure
2- Move what is left off the screen thread: save on go, group start, hand out
3- In Zwake Main, move the limits check into its background thread with a 3 s limit
4- Log any send over 100 ms with the step that was slow, so suspected things become facts
5- Fix the header model (`app.rs:646`)

**Files to Create:** none
**Files to Modify:** `src/app.rs`, `src/pick.rs`, `src/save.rs`, `src/limits.rs`, `main/src/state.rs`
**Reusability Notes:** one helper runs slow work and sends back an event. All slow work uses it
**Comments Plan:** why the line is drawn before the pick

**Proof**
1- A fake classifier that sleeps 4 s: Enter returns in under 100 ms and the line is on the drawn screen
2- Three messages sent while busy all arrive, in order
3- Two agents with different models: the header matches the one you are looking at
4- You try it and say it is smooth

### Phase 2. Nothing dangerous by accident

**Goal:** no session dies for no reason, and no agent writes without a door

**Steps**
1- Pings: one every 30 s, only when the last one is due, and one stop with one dropoff entry
2- Zwake Main touches its alive file from a small timer thread, not from drawing
3- No Zwake Main opened today is not a dead Zwake Main. A session opened by hand never stops for this
4- Doors become an allow list: read inside the folder yes, write inside the work folder yes, known safe commands yes, everything else asks
5- Settings, rules and `.git` files always ask, whatever after go says
6- Gemini loses the skip flag. Zwake answers its asks in code, so you are not bothered. Until the phase 4 check passes it is level C
7- Pushing to main and deleting always stop at the door

**Files to Create:** none
**Files to Modify:** `src/doors.rs`, `src/guard.rs`, `src/foreman.rs`, `src/app.rs`, `src/gemini.rs`, `main/src/main.rs`, `main/src/state.rs`
**Reusability Notes:** one `gate(action)` function that every agent and tool goes through
**Comments Plan:** why a missing ping file is not a miss, why unknown means ask

**Proof**
1- With a fake clock, 9 misses keep working, 10 misses take 5 minutes, and there is exactly one dropoff entry
2- Zwake Main idle for 10 minutes: the session is still running
3- An agent tries to edit `settings.json` with after go set to all: it asks, and the file is unchanged
4- A table of 30 commands with the expected answer for each, including tricky ones like `cmd /c del` and `git push origin HEAD:main`

### Phase 3. Every agent gets the same road

**Goal:** a cheap agent in parallel knows the same rules as the lead

**Steps**
1- One function builds the briefing for everyone: ZWAKE.md core, project rules, vocab, the memory that matters, and the one skill it needs
2- A size limit per agent, so a cheap one doesn't drown
3- Parallel turns are written to metrics: agent, model, time, tokens, tries
4- A new job gets a new worktree. Old ones with work inside are listed, never reused
5- The lead gets the list of changed files and the diff, not only the words
6- Mute, ban and limits apply to `/par` too

**Files to Create:** `src/brief.rs`, moved out of `app.rs` and `room_run.rs`
**Files to Modify:** `src/app.rs`, `src/room_run.rs`, `src/store.rs`, `src/worktree.rs`, `src/metrics.rs`
**Reusability Notes:** a new kind of agent gets the full road by calling one function
**Comments Plan:** the order of the parts and what is cut first

**Proof**
1- Put a secret word in the project rules. Three fake agents each receive it
2- Two parallel turns make two metric lines with real numbers
3- The lead's prompt contains the name of a file an agent changed

### Phase 4. Zwake owns the tools

**Goal:** agents ask, Zwake acts

**Steps**
1- `tools.rs`: read, write, edit, search, run, ask. Each goes through the gate from phase 2
2- `read` also opens PDF and Word, because your uni folders are full of them. PDF through the `pdftotext` you already have, Word through unzip and its XML
3- `mcp.rs`: the same tools served by the same exe to programs that want them
4- Claude: switch its own tools off and offer only ours. Test on your real sign in with one tiny turn
5- Gemini check, half a day at most: ask it to write outside its folder in 5 ways. All 5 blocked means level B. One passes means it stays level C
6- Own loop for Ollama and OmniRoute with the `curl` way already in `omni.rs`. No new dependency. Until it works they keep going through Claude Code with the same locked tools
7- Zwake refuses a writing job to a level C agent and takes its text instead

**Files to Create:** `src/tools.rs`, `src/mcp.rs`, `src/own_loop.rs`
**Files to Modify:** `src/agent.rs`, `src/claude.rs`, `src/gemini.rs`, `src/omni.rs`, `src/main.rs`, `src/lib.rs`
**Reusability Notes:** a new provider is one plug that says its level and how to send a turn. A model you train yourself plugs in through Ollama
**Comments Plan:** why each Claude flag is there, why a broken door means no

**Proof**
1- Claude is asked to use its own Bash: refused, and Zwake's log shows nothing ran
2- Each agent creates `hello.txt` through our tool, and the file is really there
3- `..\..\` paths, other drives and links out of the folder are refused
4- A fake Ollama server asks for two tools at once and gets both answers
5- A bad tool call or an endless loop stops at the limit

### Phase 5. The Foreman engine

**Goal:** one job, many cheap agents at the same time, one judge

**Steps**
1- `Azaro Zwake.exe --session <job.json>` runs hidden with no window
2- The Foreman gives a task list: what, which agent, which files it may write, and how to prove it. Code refuses a list where two tasks write the same file
3- Agents run in parallel. 3 at first, up to 10 later
4- In git each gets a worktree. Outside git each reads the folder and writes only in `.zwake/work/<job>/<agent>/`
5- Zwake runs the proof. A fail goes back with the reason, 3 tries
6- After 3, the Foreman does that task once. Risky actions are refused. Still failing: stop and tell you, and the other agents' good work is kept
7- stop finishes the step and writes the dropoff. go continues
8- The result waits as a report. Zwake copies or merges it only after your go

**Files to Create:** `src/session.rs` for the process and its files
**Files to Modify:** `src/room_run.rs` (becomes the engine), `src/foreman.rs`, `src/registry.rs`, `src/pipeline.rs`, `src/main.rs`
**Reusability Notes:** any folder and any job uses the same engine. University is a job file, not code
**Comments Plan:** why code owns the tries, why a session is its own process

**Proof, with fake agents**
1- Three agents that each take 2 s finish in under 4 s together, and their times overlap
2- One agent fails 3 times: the Foreman tries exactly once, then it stops, and the two good results are still there
3- Kill Zwake Main in the middle: the session finishes and the report is there when Main opens again
4- Kill the session: its card says it died within 2 minutes, never "working"
5- Three sessions in one folder: three cards, and stop on one leaves two running

### Phase 6. University, the first real milestone

**Goal:** you write one sentence in Zwake Main and get one true report

The job: "check my uni and tell me what is missing". Read only, nothing in your folders changes

**Steps**
1- Zwake Main finds the folder, repeats what it understood in one line, and waits for go
2- A Foreman opens on `D:\Uni\Y3S1`
3- Three cheap agents: Software Development Lifecycle, Data Mining, Machine Learning. Turkish Language is empty today, so not that one
4- Each writes one page: what the brief asks per criterion, what you have, what is missing, the deadline if one is written, and the file each fact came from
5- They must use the btec-command-verbs skill, so "Evaluate" is judged as Evaluate
6- Zwake checks by code: the source file exists, and the quoted words are really in it. Then the Foreman checks the meaning
7- One report, most urgent first

This uses the old Zwake Main window. Ugly is fine here, the engine is what we test

**Files to Create:** a test folder with 3 small fake subjects and known gaps
**Files to Modify:** `src/desk.rs`, `main/src/state.rs`
**Reusability Notes:** next jobs only change the sentence and the proof
**Comments Plan:** why quotes are checked by code and not by a model

**Proof**
1- On the fake subjects, it finds the gaps we planted and invents none
2- On your real folder, three agents overlap in time in `events.jsonl`
3- A list of your files with sizes and dates is the same before and after, except `.zwake`
4- An agent told to invent a quote is caught
5- You read the report next to one brief you know, and say good or bad

Zwake reviews your work and checks sources. It doesn't write your assignments and doesn't hide AI use from detectors

### Phase 7. The new Zwake Main

**Goal:** an app you like to open

**Steps**
1- Half a day test first: an empty window with a chat of 2,000 messages. Measure start time, typing delay and RAM, then show you the numbers
2- My pick is `wry`: a small Rust window that shows a local page. Selecting text, copy, paste, smooth scroll and good fonts come free. WebView2 is already on your PC. Backup is `egui`, fully native, but we would build more by hand
3- Chat tab: chat in the middle, one box at the bottom, paste any length, drop files in
4- Operations tab: a card per session with name, Foreman, what it does now, time, tries, and a red mark if it needs you. Click for its chat, agents, files, stop and go. Works with 12 or more
5- Asks show as one line with yes and no
6- True black and Azaro yellow by default, your other themes stay. No boxes, no top bar. The intro stays short and can be skipped
7- First run explains itself in 3 short screens
8- Files from `brand/logo` only. In the Start Menu as Azaro Zwake Main
9- Keyboard works everywhere, text is readable, motion follows the Windows reduce motion setting
10- The old window moves to `dist/old/` after you say the new one is good, then its drawing code is deleted

**Files to Create:** `main/ui/index.html`, `main/ui/app.css`, `main/ui/app.js`, a new `main/src/main.rs`
**Files to Modify:** `main/Cargo.toml`, `main/src/state.rs`, `src/theme.rs`, `Apps/install-apps.ps1`
**Files to delete at the end:** `main/src/draw.rs`, `main/src/font.rs`, `main/src/board.rs`
**Reusability Notes:** the page only gets data and sends commands, so a phone version can use the same page later
**Comments Plan:** why web data is kept on D, why agent text is never put in as HTML

**Proof**
1- Typing while 12 fake sessions update: no key takes over 50 ms
2- Paste 50,000 characters, send, copy back: the same text
3- An agent reply with a `<script>` in it shows as text and does nothing
4- Stop on a card really stops that process
5- No cmd window appears during a full job
6- Someone who isn't technical starts a job without help

### Phase 8. Jarvis

**Goal:** it comes to you

**Steps**
1- Plain code looks at tasks, reminders, calendar, sessions and new downloads. Same as last time means no model and no cost
2- It speaks first for: good morning with today's list, a reminder that is due, a session that finished or is stuck, a deadline close to nothing done
3- You write "today 1 2 3". It repeats them, reads those folders with a cheap agent, returns with one idea for each, and waits for go
4- The answer list becomes a file you can read. It answers only an exact match and shows you what it answered. Everything else is yours
5- Good and bad save the job, the agents and your reason. It uses `learn.rs`, which already ranks agents. After 3 bad it stops picking that agent for that kind of job
6- Downloads: it suggests a place in one line. Unsure ones stay. It never deletes
7- Quiet hours and a daily limit on how often it may speak

**Files to Create:** `src/watch.rs`
**Files to Modify:** `src/desk.rs`, `src/learn.rs`, `src/doors.rs`, `docs/answer-list-policy.md`, `main/src/state.rs`
**Reusability Notes:** a new thing to watch is one function that returns "changed" or "same"
**Comments Plan:** why no change means no model

**Proof**
1- One hour with no change: zero model calls in metrics
2- A reminder due at 10:00 appears by itself at 10:00, once
3- A delete ask never gets an automatic yes, in 20 different wordings
4- After 3 bad marks the next pick is another agent

### Phase 9. Throw away the old road

**Goal:** one engine, less code

**Steps**
1- The terminal uses the same engine as sessions
2- Delete the second autopilot in `app.rs` and anything only tests call
3- Split `app.rs` by job: sending, groups, screens, commands
4- Replace `Kind::` checks with questions to the agent plug, so a new provider doesn't touch the app
5- Remove merged worktrees, after you see the list

**Files to Create:** the split files under `src/app/`
**Files to Modify:** `src/app.rs`, `src/team.rs`, `src/room_run.rs`, `README.md`, the PRD
**Reusability Notes:** adding a provider touches one new file and one line in a list
**Comments Plan:** none, moving code only

**Proof**
1- The same tests pass, and the university test gives the same result from the terminal and from Zwake Main
2- A fake provider is added in a test without editing `app.rs`

## 8. Where it can go wrong

**A, before the milestone**
1- The `task` merge breaks something. We merge file by file with tests each time, and the backup patch is there
2- Real Claude behaves differently with its tools off. Then it goes to level B with the ask hook it has now
3- Gemini fails its check. It stays level C, still useful for reading and drafts

**B, at the milestone**
1- Free agents are too weak for BTEC briefs. The 3 tries and one Foreman try show it fast, then we use Haiku for those jobs
2- PDFs that are only pictures have no text. The agent must say "could not read this file", never guess
3- Limits run out in the middle. The session saves, says when the limit resets, and go continues it

**C, after**
1- The new window eats too much RAM or feels slow. The half day test tells us before we build it, and `egui` is the backup
2- Zwake Main talks too much. Quiet hours, a daily limit, and bad teaches it
3- Two sessions want one file. Zwake Main sets the order, the second waits

## 9. Not in this plan

Phone app, Gmail, voice, remote control changes, a sandbox, cloud. The page and session files leave room for them. Say the word and they get their own plan

## 10. Questions for you

1- New window: local page inside a Rust window (my pick), or fully native
2- Gemini: ok that it only reads and talks until it passes the check
3- University: ok with Software Development Lifecycle, Data Mining and Machine Learning, read only
4- Cheap agents for that test: Haiku only, or also free ones. Free needs your OmniRoute key set, or Ollama turned on
5- Junk folders `Devrustup` and `Devcargo`: ignore only (my pick), or may I delete them after checking nothing uses them
6- Old worktrees: may I remove the clean ones after phase 0, and show you the rest
7- Zwake Main: may it start work while you are away, or only suggest (my pick)
8- Version: continue from 0.3.0 (my pick), or go back to 0.2.x

Say go and I start with phase 0 and phase 1 only. You feel the difference on Enter first, then we continue
