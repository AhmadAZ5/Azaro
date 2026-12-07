# Autopilot, metrics and typing

## Goal
Zwake builds and checks on its own after one go, shows what it costs, and types like a normal editor

## Steps
1- typing: prompt history, undo, redo, select all, word keys
2- metrics: tokens, time, peak RAM, your messages, approvals, build results, `/metrics` draws them
3- autopilot (default): product questions, plan, go, review and rubric, build, Zwake runs the check, score, up to 3 repairs, report
4- `/fullsecurity` goes back to how Zwake worked before, again returns to autopilot
5- later: the same 3 small jobs in plain Claude Code and in Zwake, side by side

Risky commands ask in both modes

## Files to Create
`src/edit.rs`, `src/metrics.rs`, `src/ram.rs`, `src/pipeline.rs`

## Files to Modify
`src/app.rs`, `link.rs`, `claude.rs`, `gemini.rs`, `store.rs`, `options.rs`, `complete.rs`, `hq.rs`, `main.rs`, `README.md`, the PRD

## Reusability Notes
Turns, go, save points, the risky list and the page opener are reused, no new libraries

## Comments Plan
Only the why
