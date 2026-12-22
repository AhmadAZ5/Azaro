# Azaro Zwake Main

The window of Azaro Zwake: you talk to Zwake in the middle, and every session it runs is a card in Operations

## What it does

1- Chat: write what you want done, any length. Your message shows at once, messages sent while it answers wait their turn, Stop ends the answer

2- Plans and permissions show as one line above the box, with yes and no. Nothing starts without your yes

3- Operations: one card per session, what needs you first. Click a card for its details, stop, go, open or remove

4- Side panel: Today (calendar, plan, week), Tasks and reminders, Study with the focus timer, Projects, DropPoint, Settings (colours, calendar links, keys)

5- Drop files anywhere to save them in DropPoint and send them with your next message. A dropped folder becomes a project

6- Closing the window lets running work finish. Opening it again brings the same window back. "Stop all work and quit" is in Settings

## How it is built

| Part | Where |
|---|---|
| Window, one instance, heartbeat, closing | `src/main.rs` |
| Commands the page may send, data it gets | `src/page.rs` |
| Chat turns, jobs, lists, files | `src/state.rs` |
| Session status files | `src/board.rs` |
| The page itself, put inside the exe | `ui/` |

The window is `wry` (MIT or Apache 2.0) and `tao` (Apache 2.0) on the WebView2 that comes with Windows 11. The page has no framework and loads nothing from the internet. WebView2 keeps its files in `azaro-zwake-data/main/webview`

## Test it

`cargo test` runs everything without a model

`"Azaro Zwake Main.exe" --data <folder> --offline` opens the window on another data folder and never starts a model

`--data <folder> --self-check <file>` drives the real page and writes what the page and Rust both saw. The folder needs a project called Uni
