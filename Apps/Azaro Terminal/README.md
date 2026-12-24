# Azaro Terminal

A light terminal emulator.

## Goals

- Fast start and very low RAM use.
- Tabs and split panes.
- Good text rendering, including Arabic and right to left text.

## Status

v0.5: cmux style workspaces, split panes and notification rings, buttons, agent status, PC stats, sound and settings, written from scratch in Rust. 1.3 MB exe, about 31 MB RAM with 4 panes

Build: `cargo build --release` (Rust 2024 edition). The exe lands in your cargo target folder, copy it to `dist/`

Run: `azaro-terminal` opens PowerShell on Windows, `azaro-terminal <program> [args]` runs something else in the first pane

## Windows

Every window belongs to one running app. Opening Azaro Terminal again (or `Win+R`, `azt` when the App Paths key is set) adds a window in the folder you launched from. Drag a workspace from the sidebar onto another window to move it there, or outside to give it its own window, what runs in it keeps running

## Script mode

`Azaro Terminal.exe --script <steps file> <out folder> <program> [args]` runs one program in a hidden window, follows the steps and closes. Your settings and clipboard are not touched. Each step is a line: `timeout <seconds>`, `wait <text>`, `type <text>`, `key enter|esc|tab|backspace|up|down|left|right|pageup|pagedown`, `click <column> <row>` or `click <text>`, `shot <name>`. A shot saves `<name>.png` and `<name>.txt`. At the end `result.txt` says `pass` or `fail: why`, and the exit code is 0 only on a pass. Azaro Zwake uses it for its final check

## Keys

Ctrl+Shift stands in for cmux's Cmd

| Keys | What |
|---|---|
| Ctrl+Shift+N | new workspace |
| Ctrl+Shift+1 to 8, 9 | jump to workspace, 9 is the last |
| Ctrl+Shift+[ and ] | previous and next workspace |
| Ctrl+Shift+R | rename workspace (Enter keeps, Esc cancels) |
| Ctrl+Shift+Alt+W | close workspace |
| Ctrl+Shift+B | show or hide the sidebar (or the sidebar button at its top left, and in the top left pane while hidden) |
| Ctrl+Shift+, | settings |
| Ctrl+Shift+D | split right |
| Ctrl+Shift+Alt+D | split down |
| Ctrl+Shift+W | close pane |
| Ctrl+Alt+arrows | focus the pane in that direction |
| Ctrl+Shift+H J K L | move the divider left, down, up, right |
| Ctrl+Shift+U | jump to the newest unread notification |
| Ctrl+Shift+I | notification panel (click one to jump, Esc closes) |
| Ctrl+Shift+S | show or hide PC stats |
| Ctrl+C, Ctrl+Shift+C | copy (Ctrl+C only when text is selected; strips trailing spaces, big screen gaps and broken line wraps while keeping code indentation) |
| Ctrl+V, Ctrl+Shift+V, Shift+Insert | paste (trims stray leading and trailing blank lines) |
| right click | copy a selection, or paste |
| left click | goes to the app when it asks for the mouse (Zwake does), Shift + drag selects, Shift + click extends selection; dragging past the top or bottom edge or scrolling with the wheel while dragging extends selection across scrollback |
| Ctrl+= Ctrl+- Ctrl+0 | zoom |
| Shift+PageUp and PageDown | scroll |

## Buttons

Each pane has a header with its status dot, title, the RAM of its programs (a Claude session plus its MCP servers, read every 5 seconds while the window shows) and buttons to split right, split down and close. The sidebar has `+ New workspace` at the top, a close button on the active workspace and `Notifications` at the bottom

## PC stats

The bottom of the sidebar shows CPU, GPU and RAM as rings, and a pie of where the RAM goes: Azaro itself, the shells and agents in its panes, other apps and free. GPU is the busiest GPU's 3D engine from Windows' own counters, like Task Manager, so no vendor tool runs. It reads every 2 seconds only while the section is open and the window shows, and hiding it closes the counters

## Agent status

Every pane gets a status dot, and each workspace in the sidebar shows its most urgent one. It works for any agent, not only Claude

| Dot | Means |
|---|---|
| aqua | working: printed something in the last 2 seconds |
| yellow | needs you: sent a notification you haven't seen |
| green | done: worked for 3 seconds or more, then went quiet while you looked elsewhere |
| grey | idle |

Only panes that change get drawn again, at most 60 times a second, and panes in hidden workspaces aren't drawn at all, so 4 busy agents don't slow the window down

## Rings and sound

A yellow ring means a pane needs you (it sent a notification or rang the bell). A green ring means an agent worked for 3 seconds or more and then went quiet while you looked elsewhere, which is how Claude finishing or stopping to ask shows up with no setup. Rings clear when you click or focus the pane. Each ring also plays the Windows notification sound, at most once every 2 seconds

## Settings

Sound, green rings, PC stats, the sidebar, Arabic right to left and the colour theme (`Azaro`, `Midnight`, `Paper`, `Amber`) can be set in Settings. Toggles and `theme = ...` are saved in `azaro-terminal-data/settings.txt` next to the exe, never in a profile folder on C. Colours themselves live in the editable `azaro-terminal-data/colors.txt` (`key = #RRGGBB` overrides for UI chrome, cursor, accent and all 16 ANSI colours); click `Edit colors.txt` to open it and `Reload colors` to apply changes live. If `colors.txt` has bad syntax or invalid hex codes, Azaro Terminal falls back cleanly to the selected theme defaults.

## Notifications

A pane you aren't looking at gets a yellow ring when its program sends OSC 9, 99 or 777, or rings the bell. Its workspace gets a yellow bar and the message in the sidebar, and the taskbar flashes if the window is in the background

For Claude Code, `"preferredNotifChannel": "iterm2"` in `~/.claude/settings.json` makes it send OSC 9 with its message when it waits for you. `"terminal_bell"` works too, the ring then shows the pane title

The sidebar shows each workspace's folder and git branch. The default PowerShell reports its folder after every command through a prompt hook passed at start, nothing is written to your profile

Not built yet: tabs inside a pane, find, an `azaro notify` command for hooks, session restore, listening ports, dragging dividers with the mouse, right to left text, mouse drag sent to apps, Linux clipboard

## How it's made

1- `alacritty_terminal` reads the shell output and keeps the screen and scrollback, and starts the shell through Windows ConPTY
2- `winit` opens the window and `softbuffer` puts our pixels on it
3- `ttf-parser` and `tiny-skia` draw each letter once, then reuse it from a cache
4- it only redraws when a pane in the shown workspace prints something, so hidden workspaces and idle panes cost no drawing
5- `layout.rs` is the split tree, `osc.rs` reads notifications before the engine (it drops OSC 9, 99 and 777), `pane.rs` is one terminal, `draw.rs` draws it all

## Principles

- Built from scratch, with small dependencies only for low level parts.
- Light on RAM and battery.
- Works on Windows and Linux.

## Free and open source

Released under the [MIT License](../../LICENSE).

## Help me improve it

Everyone is welcome to help with bugs, ideas, docs and code. See [CONTRIBUTING](../../CONTRIBUTING.md).

Part of [Azaro](../../README.md).
