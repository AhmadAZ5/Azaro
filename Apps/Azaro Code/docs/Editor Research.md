# Editor Research

How light editors keep RAM low, 30 Nov 2026. Links in [research/Sources.md](research/Sources.md), back to [docs](README.md)

## Measured on this PC
| Editor | Private RAM | Setup |
|---|---|---|
| VS Code | 1 204 MB in 12 processes | one window, a markdown file open |
| Zed | 190 MB in 3 processes | Azaro folder open, no file, no language server started |

VS Code split: renderer 231, gpu 148, main 115, four node services 67 to 194 each (extensions and language servers live there)

## From reviews (rough, setups differ)
| Editor | RAM | How it's built |
|---|---|---|
| Lite XL | 20 to 40 MB idle, 98 MB with a workspace on a 4 GB laptop | C for the OS only, Lua for everything else, CPU renderer that redraws only changed 96 px squares |
| Helix | about 30 MB | Rust, terminal UI, tree-sitter grammars as shared libraries loaded at run time |
| Sublime | 90 to 210 MB | C++, own UI, regex syntaxes |
| Lapce | 90 to 180 MB | Rust, Floem UI on wgpu, xi-editor rope, separate proxy process for files and LSP, WASI plugins |
| Zed | 150 to 350 MB | Rust, GPUI on the GPU, tree-sitter |
| VS Code | 480 to 700 MB, 1.5 GB in one review | Electron (Chromium + Node) |

## What we take from it
1- CPU drawing that only redraws what changed is the lightest route (Lite XL), Azaro Terminal already does it
2- GPU UIs (Zed, Lapce) pay 100 MB plus just to exist
3- tree-sitter grammars all built in cost 100 MB plus of exe for 50 languages, so ours are DLLs loaded on first use like Helix. The colour engine test is in the [PRD](Azaro%20Code%20Product%20Requirements%20Document.md) section 8
4- language servers are the real RAM eaters (rust-analyzer 2 to 13 GB on big projects, gopls had 1 to 16 GB reports), so the editor shows their RAM apart and stops them when their last tab closes
5- Lapce's split (UI in one process, LSP and files in another) helps remote work but costs a process, not for v0.1
