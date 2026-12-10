# Azaro Rema

Personal office desk and AI organizer inside Azaro Zwake, built to replace web chat clutter with one lean router for your rooms, tasks, calendar, and files.

## Status

Phase 1 runs inside [Azaro Zwake](../Azaro%20Zwake) via `zwake main` or `/main` as the faceless personal office desk (rooms, tasks, reminders, focus timer, calendar, and `DropPoint`). Phase 2 (`Azaro Rema.exe`, opened or woken by `/rema`) runs as a standalone lightweight transparent desktop companion on the right edge of your screen, loading look `a` from `art/variants/a/` (recorded 8 Dec 2026) with click-through background, click-to-talk, `Alt+R`, multi-page spoken replies, a system tray toggle, `rema-status.json` reactions, and a right-click wardrobe card. [PRD](docs/Azaro%20Rema%20Product%20Requirements%20Document.md)

## What it holds

1- Room map: where each project or semester folder lives on your PC and one line on its state.
2- Desk tools: collapsible reminders, 4-state task list (`empty`, `half`, `done`, `removed`) with side notes, focus timer, and read-only Outlook/Google calendar view inside `/main`.
3- Wardrobe and art: right-clicking Rema on the desktop opens and closes a compact wardrobe card for Body (`Clothed`, `Bare` off by default), Hair Style, Hair Color, Outfit, and Hat (`coat: trench`), saving only those fields to `desk.json` so tasks, reminders, rooms, and calendar data stay untouched. Look `a` is stored locally in `art/variants/a/` (with base layers in `art/` and optional layers in `azaro-zwake-data/main/maeve/`, all kept outside git; see [art placeholder](art/README.md)).
4- `DropPoint/`: where dropped files are copied safely before Rema files them into the right room.
5- Private data (calendar feed links, tasks, reminders, private Maeve art) stays in `azaro-zwake-data/main/` outside git.

## Credit and license

Thank you to the creator of Maeve's Academy for the layered character and wardrobe template inspiration. Any local Maeve game art kept in `azaro-zwake-data/main/maeve/` is private and not MIT; it is never committed or shipped in Azaro releases.

Original Azaro code and fallback assets are released under the [MIT License](../../LICENSE). Part of [Azaro](../../README.md).
