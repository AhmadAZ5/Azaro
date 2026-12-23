# Arabic, proof card, night shift

Approved by Eng.Awni on 23 Dec 2026, built in this order

## Goal
1. Azaro Voice hears Jordanian Arabic better
2. Every finished job proves what it did
3. Jobs run overnight and end in one morning brief

## Steps
1. Voice 0.2.0: large-v3-q5_0 model, beam search, auto limited to Arabic or English, Jordanian prompt
2. Proof card: save point before the job, then asked, changed files, PASS / FAIL / NOT CHECKED, screenshots, Undo
3. Night shift: `/night` queue, one job at a time, waits for limits, keeps the laptop awake while plugged in, risky steps wait for a yes, morning brief

## Files to create
1. `main/src/proof.rs`
2. `main/src/night.rs`

## Files to modify
1. `Azaro Voice/src/stt.rs`
2. `src/room_run.rs`, `main/src/state.rs`, `main/src/page.rs`, `main/src/commands.rs`, `main/ui/app.js`, `main/ui/app.css`

## Reusability notes
The proof is one struct filled by the room run, so any new kind of job gets the same card by filling it. The night queue only calls the normal job start, so it has no run path of its own

## Comments plan
1. Why auto language is limited to two
2. Why the save point is taken before the team starts
3. Why night jobs never answer a risky gate
