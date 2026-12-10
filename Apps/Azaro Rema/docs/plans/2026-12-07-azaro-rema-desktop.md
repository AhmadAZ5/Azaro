# Azaro Rema Desktop Window Plan

## Goal

Ship `Azaro Rema.exe`, a standalone, lightweight, transparent right-edge companion window (`azaro-rema`) launched or woken by `/rema` in Zwake, using existing layered Maeve-derived art for Version 1 while keeping Zwake `/main` as the faceless office desk.

## Step 1 (Hard stop before wiring)

1- Copy the 18 real Maeve RGBA PNG layers (`534x690`) from `Apps/Azaro Zwake/dist/azaro-zwake-data/main/maeve/` into `Apps/Azaro Rema/art/` (gitignored) and record the source in `Apps/Azaro Rema/art/README.md`.
2- Build 3 small-tweak variants from the real layers in `D:\Dev\rema-preview\variants\` (`a`, `b`, `c`) without overwriting the originals, keeping pixel size, palette depth, and thick ink outline style unchanged.
3- Generate `D:\Dev\rema-preview\variants-compare.png` showing the original and all 3 variants side by side on black and on white, outside git.
4- Stop and ask Eng.Awni to pick a look (`a`, `b`, or `c`). App wiring starts only after he picks, and the chosen look is recorded in `Apps/Azaro Rema/README.md`.

## Steps (After Eng.Awni picks a look)

1- Create the `azaro-rema` crate in `Apps/Azaro Rema/` with `build.rs` setting `NAME = "Azaro Rema"` and embedding the app icon (`brand/logo/apps/rema/azaro-rema.ico` or `brand/logo/app/azaro.ico` fallback per Rule 6, separate from character art). Keep Cargo target output on `D:`.
2- Implement the layered sprite compositor, wardrobe variant loader (using only existing layers in Version 1), and emotion/motion state machine: `calm`, `happy`, `talking`, `sleepy`, `giggle`, `worried` faces plus bounce, sway, tilt, squash, and a paper-doll bounce-and-sway walk off/on screen. New emotions requiring new art stay a later Phase 2b job, one emotion at a time.
3- Build the transparent, always-on-top borderless window on the right side of the active monitor using the same toolkit as Azaro Voice and Azaro Reader (`winit`, `softbuffer`, `png`, `tiny-skia`, `ttf-parser`, `global-hotkey`, `windows-sys`) with DPI awareness, multi-monitor work-area anchoring, click-through outside the sprite/bubble/input box, and safe fallback if the hotkey is already owned by another app.
4- Wire single-instance IPC (named pipe / instance lock under `azaro-zwake-data/main/`) so `/rema` wakes the running `Azaro Rema.exe` instead of starting a second copy, and remove Rema's face from Zwake `/main` so `/main` stays the faceless desk.
5- Wire the status file (`azaro-zwake-data/main/rema-status.json` with `event`, `source`, `message`, `updated_at`) written by Zwake on turn completion/failure and read by Rema: `done` -> happy/clap bounce with sparkles, `failed` -> worried, `idle` -> sleepy after idle timeout, `away` -> walk off screen after away timeout and walk back on input.
6- Wire Rema chat input popup (click or hotkey) and speech bubble (with wrapped text limits) to Zwake's existing router/limiter (`limits.rs` and `limiter.rs` Claude-to-Gemini fallback) without adding a second router.
7- Add unit tests for event-to-mood/move mapping (`done`, `failed`, `idle`, `away`), idle and away timing, and speech bubble text limits. Update `Apps/Azaro Rema/README.md` (recording the chosen look) and `Apps/Azaro Rema/docs/Azaro Rema Product Requirements Document.md` in black and white with no em dashes.

## Files to Create

1- `Apps/Azaro Rema/Cargo.toml`
2- `Apps/Azaro Rema/build.rs`
3- `Apps/Azaro Rema/src/main.rs`
4- `Apps/Azaro Rema/src/sprite.rs`
5- `Apps/Azaro Rema/src/mood.rs`
6- `Apps/Azaro Rema/src/status.rs`
7- `Apps/Azaro Rema/src/bubble.rs`
8- `Apps/Azaro Rema/src/win.rs`
9- `D:\Dev\rema-preview\make-variants.py` (scratch, outside git)

## Files to Modify

1- `Apps/Azaro Rema/art/README.md`
2- `Apps/Azaro Rema/README.md`
3- `Apps/Azaro Rema/docs/Azaro Rema Product Requirements Document.md`
4- `Apps/Azaro Zwake/src/app.rs`, `Apps/Azaro Zwake/src/hq.rs`, `Apps/Azaro Zwake/src/complete.rs`, `Apps/Azaro Zwake/src/rema.rs` (remove `/main` face, add `/rema` launcher/wake, emit `rema-status.json`, reuse `limits.rs` / `limiter.rs`)
5- `STATUS.md`

## Reusability Notes

1- Reuse `winit`, `softbuffer`, `tiny-skia`, `ttf-parser`, `global-hotkey`, `png`, and `windows-sys` patterns from `Azaro Voice` and `Azaro Reader`; add no new crate beyond what the Azaro workspace already uses.
2- Reuse `Azaro Zwake/src/limits.rs` and `Azaro Zwake/src/limiter.rs` for Claude-to-Gemini fallback rather than writing a second router.
3- Reuse `Azaro Voice/build.rs` structure for `NAME` and Windows `.ico` embedding.
4- Team: Sara/Mika on default model for Rust code and wiring; Gemini only for future new-art emotion jobs.

## Comments Plan

Comment only the non-obvious why (Win32 layered transparency hit-testing, DPI work-area bounds, single-instance wake, and event timing).
