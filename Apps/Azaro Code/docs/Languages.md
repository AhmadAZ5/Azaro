# Languages

The 18 languages, their servers and what's installed on the dev PC (30 Nov 2026). Back to [docs](README.md)

A language is a row in `LANGUAGES` in `src/syntax.rs` (file endings to grammar name) plus a feature in `grammar/Cargo.toml`, built with `./build-grammars.sh`. Markdown has its own parser, see [Markdown.md](Markdown.md)

| Language | Colours | LSP server | On the dev PC |
|---|---|---|---|
| Rust | grammar DLL (done) | rust-analyzer | yes, `D:\Dev\cargo\bin` |
| Python | grammar DLL (done) | basedpyright or pyright | Python yes, server no |
| PySpark | Python | Python server, pyspark ships types | through Python |
| ipynb | per cell | Python server per cell (v0.2) | Jupyter yes, see [Notebooks.md](Notebooks.md) |
| C# | to do | csharp-ls (needs .NET SDK) | dotnet yes, server no |
| Markdown | pulldown-cmark (done) | marksman | no, colours and preview work without it |
| C, C++ | to do | clangd | no, only MinGW gcc |
| Java | to do | jdtls (Java 21 plus) | only Java 8 |
| JavaScript | grammar DLL (done) | typescript-language-server | Node yes, server no |
| TypeScript | to do | typescript-language-server | Node yes, server no |
| HTML (+ CSS) | to do | vscode-html-language-server | no |
| R | to do | languageserver (R package) | no R |
| SQL | to do | sqls | no |
| Go | to do | gopls | no Go |
| PHP | to do | intelephense | no PHP |
| Dart | to do | `dart language-server` | yes, `D:\Work\Flutter` |

## Rules
1- the editor never installs servers, it shows the install command (nothing written to C)
2- colours always work, the server only adds the smart parts
3- a server starts on the first file of its language and stops when its last tab closes
