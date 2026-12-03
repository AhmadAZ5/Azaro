# Markdown

Reader and preview, done 30 Nov 2026. Code in `src/markdown.rs`. Back to [docs](README.md)

## How it works
1- one `pulldown-cmark` parse gives both the source colours and the preview, no grammar DLL for md
2- Ctrl+Shift+V switches source and preview (one view at a time), each opens where the other was
3- `"Azaro Code.exe" --preview note.md` opens straight into the preview
4- single line breaks stay line breaks like Obsidian, so `1-` and `a-` lists keep one item a line
5- `[[wikilinks]]` show as links, code fences use their language's grammar
6- 14.5 MB with the whole PRD open in the preview

## Preview has
big H1 and H2 (H1 with a rule), bold, slanted italic, strikethrough, inline code, code blocks, nested lists, task boxes, quotes with a bar, tables, rules, links

## Not yet
1- images (alt text shows instead)
2- clicking links, following wikilinks to the note
3- proportional font for prose, it's Cascadia Mono so it reads a bit like a terminal page
4- source view doesn't wrap long lines yet, the preview does
5- source colours are redone for the whole file after each key, fine for notes, not checked on very large files
