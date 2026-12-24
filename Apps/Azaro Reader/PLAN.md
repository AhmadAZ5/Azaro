# Azaro Reader (working name was FeatherPDF): full plan

A very light PDF and HTML reader and editor for Windows, written in Rust, engine from scratch.

## 1. Goals and targets
- One memory rule for PDF and HTML, in every case (many tabs, huge scan, 800% zoom, AI indexing, the HTML script engine): the whole process stays under 50 MB private memory. Anything above 50 MB at any moment is a bug.
- The limit lives in one constant, MEM_LIMIT in src/platform.rs. HTML is checked by file size before reading and by private memory during layout, and both PDF and HTML are measured again after parsing; a file that would pass 50 MB is dropped and the user sees "this file needs more than 50 MB of memory, so it was not opened".
- Exe under 10 MB, opens a file in under 0.5 s.
- Main focus of v1: the View tab.

## 2. Build rules
- Written by hand: PDF parser, xref and object streams, filters, content interpreter, fonts, renderer, annotation writer, HTML parser and layout, own HTML script engine (parser, regex, interpreter, DOM), UI.
- Small crates only for low level parts: flate2, ttf-parser, jpeg-decoder, winit + softbuffer for the window on both Windows and Linux (see section 14, overrides any earlier Win32 only lines), rustls for HTTPS.
- No serde, no regex, no async runtime, no V8 or QuickJS, no browser engine.
- Lean build: opt-level s or z, fat LTO, panic abort, strip.

## 3. What it opens
- PDF in v1: embedded TrueType and OpenType fonts, standard fonts (via Windows fonts), vector graphics, CMYK/RGB/Gray, JPEG and Flate images with masks, existing annotations and links, broken files (recovery scan), Arabic and Asian CID fonts for display.
- Soon after: gradients, transparency, Type1 and CFF fonts, password protected PDFs, JBIG2, CCITT and JPEG2000 scans.
- Not planned: PDF JavaScript, 3D, video, XFA forms.
- HTML (.html, .htm): own light renderer plus an own-written JavaScript engine (see docs/Script Engine.md) for interactive local pages such as study guides, exercises, index navigation and SVG/canvas visuals. Files over 2 MB or using unsupported syntax fall back to the plain view. "Open in browser" button for anything else.

## 4. UI
- Tab bar, toolbar, thumbnail sidebar (only the pages in the window), page view, status bar (page, loaded pages, live RAM).
- Zoom: fit width (default, Ctrl+2), fit page (Ctrl+0), 100% (Ctrl+1), Ctrl+scroll, typed percent.
- Small AI button at the top right of the toolbar opens a right side panel.
- Shortcuts: Ctrl+O, Ctrl+F, Ctrl+G, Ctrl+E (editor), arrows and PageUp/PageDown, drag and drop to open.
- Drawn by our own renderer, no widget toolkit. Dark mode.

## 5. Tabs and session restore
- Only the active tab is in memory. Other tabs keep only: path, size and date, page, scroll, zoom, annotation journal path.
- session.json in %APPDATA%\FeatherPDF. On launch: show all tabs, open only the last active one at the same page and zoom.
- Switching tabs frees the old tab fully, then loads the new one by file offset.
- Unsaved edits go to a journal file on disk after every change (crash safe, undo and redo cost no RAM).
- If a file changed or moved: show "File changed" and open at page 1.

## 6. Memory design
- Never read the whole file: read the end (startxref), xref, page tree, keep a small page offset table. Objects load lazily by offset.
- Window: current page plus 3 before and 3 after (7 pages max) of parsed page data. Everything else is freed. Far jumps drop the window and rebuild it.
- No full page bitmaps: draw the visible area straight into the window buffer in bands of rows, shift pixels when scrolling and render only the new strip. Bands shrink (64 to 32 to 16 rows) under memory pressure.
- One global Store with a byte budget (MuPDF idea): tiles, glyphs, fonts, decoded images. Least recently used items are evicted when over budget or when an allocation fails.
- 256x256 tile cache (about 8 tiles), prefetched neighbours stored compressed (10 to 20 times smaller), grayscale or RGB565 where possible, no cached object over 1 MB.
- Own counting allocator gives exact live bytes to the governor. Per page arenas (bumpalo) free a page in one step. mimalloc versus the Windows heap is decided by measurement.
- Compact objects: interned names and small sorted vectors instead of HashMap (the current object.rs will be changed).
- Streaming: Flate decoded in small blocks straight into the interpreter, images decoded row by row and scaled while decoding, no display list.
- Disk cache for rendered tiles and thumbnails (%LOCALAPPDATA%\FeatherPDF\cache, capped at 200 MB). PDF bytes read with ReadFile in small pieces, Windows file cache is not charged to us.
- Memory governor order when near 18 MB: assistant first, then window size 7 to 5 to 3 to 1, then tile cache.
- Idle after 10 seconds or on minimise: empty caches, trim working set (SetProcessWorkingSetSize). Status bar shows private working set.
- Budget: runtime and UI about 4 MB, window buffer about 3.7 MB, offsets under 1 MB, parsed window about 3 MB, tiles and compressed neighbours about 2.5 MB, fonts and images about 2 MB. Total about 16 MB.

## 7. View tab (the main focus)
- Read, search, zoom, thumbnails, outline, go to page, drag and drop, default PDF app.
- Annotations: highlight, underline, strikethrough, draw (ink), shapes, text note, signature stamp.
- Saved as standard PDF annotations by incremental update (original bytes untouched), visible in other readers.

## 8. Editor tab (minimal in v1)
- Opens as a separate tab, "Edit: file.pdf", one page loaded at a time.
- Edit text lines: words, font family, size, bold, italic, color, move, delete, add text.
- Page tools: rotate, delete, reorder, extract, merge.
- If the font lacks the new letters, embed a replacement from C:\Windows\Fonts.
- Save is incremental, Save As writes a clean copy.
- Not in v1: image or photo editing, paragraph reflow, editing scanned pages, Arabic shaping (later).

## 9. HTML support
- Viewer with tabs, zoom, search, session, same memory rules.
- Editable three ways: source mode (all HTML, any size, syntax colors, search and replace, tag matching), visual mode (click and type on static pages, size, bold, color, add or delete paragraphs, links, lists, table rows), split mode (source plus live preview).
- Only touched parts of the file change, backup file.html.bak on first save.
- Interactive pages run inline `<script>` tags in a sandboxed, own-written JS engine on a page thread (8 MB heap cap, step/time/recursion/string limits, no file/network/process access) that drives the live DOM and re-lays out into the HTML renderer. Optional later: on demand WebView2 preview tab.

## 10. AI assistant (RAG)
- Panel opens from the top right button. Nothing is loaded until first use.
- Text extraction and BM25 keyword index are local and free, stored on disk.
- Lazy embeddings: never the whole document. Embed (1) the current page, (2) only the top 20 to 30 keyword candidates for each question that have no saved vector, (3) pages the user has read, in idle time. "Index whole document" is a manual button with a cost estimate.
- Vectors cached on disk by chunk hash and model, as 8 bit integers, searched in 64 KB blocks with a top 8 heap.
- Prompt: current page plus 6 to 8 best chunks, answer only from them, cite pages, say "not found" if absent. Source chips jump to the page and highlight the passage.
- Providers: OpenAI, Anthropic, Gemini, OpenRouter, Mistral, DeepSeek, Groq, any OpenAI compatible endpoint, Ollama. Several keys saved, separate default for chat and embeddings. Keys encrypted with Windows (DPAPI).
- Anthropic has no embeddings, so another provider or BM25 only is used.
- RAM: assistant at most 3 MB on top, minimal HTTPS client, streaming answers, 30 second idle close, indexing one page at a time.
- Privacy: notice before first send, local only option (Ollama), per document "never send".
- Limits: scanned PDFs need OCR (later), Arabic extraction tested early.
- Later: agent actions (highlight mentions, add notes, extract tables, summarise chapters), multi document questions.

## 11. Phases
1. Parser: lexer (done), xref tables and streams, object streams, Flate and predictors, page tree, recovery scan, lazy loading, compact objects.
2. Renderer: paths, colors, clipping, form XObjects, images, text with embedded fonts, fallback fonts, then 2b: gradients, transparency, Type1 and CFF, encryption.
3. Viewer: Win32 window, bands and tiles, scroll, zoom modes, thumbnails, search, tabs, session restore, memory governor, status bar RAM.
3.5. HTML viewer, HTML script engine (for local interactive guides, exercises and visuals), and HTML source mode.
4. View tab annotations and signature.
5. Minimal Editor tab (PDF text lines and page tools), HTML visual and split mode.
6. AI assistant.
7. Later: paragraph reflow, Arabic shaping, forms, image editing, OCR, JBIG2 and JPEG2000, WebView2 preview.

## 12. Testing
- 20 or more real PDFs (theses, slides, scans, invoices, Arabic, forms, broken files) and several HTML files, including files your current reader struggles with.
- Logger records private working set every second.
- Test A: 15 PDFs of 50 pages open, switch through all tabs and scroll: under 50 MB.
- Test B: 750 page PDF scrolled end to end: RAM flat.
- Test C: relaunch restores the same tab, page and zoom.
- Test D: panel open, 20 questions in a row: under 50 MB.
- Automatic test (cargo test, viewer mem_tests): opens a 3000 page PDF and three 4 MB HTML files (text, table, code) each in its own process and fails if peak private memory goes over 50 MB. A second test checks that 30 MB and 60 MB HTML files are refused with the message instead of crashing.
- Test E: close the panel, wait 30 seconds: back to the viewer only level.
- Compare rendering against qpdf checks and visual checks, fix what breaks.

## 13. Risks
- 50 MB is still far stricter than the best readers (SumatraPDF is under 100 MB). HTML keeps every finished page packed (a compact byte form, deflated, the way KOReader's crengine caches text) and unpacks only the page being drawn or searched, about 0.05 ms a page. The viewer and the drawing thread share one copy. Measured in the real app with the window open: 23 MB for a 2 MB file, 25 MB for 4 MB, 29 MB for 8 MB. Opening peaks higher than that, and a 30 MB file is refused.
- From scratch means unusual PDFs will fail at first, covered by tests and the "Open in browser" fallback.
- Text editing of existing PDF text is limited by how PDFs store text.
- The Linux VM here has no Rust build for Windows, so the final build and RAM tests happen on your laptop.

## 14. Platforms: Windows now, Linux gradually (this section overrides earlier Windows only lines)
Decision: cross platform from day one, because the move to Linux is gradual and both systems will be used for a while.
- One code base. A small platform layer (a Rust trait) holds everything that differs. The PDF engine, renderer, HTML, AI and UI code never call Windows or Linux functions directly.
- Window and screen buffer: winit + softbuffer on both. Direct Win32 or X11/Wayland code is only reconsidered later if RAM measurements show winit costs too much.
- Memory measuring: Windows uses private working set. Linux uses PSS and private dirty pages from /proc/self/smaps_rollup. The status bar and the test logger use the right one on each system, and the 50 MB limit applies to both.
- Memory trimming on idle: Windows uses SetProcessWorkingSetSize. Linux uses malloc_trim and madvise to give memory back.
- Paths: Windows uses %APPDATA% and %LOCALAPPDATA%. Linux uses the XDG folders (~/.config, ~/.local/share, ~/.cache).
- Fonts: Windows reads C:\Windows\Fonts. Linux scans /usr/share/fonts, /usr/local/share/fonts and ~/.local/share/fonts (own scan, no fontconfig dependency).
- API key storage: Windows uses DPAPI. Linux uses the Secret Service keyring, with an encrypted file as fallback.
- "Open in browser": ShellExecute on Windows, xdg-open on Linux.
- Default PDF app: registry entries on Windows, a .desktop file and MIME type on Linux.
- Optional later HTML preview tab: WebView2 on Windows, WebKitGTK on Linux (both loaded only on demand).
- Releases: Windows exe (zip and installer), Linux static binary, AppImage and .deb, all published as GitHub Releases.
- Testing: the Linux build can be built and measured in this cloud environment. The Windows build is built and measured on the laptop. Every phase must pass the memory tests on both.

## 15. Brand and publishing
- Azaro is Ahmad's own brand. First product: Azaro Reader. Later products follow the pattern Azaro + one word (for example Azaro Source, Azaro Ask, Azaro Lens).
- GitHub organization azaro (or the closest free name) holds the product repos. Releases hold the installers.
- azaro.org is the home: product pages, downloads, docs, changelog. The portfolio of Ahmad Al-Dalaeen lives there or links to his own domain.
- Before investing in a logo: do a proper trademark and domain check (AZARO exists as a registered mark in other fields, and the name Azara exists in AI software).
