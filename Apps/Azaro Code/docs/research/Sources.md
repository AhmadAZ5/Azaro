# Sources

Behind [Editor Research](../Editor%20Research.md), searched 30 Nov 2026

## Editor RAM
1- https://dev.to/rahulxsingh/15-best-vs-code-alternatives-we-tested-them-all-171p (Lite XL 25, Helix 30, Sublime 90, Zed 150, Lapce 180, VS Code 700 MB, 85K line project)
2- https://blog.logrocket.com/native-alternatives-vscode/ (Lite XL 40, Lapce and Zed 90, VS Code 600 MB)
3- https://www.xda-developers.com/lightweight-code-editors-cant-beat-vs-code-extensions/ (Zed 180 idle, VS Code 650)
4- https://yoo.be/lightweight-ide-low-ram-laptop-benchmark/ (4 GB laptop: Lite XL 98, Sublime 210, VS Code 480 MB)
5- https://www.makeuseof.com/ranked-fastest-code-editors-quickest-isnt-talking/ (Zed 350, VS Code 1.5 GB)
6- https://koieditor.com/benchmarks/ (1M line file: VS Code 928 MB, Zed 4.5 GB, treat as rough)

## How editors are built
1- https://lite-xl.com/developer-guide/advanced-topics/how-renderer-works/ (CPU renderer, 96 px hash grid, redraw only changed)
2- https://rxi.github.io/lite_an_implementation_overview.html
3- https://docs.lapce.dev/development/architecture (Floem, wgpu, proxy process, WASI plugins)
4- https://github.com/helix-editor/helix/issues/6187 (grammars as shared libraries)

## Colours
1- https://docs.rs/crate/giallo/0.3.0 (TextMate, under 2 MB for 200 languages vs 100 MB plus for 50 tree-sitter grammars)
2- https://docs.rs/crate/zalo/0.3.3
3- https://github.com/trishume/syntect (Sublime syntaxes, 23 ms load from dump)
4- https://github.com/RubixDev/syntastica (all tree-sitter parsers in one binary over 60 MB)

## Text and servers
1- https://docs.rs/crate/ropey/latest (about 10% memory over file size)
2- https://users.rust-lang.org/t/rust-analyzer-using-13-gib/133914 and https://github.com/rust-lang/rust-analyzer/discussions/20871
3- https://golang.org/issue/37790 (gopls memory)
4- https://zed.dev/docs/languages/csharp (roslyn, csharp-ls, omnisharp)
5- https://microsoft.github.io/language-server-protocol/implementors/servers/
