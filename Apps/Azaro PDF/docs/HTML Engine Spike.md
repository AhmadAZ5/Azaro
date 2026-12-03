# HTML Engine Spike

Can Azaro PDF (Azaro Reader) run interactive HTML with our own engine instead of WebView2. Spike run 3 Dec 2026 on my 9 ML lecture files (`D:\Uni\Y3S1\Machine Learning\Material\Html`). Raw numbers in [HTML Engine Spike Raw](research/HTML%20Engine%20Spike%20Raw.md)

## Why
1- opening an interactive lecture shows only the text, every chart, button and slider is missing
2- the reader has no JavaScript, all 9 lectures have a `<script>`, 6 of them draw on `<canvas>`
3- WebView2 would fix it but costs 80 to 150 MB per HTML tab, against the 20 MB budget

## Setup
1- two JS engines: Boa 0.21 (pure Rust) and QuickJS-NG through rquickjs 0.10 (C, MIT), throwaway crate in `D:\Dev\scratch\js-spike`
2- fake `document`, `window` and canvas that log every API a page touches, elements get the page's real ids and slider values, then every event handler gets fired once
3- the same stubs and scripts timed on Node (V8) as the browser reference

## Results
1- language: all 9 lectures parse and run on both engines. The few errors also happen on V8 at the same line (fake values), no engine gaps found
2- speed (load / average per event):

| lecture | V8 (browser) | QuickJS | Boa |
|---|---|---|---|
| 08 bias variance | 32 ms / 0.8 ms | 144 ms / 4 ms | 612 ms / 15 ms |
| 07 SVM trainer | 79 ms / 12 ms | 194 ms / 80 ms | 1011 ms / 376 ms |
| 03 decision trees | 31 ms | 61 ms | 301 ms |
| the other 6 | under 3 ms | under 5 ms | under 13 ms |

3- QuickJS is 4 to 5x faster than Boa, and 2 to 7x slower than the browser, every lecture is usable on it (07 a bit laggy on heavy clicks)
4- RAM peak: QuickJS 11 to 13 MB, Boa 18 to 21 MB, WebView2 80 to 150 MB
5- size: QuickJS spike exe 1.1 MB, Boa spike exe 12 MB
6- my first Boa run said 07 never finishes, that was my fake slider value (C = 100000), with the real value it runs

## What a page needs (all 9 together)
1- canvas 2D: 26 calls (arc, lineTo, fillText, setLineDash, setTransform, clip, save/restore...)
2- elements: about 80 props and methods (innerHTML, textContent, classList, dataset, value, checked, closest, appendChild, getBoundingClientRect, style...)
3- document: getElementById, querySelector(All), createElement(NS), fonts.ready
4- events: click, input, change, keydown, pointerdown/move/up, resize, scroll, load, DOMContentLoaded
5- window: setTimeout, requestAnimationFrame, getComputedStyle (CSS variables), matchMedia, scrollTo
6- extras: Resize/Mutation/IntersectionObserver, clipboard.writeText, SVG drag (getScreenCTM, createSVGPoint)
7- element ids as globals (03 uses `tOutlook.value` straight)

## CSS and layout
1- what the 9 lectures use: 897 rules, 194 inline styles, 167 properties, 711 `var()`, display flex 84, grid 46, block 42, `minmax`/`repeat` grids, `clamp`, `light-dark`, 16 `@media`, descendant selectors 326, `:hover` 28, `::before` 10
2- spike: own HTML tree, CSS parser, selector matching, cascade and `var()` in Rust, layout by taffy 0.9 (block, flex, grid), text wrapped with real Segoe UI glyph widths
3- cost for a whole lecture at 1000 px wide (08 / heaviest 03 or 04):

| step | 08 | heaviest |
|---|---|---|
| parse HTML | 0.8 ms | 0.9 ms |
| parse CSS | 0.2 ms | 0.3 ms |
| cascade (match every rule on every element) | 2.4 ms | 4.1 ms |
| build layout tree | 1.2 ms | 1.4 ms |
| full layout | 0.4 ms | 1.7 ms |
| relayout after one text change | 0.03 ms | 0.04 ms |
| relayout on window resize | 0.2 ms | 0.6 ms |

4- under 8 ms for a full page from file to boxes, a JS change relayouts in 0.03 ms, so layout is never the slow part, JS is
5- RAM: about 14 MB peak including both fonts, size: the whole spike exe with taffy, tiny-skia and ttf-parser is 1.1 MB, so taffy is under 1 MB
6- the box picture of 08 matches the real page: header, flex nav pills, cards, canvas boxes, slider and button rows
7- not covered yet: content JS builds with innerHTML (more boxes, same speed per box), real table layout (tables ran as flex rows), `::before` boxes, kerning, painting (tiny-skia, already proven by the PDF side)

## Verdict
1- JS: QuickJS, fastest, smallest, least RAM. Only catch, it's C (built by the `cc` crate with MSVC here, gcc on Linux), not pure Rust
2- CSS: own parser and cascade plus taffy for flex/grid, cheap enough to redo the whole page on every change

## Next
phased build plan on QuickJS + taffy: DOM tree, CSS + layout, canvas, widgets, events.
