# Azaro Terminal

A light terminal emulator.

## Goals

- Fast start and very low RAM use.
- Tabs and split panes.
- Good text rendering, including Arabic and right to left text.

## Status

v0.2: cmux style workspaces, split panes and notification rings, written from scratch in Rust. 1.2 MB exe, about 38 MB RAM with 4 panes

Build: `cargo build --release` (Rust 2024 edition). The exe lands in your cargo target folder, copy it to `dist/`

Run: `azaro-terminal` opens PowerShell on Windows, `azaro-terminal <program> [args]` runs something else in the first pane

## Keys

Ctrl+Shift stands in for cmux's Cmd

| Keys | What |
|---|---|
| Ctrl+Shift+N | new workspace |
| Ctrl+Shift+1 to 8, 9 | jump to workspace, 9 is the last |
| Ctrl+Shift+[ and ] | previous and next workspace |
| Ctrl+Shift+R | rename workspace (Enter keeps, Esc cancels) |
| Ctrl+Shift+Alt+W | close workspace |
| Ctrl+Shift+B | show or hide the sidebar |
| Ctrl+Shift+D | split right |
| Ctrl+Shift+Alt+D | split down |
| Ctrl+Shift+W | close pane |
| Ctrl+Alt+arrows | focus the pane in that direction |
| Ctrl+Shift+H J K L | move the divider left, down, up, right |
| Ctrl+Shift+U | jump to the newest unread notification |
| Ctrl+Shift+I | notification panel (click one to jump, Esc closes) |
| Ctrl+C, Ctrl+Shift+C | copy (Ctrl+C only when text is selected) |
| Ctrl+V, Ctrl+Shift+V, Shift+Insert | paste |
| right click | copy a selection, or paste |
| Ctrl+= Ctrl+- Ctrl+0 | zoom |
| Shift+PageUp and PageDown | scroll |

## Notifications

A pane you aren't looking at gets a yellow ring when its program sends OSC 9, 99 or 777, or rings the bell. Its workspace gets a yellow bar and the message in the sidebar, and the taskbar flashes if the window is in the background

For Claude Code, `"preferredNotifChannel": "iterm2"` in `~/.claude/settings.json` makes it send OSC 9 with its message when it waits for you. `"terminal_bell"` works too, the ring then shows the pane title

The sidebar shows each workspace's folder and git branch. The default PowerShell reports its folder after every command through a prompt hook passed at start, nothing is written to your profile

Not built yet: tabs inside a pane, find, an `azaro notify` command for hooks, session restore, listening ports, dragging dividers with the mouse, right to left text, mouse clicks sent to apps, Linux clipboard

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
