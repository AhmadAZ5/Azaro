# Real talk between AIs, hiring and fewer tokens

## Goal
The AIs talk to each other through a file you can read, one of them fronts the global chat, and Claude is called as little as possible

## Steps
1- `CONNECTION.md` in the project: signed messages ending in OVERR, only added to, joined and left lines, advice never orders, stops after 10 messages without you, kept out of git
2- global goes to the right hand only, `@name` picks someone, `@all` asks everyone, an AI brings another in with `@name` and the answer comes back
3- hiring asks with name, model, provider, job and reason, smallest team first
4- autopilot: a builder (Gemini when there is one) plans, builds and reports, a judge (Claude when there is one) reviews and scores on low effort, looking at the changed files. The judge repairs after the builder fails twice
5- fresh memory for each build, only team changes sent again
6- `/metrics` splits by provider and weighs cached reads

`/fullsecurity` keeps global as it was

## Files to Create
none, the connection file is written by `store.rs`

## Files to Modify
`app.rs`, `pipeline.rs`, `store.rs`, `team.rs`, `link.rs`, `claude.rs`, `metrics.rs`, `save.rs`, `setup.rs`, README, PRD

## Reusability Notes
Chat format, groups, autopilot and save points as they are, no new libraries

## Comments Plan
Only the why

## Research used
- [multi-agent research system](https://www.anthropic.com/engineering/multi-agent-research-system): agents cost many times a chat's tokens
- [Claude Code costs](https://code.claude.com/docs/en/costs.md): Sonnet for teammates, small teams, short focused prompts
- [prompt caching](https://platform.claude.com/docs/en/build-with-claude/prompt-caching): cached reads are cheap, writes cost more than new input
