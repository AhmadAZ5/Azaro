# Azaro Files

A light GUI file explorer for Windows and Linux, built from scratch.

## Goals

- Fast folder browsing, thumbnails and filename search.
- Low RAM use, with virtualized views and bounded caches.
- Direct handoff from Azaro Terminal (`--select` a file or open the active folder) and smart opening into Azaro Reader, Azaro Code and Azaro Photos.

## Status

v0.1: Core GUI and browsing built in Rust (`winit` + `softbuffer` + `tiny-skia` + `ttf-parser`). Includes sidebar pins, drives, lazy folder tree, breadcrumbs, editable path bar, live filter, column sorting, single-instance `--select` IPC, and smart opening into Azaro Reader / Azaro Code / OS defaults. See [Azaro Files Product Requirements Document](docs/Azaro%20Files%20Product%20Requirements%20Document.md) for the full v1 plan.

Build: `cargo build --release` (Rust 2024 edition). Copy `azaro-files.exe` to `dist/Azaro Files.exe`.

Run: `Azaro Files.exe [folder]` or `Azaro Files.exe --select <file>`.

## Principles

- Built from scratch, with small dependencies only for low level parts.
- Light on RAM and battery.
- Works on Windows and Linux.

## Free and open source

Released under the [MIT License](../../LICENSE).

## Help me improve it

Everyone is welcome to help with bugs, ideas, docs and code. See [CONTRIBUTING](../../CONTRIBUTING.md).

Part of [Azaro](../../README.md).
