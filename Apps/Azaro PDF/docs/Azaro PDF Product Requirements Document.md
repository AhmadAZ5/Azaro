# Azaro PDF: Product Requirements Document

Nov 28, 2026 · @Eng Awni

## 1. Overview

Azaro PDF is a very light PDF and HTML reader and editor for Windows and Linux, written in Rust with its own PDF engine, to replace opening PDFs in Firefox or Brave. It is the first product of Azaro, Ahmad Al-Dalaeen's umbrella brand for free, open source apps built from scratch.

- **Why:** browsers use hundreds of MB to show a PDF. The owner is moving gradually from Windows to Linux because of RAM and battery use, and wants every tool he uses to be lean.
- **Who:** students and developers who keep many PDFs open (lecture notes, papers), on low RAM laptops.
- **Brand and publishing:** Azaro (azaro.org), GitHub repo AhmadAZ5/Azaro with an Apps folder, one README per app, MIT license, open to contributions. This app lives in Apps/Azaro PDF.
- **Working name:** FeatherPDF, replaced by Azaro PDF.

## 2. Goals, non-goals and hard limits

The product succeeds if it opens and reads real PDFs inside a RAM budget far below any browser and stays fast on a low end laptop.

| Limit | Target | Bug threshold |
| --- | --- | --- |
| Private RAM, typical use (15 PDFs of about 50 pages open) | 20 MB | over 40 MB |
| Private RAM, worst cases | under 30 MB | over 40 MB |
| One rendered page | well under 4 MB | over 4 MB |
| Assistant panel sub-budget (AI open) | about 3 MB | over 6 MB |
| Disk tile cache | capped at 200 MB | uncapped growth |

The 20 MB figure is stricter than SumatraPDF (under 100 MB normally). If measurements show it cannot be met on a document, the fallbacks are fewer window pages and smaller tile caches, never a larger budget.

**Goals**

- Read PDFs and HTML files quickly with correct text, vector graphics and images.
- Reopen the last PDF on launch. Other tabs are saved to storage and loaded only when opened.
- Highlight and draw on PDFs in the View tab, saved as standard PDF annotations.
- Edit text (words, font size) in a separate Editor tab.
- Open and edit all HTML files.
- An optional AI assistant over the current document, with several LLM API keys.

**Non-goals for v1**

- Image or photo editing, paragraph reflow, scanned page OCR, form filling, JavaScript in HTML, Arabic shaping in the Editor (all later).

## 3. Platforms, stack and build rules

One codebase builds for Windows and Linux. Everything platform specific sits behind a small platform layer.

| Area | Decision |
| --- | --- |
| Language | Rust, edition 2024, one binary |
| PDF engine | Written from scratch (parser, filters, interpreter, fonts, renderer) |
| Crates allowed | flate2 (Flate), ttf-parser (glyph outlines), jpeg-decoder, tiny-skia (rasteriser), winit 0.30 plus softbuffer 0.4 (window), rustls (HTTPS for the assistant), bumpalo (arenas, planned) |
| Window | winit plus softbuffer, drawing straight into the window buffer in bands. No GPU framework, no web view |
| RAM measure | Windows: private working set. Linux: PSS from /proc/self/smaps\_rollup |
| Paths | XDG directories on Linux, standard app data folders on Windows |
| Idle shrink | Windows: SetProcessWorkingSetSize. Linux: malloc\_trim and madvise |
| Releases | GitHub Releases: Windows exe or installer, Linux static binary, AppImage, .deb |

**Build rules**

1. Light first: every new dependency must justify its RAM and binary cost.
2. Both operating systems must build before a change is accepted.
3. Everything lives on the D drive on the owner's machine (project in D:\\Work, Rust toolchain in D:\\Dev). Never install to C.
4. Rust is built on the owner's laptop. The cloud workspace is Linux and is used for tests and Linux builds.

## 4. Memory architecture requirements

RAM is the main product requirement, so these rules shape every module.

- **Lazy parsing by byte offset.** Open reads only startxref, the xref and the page tree. Objects are read from disk when asked for and are never kept by the document layer. Done in phase 1.
- **Page window.** Keep parsed data for the current page plus 3 before and 3 after (7 pages). Everything else is dropped.
- **Draw into the window buffer in bands** of 64 rows, falling to 32 and 16 under memory pressure, instead of allocating full page bitmaps.
- **Tile cache.** 256 by 256 tiles. Neighbour pages are kept compressed. A disk tile cache, capped at 200 MB, holds the rest.
- **Byte budgeted LRU store** (MuPDF style): decoded fonts, images and tiles are evicted by bytes, and the store frees entries and retries when an allocation fails.
- **Memory governor.** A counting global allocator feeds a governor with this shed order: assistant first, then window 7 to 5 to 3 to 1 pages, then tile cache.
- **Compact objects.** Interned names and small sorted vectors instead of HashMap\<String, Obj>. The current object.rs uses HashMap and is a known item to replace.
- **Streaming decode** for Flate and image data so a large stream never sits in memory twice.
- **Idle shrink:** when the window is idle or minimised, return memory to the OS.
- **Session.** Only the current PDF is open at launch. Other tabs are saved in session.json and loaded when opened. Unsaved edits go to an on-disk journal.

## 5. Functional requirements

The View tab is the main focus of v1. Everything else supports it.

**5.1 View tab (reading, highlight, drawing)**

- Renders text, vector graphics and images (JPEG, Flate images, masks, gradients and transparency in phase 2b).
- Zoom modes: fit width, fit page, and free zoom. Keyboard and mouse wheel zoom.
- Page navigation: scroll, page number, thumbnails or outline later.
- Highlight and freehand drawing. Saved as standard PDF annotations by incremental save, so other readers show them.
- Text search and copy.

**5.2 Tabs and session**

- Up to 15 PDFs open at once (about 50 pages each) within the RAM limits.
- On launch the current PDF reopens. Other tabs are listed from session.json and loaded only when clicked.
- Unsaved edits survive a crash through the on-disk journal.

**5.3 Editor tab**

- Opens a new tab for editing the same PDF: change words and font size at line level.
- Embeds a replacement font subset taken from system fonts. Saved as an incremental update.
- Limits in v1: no paragraph reflow, no scanned pages, no image editing. Arabic shaping later.

**5.4 HTML files**

- Opens and edits all HTML files with a light renderer of our own and no JavaScript.
- Three modes: source, visual and split. Visual and split editing arrive in phase 5.
- An Open in browser button handles pages the renderer cannot draw. An optional WebView2 or WebKitGTK preview is a later extra.

**5.5 AI assistant**

- A small button at the top right opens a side panel that answers questions about the current document, with the page the user is on as context.
- Retrieval: text is extracted locally and indexed with BM25 on disk. Embeddings are lazy: the current page, the top 20 to 30 BM25 candidates per question that have no cached vector, pages the user reads, and a manual Index whole document button. Vectors are stored as int8 and read in 64 KB blocks with a top 8 heap.
- Providers: OpenAI, Anthropic (no embeddings API, so it answers but does not embed), Gemini, OpenRouter, Mistral, DeepSeek, Groq, any OpenAI compatible endpoint, and Ollama. Several keys can be saved.
- Keys are encrypted at rest: DPAPI on Windows, Secret Service on Linux.
- RAM stays minimal even with the panel open (about 3 MB sub-budget) and the governor can shut it down first.
- Privacy: nothing leaves the machine unless the user asks a question, and only the retrieved text is sent.

## 6. Module design and current status

Phase 1 (parser) is done and phase 2 (renderer) is partly done. 11 unit tests pass in the Linux workspace. Nothing yet has been measured for RAM on real PDFs.

| Module | Responsibility | Status |
| --- | --- | --- |
| object.rs | Object model and lexer or parser for file bodies and content streams | Done. To be replaced by interned names and compact dictionaries |
| filter.rs | Flate, LZW, ASCIIHex, ASCII85, RunLength, PNG and TIFF predictors | Done. Image codecs (DCT, JPX, CCITT, JBIG2) left to the renderer |
| document.rs | Lazy xref (tables and streams), object streams, page tree with Count skipping, inherited attributes, recovery scan for damaged files | Done. Encryption detected only |
| render.rs | Content stream interpreter: paths, colours (gray, RGB, CMYK), clips, opacity constants, form XObjects, page rotation, text operators | Partly done. No images, shadings, patterns, soft masks or ICC spaces yet |
| font.rs | Widths, encodings and glyph lookup for embedded TrueType, OpenType and CID fonts | Partly done. Not embedded standard fonts, Type1, bare CFF and Type3 draw nothing yet |
| viewer | Window, zoom, scrolling, page window, band drawing | Not started |
| session and journal | Tabs, session.json, unsaved edit journal, incremental save | Not started |
| governor | Counting allocator, shed order, idle shrink | Not started |
| annotations | Highlight and drawing as PDF annotations | Not started |
| editor | Line level text edit and font subset embedding | Not started |
| html | Light HTML renderer, source and visual and split modes | Not started |
| assistant | Extraction, BM25, lazy embeddings, providers, key storage | Not started |
| platform | Paths, RAM measure, fonts, open links | Not started |

Code location: D:\\Work\\azaro\\Apps\\Azaro PDF (Cargo.toml and src). PLAN.md in the same folder holds the longer notes this document is built from.

## 7. Phases with acceptance criteria

A phase is finished only when its acceptance criteria pass. The order below is the build order.

| Phase | Deliverable | Acceptance criteria | Status |
| --- | --- | --- | --- |
| 1 Parser | xref tables and streams, object streams, filters, page tree, recovery, lazy loading | Opens a 50 page PDF touching only xref and page tree. Damaged and wrong length files open. All parser tests pass | Done |
| 2 Renderer | Vector, text, images, then 2b: gradients, transparency, Type1, CFF, encryption, fallback fonts | A text heavy PDF and a scanned PDF render correctly beside a reference viewer. One page under 4 MB | In progress (vector and embedded TrueType text done). Next: images, fallback fonts, Type1 and CFF |
| 3 Viewer | Window, zoom modes, scrolling, 7 page window, tabs, session restore, governor, idle shrink | 15 PDFs of about 50 pages open at under 20 MB private RAM. Last PDF reopens on launch | Not started |
| 3.5 HTML viewer | Light HTML renderer and source mode | Common pages (docs, articles, simple CSS) display. Open in browser fallback works | Not started |
| 4 View annotations | Highlight and drawing as PDF annotations, search, copy | Annotations show in another PDF reader after save. Undo works | Not started |
| 5 Editor | Minimal Editor tab, HTML visual and split edit | Change a word and a font size, save, reopen in another reader with the change | Not started |
| 6 AI assistant | Extraction, BM25, lazy embeddings, providers, key storage | Panel open adds under 3 MB. Answers cite pages. Keys not stored in plain text | Not started |
| 7 Later | Reflow, Arabic shaping, forms, image editing, OCR, JBIG2 and JPEG2000 | Each its own specification | Not planned for v1 |

**Immediate next step:** images in phase 2 (JPEG and Flate), then fallback fonts from system folders, then Type1 and CFF outlines, then the window and page windowing of phase 3.

## 8. Testing, risks and publishing

**Testing and measurement**

- Unit tests for every module (11 now). Generated PDFs cover flat and nested page trees, broken xref, wrong stream length, xref streams with object streams, and pixel checks for fills, clips, rotation and text.
- A test set of real PDFs: text heavy, scanned, many fonts, large images, damaged, encrypted. Users may add files they are allowed to share.
- RAM is measured, not guessed: private working set on Windows, PSS on Linux, recorded at launch, with 1 and 15 PDFs open, and with the assistant open.
- Rendering is compared against a reference viewer on the same pages.

**Risks**

| Risk | Effect | Mitigation |
| --- | --- | --- |
| 20 MB target not reachable on heavy pages | Missed headline goal | Band drawing, smaller window, tile cache first; report honest numbers |
| Type1, CFF and non embedded fonts missing | Blank text in older PDFs | Fallback system fonts, then Type1 and CFF outlines |
| Editing text in arbitrary PDFs | Broken layout or fonts | Line level edits only, embedded subset, clear limits |
| Encrypted files | Cannot open | Detect now, add RC4 and AES decrypt in phase 2b |
| Solo build, large scope | Slow progress | Strict phase gates, View tab first, open source contributors |

**Repo and publishing**

- Repo: github.com/AhmadAZ5/Azaro, folder Apps/Azaro PDF, MIT license, CONTRIBUTING.md at the root.
- Each release is a GitHub Release with Windows and Linux builds.
- Contributors must never upload private documents, passwords or API keys.
