# Azaro Reader

A very light PDF and HTML reader and editor.

## Goals

- Under 50 MB of private RAM at all times, PDF and HTML alike; a file that would break it is refused with a clear message.
- Loads only the current page plus 3 pages before and 3 after.
- View tab for reading, highlight and drawing, plus an Editor tab for editing text.
- Opens and edits HTML files.
- Optional AI assistant panel with lazy embeddings and several LLM providers.

## Status

Version 0.2, early but usable on Windows: tabs, thumbnails, search, session restore, and edits (highlight, underline, strike out, ink, boxes, ellipses, sticky notes, typed text boxes) saved into the PDF so other readers show them. The engine draws vector graphics, TrueType and CFF text, system font stand-ins for fonts that are not embedded, and JPEG and Flate images. Black and white fax style scans (CCITT) are not supported yet.

HTML viewer: shows static HTML and SVG, SVG `transform` and `stroke-dasharray` included. The Zwake metrics page also gets its page styles: summary tiles, rounded cards, legend squares, bar tables, pie charts, and chart titles kept with their charts across page breaks. Other HTML files do not get `<style>` rules, so their layout stays plain and readable.

Shortcuts: Ctrl+O open, Ctrl+W close tab, Ctrl+Tab switch tab, Ctrl+F search (Enter or F3 next, Shift+Enter previous), Ctrl+G go to page, Ctrl+Z and Ctrl+Y undo and redo, Ctrl+S save edits, Ctrl+Shift+S save a copy, Ctrl+0, 1, 2 fit page, 100%, fit width, Esc back to the select tool.

PDF file icon (Windows): the exe carries a second icon, a page with lines, for the documents. After choosing Azaro Reader as the program for `.pdf` files, point Windows at it once:

```
reg add "HKCU\Software\Classes\Applications\Azaro Reader.exe\DefaultIcon" /ve /d "\"<path>\Azaro Reader.exe\",-2" /f
```

Deleting that `DefaultIcon` key brings the app icon back.

Text box: pick the T tool, click the page and type. Enter keeps it, Shift+Enter starts a new line, Ctrl+[ and Ctrl+] change the size, the colour button changes its colour. Drag it to move it, click it to edit it, until the file is saved. Latin letters only for now.

Note beside the page: Ctrl+Shift+N opens a lined notebook, Ctrl+Shift+B an empty page (the same keys close it). Type, draw, erase and undo. Each file has one notebook and one empty page, saved by themselves next to it as `<file name>.note`. The PDF is not changed.

Settings (open tabs) live in `azaro-reader-data` next to the exe.

Build: `cargo build --release`, copy `azaro-reader.exe` into `dist` as `Azaro Reader.exe`, then run it with a PDF or drop a PDF on the window. `azaro-reader --png file.pdf 1 out.png` renders one page without a window.

Linux: `cargo build --release`, then `linux/install.sh` puts `azaro-reader`, its icons and the app menu entry in `~/.local`. Open and save dialogs need `zenity`, without it drag and drop still works. Settings go to `~/.config/azaro-reader`.

## Principles

- Built from scratch, with small dependencies only for low level parts.
- Light on RAM and battery.
- Works on Windows and Linux.

## Test files

Sample PDFs and HTML files that break the reader are very useful. Only share files you are allowed to share, never private documents.

## Free and open source

Released under the [MIT License](../../LICENSE).

## Help me improve it

Everyone is welcome to help with bugs, ideas, docs and code. See [CONTRIBUTING](../../CONTRIBUTING.md).

Part of [Azaro](../../README.md).
