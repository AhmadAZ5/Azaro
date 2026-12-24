# Dropoff

## 25 Dec 2026, Zwake on the phone

Done
1- Phone app (`android/`, built by `android/build.ps1` with no Gradle) that shows two tabs, Zwake (port 7750) and Code (port 7730), works over Tailscale and updates itself from the PC
2- Files both ways: `+`, Photo and File on the phone, `D:\AZ\Zwake Inbox\To phone` or `/send <file>` on the PC, downloads keep their name and type
3- New phone screen with big buttons, and the pairing link now survives restarts (`/remote` is remembered)
4- Zwake window: `Phone` page (link on/off, pairing link, messages both ways, files) and a `Resume my work` button
5- Versions: Zwake `0.23.1`, Code `0.8.1`, APK `0.8.1`, all in `dist`
6- PC set to never sleep on charger, lid does nothing. Tailscale installed, firewall rules added for Tailscale devices only
7- Brought in `19b2e12` (0.21.1 / 0.4.12) before building on top

State
1- The signing key is `D:\Dev\keys\zwake.jks`, keep it or updates stop installing
2- Two older firewall rules still let `Azaro Zwake.exe` in from any address, the app itself refuses non Tailscale on the phone link
3- Not tried on the phone: the new tabs, `PC` messages, the txt download fix, auto update. `Resume my work` not run with a real model
4- No startup shortcut, after a reboot open Zwake myself

Next
1- Try the phone list above and send screenshots of anything off
2- Maybe: notifications when the app is closed, deleting the two old firewall rules

## 24 Dec 2026, merged foreman-forest into azaro-pdf-v0.2

Done
1- Reviewed `457472a..66ea2d6` across all 20 changed files under `Apps/Azaro Zwake/` (`guard.rs`, `app.rs`, `room_run.rs`, `final_check.rs`, `hq.rs`, `main/src/*`, `main/ui/*`, `README.md`, `docs/Missing features.md`, Cargo files): no secrets, no new dependencies, and no security holes found
2- Found `zwake/foreman-forest` was already clean, committed, and pushed to `origin/zwake/foreman-forest` at `66ea2d6` (Code `0.4.11` and window app `0.21.0`, ahead of `azaro-pdf-v0.2` at `457472a`), contrary to the older note below calling it uncommitted
3- Fast-forwarded local `azaro-pdf-v0.2` to `66ea2d6` (`git merge --ff-only zwake/foreman-forest`), bringing in `31d9621`, `cf10db3`, and `66ea2d6` with no hand edits to source, no version bump, and no rebuild
4- Recorded `0.21.0` (`66ea2d6`): side pages open as modal pop ups with a scrim and inert background, Zwake has its own embedded `ping.wav` chime, and Settings has Check for updates (local exe timestamp check, no network call)
5- Ran `cargo test` for both apps on D drive paths: Code app (`0.4.11`) `211 passed; 0 failed; 7 ignored`, window app (`0.21.0`) `40 passed; 0 failed; 0 ignored`
6- Checked the `/setup studying` confirm card note: `setup_list` lists only folders that do not exist yet, and the live check seeded `material/biology-notes.txt` before running `/setup studying`, so no code change was needed

State
1- Local `azaro-pdf-v0.2` is at `66ea2d6` and was not pushed; `zwake/foreman-forest` is already on `origin/zwake/foreman-forest`; `main` is untouched at `28611d8`
2- This `dropoff.md` edit stays uncommitted; other uncommitted work (`Apps/Azaro Polish/`, `Apps/Azaro Research/`, and the outer `dropoff.md`) was not touched
3- Not tried: the 7 ignored live tests, the window app `selfcheck.js` live run (pop ups, ping sound, and update check), browser rendering of the generated study HTML page, and rebuilding or binary-comparing the `dist/` exes (their timestamps match `cf10db3` and `66ea2d6`)

Next
1- Decide whether to push `azaro-pdf-v0.2` or open a PR to `main`
2- Optionally run the window app self-check to try the pop ups, ping, and update check live

## 24 Dec 2026

Done
1- Audited the saved work: foreman-forest worktree held uncommitted v0.4.10 changes (`Cargo.toml`, `Cargo.lock`, `main/Cargo.lock`, `docs/Missing features.md`, `src/app.rs`, `src/final_check.rs`, `src/guard.rs`, `src/hq.rs`, `src/room_run.rs`); main checkout stayed on `azaro-pdf-v0.2` (v0.4.9, window app v0.20.2); `.zwake/work/live-study-check` held an earlier direct Terminal run
2- Brought the v0.20.2 floating `/` menu CSS from `main/ui/app.css` into the worktree while keeping the worktree's `main/Cargo.lock` base
3- Finished and proved `/setup studying` and `/study` through `final_check::run` with a real agent, `SEED: material/biology-notes.txt`, four screenshots, generated `.md`/`.html` study page, `result.txt` = `pass`, and `verdict.txt` = `Pass(...)` (`open skipped during check`, no window opened) under `.zwake/work/live-final-check`
4- Tightened permission handling in `src/guard.rs`, `src/app.rs`, `src/room_run.rs`, and `main/src/limits.rs`: quote-aware word splitting, MSYS `/d/...` and `$env:` safe-env handling, joined short flag and quoted flag checks (`sort -uo`, `tree -ao`, `rg "--pre=..."`, `git grep "-O"`), PowerShell subexpression/script-block blocking, extra C drive installs/writes, after-go in-room edits (builder only in rooms) bypassing the paid judge under `/allow`, and window app kept to `risky` and `loosens` only so normal local commands (`git commit`, `mkdir D:\x`, `python x.py`) do not prompt
5- Documented the permission prompt rules in `README.md`, bumped versions to `0.4.11` and `0.20.3` with updated `NEWS`, rebuilt both release exes on D, and copied both to `dist`

State
1- All edits are uncommitted in `D:\AZ\Azaro\.zwake\worktrees\foreman-forest\Apps\Azaro Zwake`
2- `dist/Azaro Zwake Code.old.exe` (0.4.9) and `dist/Azaro Zwake.old.exe` remain untouched; locked v0.20.2 was moved to `dist/old/Azaro Zwake.0.20.2.exe`
3- Study HTML page was checked as source by the judge, not rendered in a browser; `/setup studying` confirm card does not list creating `material/`

Next
1- Review and decide whether to commit/merge the foreman-forest worktree changes

## 2026-12-21, stopped by Eng.Awni

Done
1- Per-session metrics in src/metrics.rs: every line has chat, session and time, and /new, opening a chat and switching chats start a session
2- Filter picks and autopilot steps are logged in app.rs (chat path) and room_run.rs (room path)
3- /metrics page has a compare table and a per-session timeline
4- Version 0.1.6, new what's new line in src/hq.rs, release exe copied to dist
5- All 161 tests pass

State
1- Not committed, not pushed
2- dist has the new exe, and the old one is dist/Azaro Zwake.old.exe, safe to delete
3- src/hq.rs had a PowerShell encoding accident, it was fixed back to plain UTF-8, check its diff before commit
4- Desk fix was already in the code, nothing changed there
5- The /metrics page was not opened by hand yet

Next
1- Run the app, open /metrics and check the timeline and compare table look right
2- Then decide on commit
