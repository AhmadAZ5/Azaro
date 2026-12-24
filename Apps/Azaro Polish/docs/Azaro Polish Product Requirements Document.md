# Azaro Polish Product Requirements Document

## Goal

Give writers a fast, offline tool to clean up stiff or repetitive text and check for AI-like writing patterns without uploading documents or running heavy models.

## v0.1 scope

1- Supported inputs: plain UTF-8 `.txt` and `.md` files up to 50 MB. Binary files, non-UTF-8 files, and oversized files are rejected with a plain error.
2- Safe file-in, file-out rewriting: never overwrite the source file. Always write to a new `name.polished.ext` file beside the input (or `name.polished` when there is no extension), or to an explicit `--out` path that differs from the input.
3- Offline rule-based rewrite engine: removes common AI filler openings and wordy cliches, adds natural contractions, breaks up overly uniform compound sentences, normalizes em dashes, and preserves Markdown code blocks, inline code, links, and list prefixes.
4- Offline AI-likeness checker: runs with zero network calls and zero model downloads using local heuristics only:
   a- AI cliche and filler phrase density
   b- Sentence-length variance (burstiness proxy)
   c- Phrase and opener repetition (perplexity/predictability proxy)
   d- Contraction scarcity and formal transition density
5- Plain estimate warning: every check report states plainly that the score is a local heuristic estimate, not proof.

## v0.2 engine updates (current)

1- GPTHero MIT AI-associated vocabulary (`src/vocab.rs`, full MIT license and source note in `NOTICE`): 154 words and hyphenated terms weighted by document-frequency ratio. Matches that overlap an `AI_PHRASES` span (for example `robust`, or `crucial` inside `plays a crucial role`) are skipped so nothing is counted twice.
2- Parameterized `Weights` struct (`cliche`, `burstiness`, `repetition`, `formality`, `vocab`) normalized to sum to 1.0, defaulting to fixed non-zero weights including `vocab: 0.12`. Because `src/llm.rs` scores retries through `check_text`, the updated score also shifts `--ai` retry selection even though `src/llm.rs` did not change.
3- Sentence-level flags with plain reasons (AI phrases, non-overlapping AI-favored words, non-overlapping formal transitions, repeated openers, and uncontracted phrasing), printed in `check` output for reuse by the future Detect and Humanise tabs.
4- Offline seeded weight tuner (`src/evolve.rs`, CLI `evolve <eval-file> [--seed N] [--generations N]`): fixed-seed xorshift64 RNG, deterministic stratified train/held-out split, MAE selection on train only, single held-out check with ties rejected. Prints proposed weights only and never modifies defaults or input files. Without a real held-out eval set, small local samples are not calibration.
5- One-line `NEWS` constant in `src/lib.rs`, printed by `--version` and `--help`.

## Remaining work (from dropoff 2026-12-20)

1- Hand-place the 16, 20, 24 and 30 px icon grids (currently sampled from the 32 px master), restore the sparkle on the black-on-white twin, and rebuild the logo pack.
2- Build the offline desktop window app with three tabs:
   a- Detect: drop a `.docx` up to 30,000 words, split pages and label each AI, Mixed or Human with a plain reason and sentence highlights.
   b- Humanise: rewrite only the AI parts, then offer a Detect AI % button to re-check.
   c- Scans: before and after of every job, saved inside the Azaro Polish app folder next to the exe.
   d- Download opens a Save As dialog defaulting to `name_polished.docx`.
3- Add the Polish row to `brand/logo/README.md` (and commit brand work only when asked).
4- Build a real held-out eval set (ask Eng.Awni before using any outside texts) before changing default checker weights or fine-tuning a local model.

## Planned next

1- Done: `.docx` in and out, `.pdf` in with `.docx` out.
2- Done (foundation): GPTHero MIT vocab list, sentence flags, and offline seeded `evolve` command. Real calibration awaits an approved eval set.
3- Done: LLM rewrite pass as an explicit opt-in (`--ai local` Ollama, `--ai cloud` Claude CLI), with a drift guard and checker-scored retries. The rule pass stays the zero-RAM default.

## Files

| File | Job |
|---|---|
| `src/lib.rs` | Module exports, `NEWS` note, and Azaro Reader PDF parser includes |
| `src/main.rs` | CLI commands (`polish`, `check`, `evolve`, or bare file path) and plain output |
| `src/io.rs` | 50 MB size cap, UTF-8 and binary validation, non-overwriting output path |
| `src/rewrite.rs` | Rule-based humanizer preserving Markdown structure |
| `src/check.rs` | Parameterized offline heuristic scorer, vocab overlap filter, sentence flags, disclaimer |
| `src/vocab.rs` | Static GPTHero MIT AI-associated vocabulary table (see `NOTICE`) |
| `src/evolve.rs` | Seeded natural selection weight tuner (prints only, strict held-out gate) |
| `NOTICE` | Full MIT license text and source note for GPTHero `ai_vocab.json` |
| `build.rs` | Embeds `brand/logo/apps/polish/azaro-polish.ico` and `Azaro Polish` exe metadata |
