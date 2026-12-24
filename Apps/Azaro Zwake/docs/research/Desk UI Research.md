# Desk UI Research

Design notes for the Zwake Main window (code in `Apps/Azaro Zwake/main`). The notes come from the public design of each app, not from copying any of them. Result: a quiet, box-free layout with five colour themes.

## What each app does well

**Claude (the app).** One centred conversation. Your message is a soft rounded bubble, the reply is plain text with no bubble. A large rounded message box at the bottom with a round send button that turns into a stop square while it works. A quiet left sidebar of plain text rows, no outlines. One warm accent (terracotta) on warm greys, never pure black. Empty screen: a mark and one large question.

**Notion.** Content is text on a page, structure comes from spacing and size, not from lines. Hover shows a soft fill, so rows look flat until you touch them. Sidebar rows are plain text with a small icon. Light and dark only, colour is used on tags, not on chrome.

**ClickUp.** Many views of the same tasks, switched by text tabs with an underline on the active one. Colour marks status and priority only. Strength to borrow: the view switch. Weakness to avoid: dense toolbars and many bordered buttons.

**Linear.** The calmest of the set. Dense rows with no borders, a status dot and a title, hover fill only. One accent colour. A theme setting offers light, dark and a few named themes. Strength to borrow: rows as plain text with a dot, one accent.

**Todoist.** A task is a round check circle and a line of text. Due date is small coloured text, not a chip. Sections are a bold title with a thin gap. Themes are a short named list (Todoist, Tomato, Moonstone and others), each one accent plus a background.

**Things 3.** Almost no chrome. Generous space, a check circle, soft headings. Today and Upcoming read like a printed page. Strength to borrow: space instead of boxes, and one soft selection fill.

## Rules taken from all six

1. No outlines. A shape exists only as a soft fill, and most things have no fill at all.
2. Hover shows a soft fill, rest shows plain text.
3. The active tab is the accent colour with a short underline, inactive tabs are muted text.
4. One accent colour per theme. Green stays only for done, red only for danger.
5. Actions that are not primary are accent coloured text ("+ Task"), not buttons.
6. Space and type size separate sections, not lines or cards.
7. Replies are plain text, only your own message gets a bubble.

## Colour themes

Stored by name. Each theme is three colours, the rest of the palette is worked out from them in `src/theme.rs` (`Theme::palette`): surfaces and borders are the background mixed toward the text, muted and dim text are the text mixed toward the background, the selection fill is the background mixed toward the accent, the button is the accent darkened, and the button label is white or near black, whichever reads better.

| Theme | Background | Text | Accent |
|---|---|---|---|
| Default (Terracotta Accent) | `#262624` | `#FAF9F5` | `#D97757` |
| Midnight | `#1A1A2E` | `#E0E0E0` | `#4CC9F0` |
| Paper | `#F8F4E3` | `#333333` | `#6B5B95` |
| Amber | `#2D2D2D` | `#FFFFFF` | `#FFB347` |
| Forest | `#1E293B` | `#E2E8F0` | `#34D399` |

Default matches Claude's dark look. Paper is the one light theme. The Zwake logo colours and the black intro do not change with the theme.

## Where the picker lives

- Zwake Main: Menu, then the More tab, then "Colour theme". Click a name, it applies at once.
- Zwake in the terminal: `/settings`, row 8 "colour theme" cycles through the same five.
- Both save `theme_name` in `options.json` in the data folder, so one choice covers both apps.
- An empty or unknown saved name uses the default theme. Tests: `theme::resolve` and `the_picked_theme_is_saved_and_a_bad_saved_name_falls_back_to_the_default`.

## Menu views (calendar, tasks, study, projects)

Built to the rules above: no frame around the panel or the content, tabs are text with an underline, rows have a hover fill only, the calendar days are plain numbers with a filled accent day when selected, check rows are a mark and text, the timer is plain text with a progress bar, and project rows have no card. Rendered frames of every view and every theme are in `frames/` next to this file, written by the test `menu_views_have_no_boxes_and_frames_are_saved_for_each_theme`. The same test fails if any outline colour appears in the drawer content.

## Code map

- `src/theme.rs`: themes, `Palette`, `resolve`. Written first, shared by both apps.
- `main/src/draw.rs`: reads colours through `pal()`, set once per frame from the saved theme.
- `main/src/state.rs`: `pick_theme` and loading the saved name.
- `src/options.rs`: the terminal settings row.
