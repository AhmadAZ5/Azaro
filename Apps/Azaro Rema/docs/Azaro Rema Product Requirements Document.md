# Azaro Rema Product Requirements Document

## 1. Goal

One personal office table for Eng.Awni inside Azaro Zwake (`zwake main` and `/main`), fronted by Rema, a dedicated organizer and router who keeps her own context tiny, organizes dropped files into room folders, tracks tasks and reminders, and opens the right room when real work starts.

## 2. Phase 1 (inside Azaro Zwake)

1- Entry: `zwake main` or `/main` opens the faceless personal office desk inside Zwake without terminal character art; `/rema` opens or wakes the standalone desktop window.
2- Rema model and limits: exempt from Zwake's daily `/limiter`; automatically falls back Claude -> Gemini -> free OpenRouter model if unavailable.
3- Office table UI: month calendar with read-only Outlook and Google ICS feed events, 4-state task list (`[ ]`, `[/]`, `[x]`, `[-]`) with side notes, toggleable reminders panel, live focus timer, draggable panel borders, and rooms launcher.
4- Safe file dropping: dropping files or using `/drop` copies originals into `<workspace>/DropPoint/` without moving or deleting originals, handling name clashes and a 50 MB cap.
5- Strict reply directives: Rema edits tasks, reminders, rooms, and drops via validated single-line commands; malformed lines or secret patterns are ignored.

## 3. Credit

Thank you to the creator of Maeve's Academy for the layered character and wardrobe template inspiration. Any local game art stays private outside git and is not MIT.

## 4. Phase 2 (Standalone Desktop Window and Next)

1- Built: `Azaro Rema.exe` (`winit` + `tiny-skia` + `png` + `ttf-parser` + `global-hotkey`), a transparent always-on-top right-edge companion loading look `a` (`534x690` RGBA layers) with click-through background, single-instance `/rema` wake, system tray toggle, `rema-status.json` mood and walk-off/back animations, click or `Alt+R` chat box routed through `Azaro Zwake.exe --rema-ask`, multi-page wrapped replies, and right-click wardrobe card saving only outfit keys to `desk.json` (`Body: Bare` off by default).
2- Next: new art-backed emotions (one at a time) and eye color layers, two-way Outlook and Google Calendar sign-in, and direct routing into live running Zwake sessions.
