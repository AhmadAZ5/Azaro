# Foreman Forest

Version 0.2.0. Summary of what Zwake is, what was asked, what was planned and where it stands.

## What Zwake is

Zwake is Eng.Awni's multi AI chat app in the Azaro family. Rust, light on RAM, Windows and Linux.

1- Eng.Awni talks to Z, the right hand, in a group chat. Z plans and asks only when needed.
2- For a big job Z proposes the smallest team (Sara, Zaid, Omar) and their models.
3- Pipeline: Plan, go, Review plus rubric, Build, Test (Zwake runs the tests itself), Repair up to 3 times, Report.
4- Each worker gets its own git worktree so edits stay separate.
5- Rules live in ZWAKE.md and Rules, and every agent reads them.
6- Zwake Main is the second exe, the room of operations. It watches sessions and never works.
7- Zwake is a pipeline that works with any agent. Each provider (Claude, Gemini) is only a plug.

## What was asked

1- Zwake works with any agent: paid, free, local, or one he trained. A new provider is a plug, not a rewrite.
2- Sessions run in parallel. Each has a Foreman with sub agents. Zwake Main only watches, with two tabs: Chat and Operations.
3- Rules are doors enforced in code. The agent runs with its own asking off and Zwake is the only gate.
4- Everything he says lives in ZWAKE.md and every agent reads it every session. Plans follow his plan format.

## What was found

The online check for open source tools that already do this was planned but no result has been shown. Findings from our own code:

1- Rules were sent only in the first message and cut at 6,000 characters, so they were ignored or lost.
2- Zwake had a single turn slot, so it ran one agent at a time.
3- Zwake Main had no Operations tab and no status files.

## What was understood

Zwake should multiply productivity: parallel work, rules reaching every agent on every turn, and blocked actions blocked in code, not by asking nicely.

## Final plan

1- Shrink ZWAKE.md to a core of about 25 lines, sent as system instructions on every turn. Long details go in the first message.
2- Raise the limit so nothing is cut.
3- One neutral plug that providers implement.
4- Replace the single turn slot with a set of turns, each in its own worktree.
5- Doors: action gate, reply checks, phase tracker, counters for 3 tries and 10 pings.
6- Registry of status files and a Foreman role.
7- Two tabs in Zwake Main.

## Chunks

Phase 1, in order:

- Chunk 0, Plug (Z): one agent adapter. Files: src/agent.rs, claude.rs, gemini.rs, call sites.
- Chunk C, Parallel turns (Z): a set of turns, each in its own worktree. Files: app.rs, room_run.rs, worktree.rs.

Phase 2, at the same time:

- Chunk A, Rules delivery (Sara): core versus full split, raised limit, system instructions every turn, both ZWAKE.md copies.
- Chunk B, Doors (Omar): action gate, reply checks, phase tracker, 3 tries and 10 pings counters. Files: src/doors.rs, guard.rs, hq.rs.
- Chunk D, Registry and Foreman (Z): status files, Foreman role, sub agent life, cost, stop and go control files.
- Chunk E, Zwake Main tabs (Zaid): Chat tab and Operations tab with cards, built to a fixed status file format.

Phase 3: Omar runs the full tests and checks every rubric item.

Status file format: folder, foreman, task, state, cost, last_ping, needs_you.

## Team

- Z, lead, claude-sonnet-5-5: Chunks 0, C, D and the review of the doors.
- Sara, gemini-helium-high: rules delivery.
- Zaid, sonnet: Zwake Main tabs.
- Omar, haiku: doors and tests, mostly mechanical work.

## Tests that prove it (rubric)

1- A fake agent plugs in with no code changes elsewhere.
2- Two agents work at once in separate worktrees.
3- Every ZWAKE.md rule reaches the agent on every turn and nothing is cut.
4- A blocked action never runs and a bad reply is bounced.
5- Two Foremen show as cards, and a stopped Zwake Main leads to a dropoff after 10 pings.
6- Full test run passes, with the version bump, new what's new line, rebuilt exe and copy in dist.

## Scenarios

- Can Zwake stand in front of an agent's actions? A) Yes, through a hook. B) No hook, so the agent gets only the tools Zwake hands it. C) Neither, so the agent only reads and talks.
- Two agents hit the same file. A) The Foreman splits the job. B) Separate worktrees merge clean. C) A conflict goes to the Foreman, then Zwake Main, then Eng.Awni.
- Zwake Main is gone. A) It returns before 10 pings. B) It does not, and the Foreman writes a dropoff and stops. C) The Foreman is dead too and the card turns red.
- Research finds an open source tool. A) Strong match, copy the design and credit it. B) Only ideas fit. C) Nothing fits.

These were not answered directly, so the first option of each is assumed.

## Where it stands

1- 179 tests passed, 0 failed, 6 ignored. Both apps built and copied to dist.
2- Review failed on two items: both apps are at 0.3.0 instead of 0.2.0, and the what's new line leaves out the plug, doors and Foremen.
3- Live autopilot still uses the old single turn slot beside the new parallel entry points. The parallel path needs a live end to end check.

## Expected benefit

1- Any agent can be added without touching the rest of Zwake.
2- Several agents work at once instead of one after another.
3- Rules arrive whole on every turn.
4- Risky actions are stopped by code and badly formed plans are bounced before they reach him.
5- Every session is a card in one place and he is pulled in only when needed.

## Questions asked of Eng.Awni

1- The four scenarios above, unanswered.
2- How to get the Zwake Main tests running: answered a, then go, then b, then "b but use claude code opus".
3- Whether to keep 0.3.0 or return to 0.2.0: he had already said 0.2.0.
