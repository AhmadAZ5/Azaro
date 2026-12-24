# Azaro Polish

Desktop window and file-in, file-out text polisher and offline AI-pattern checker. Fast, small dependency set (flate2 plus cached windowing and rendering crates winit, softbuffer, tiny-skia, ttf-parser, and windows-sys), no network calls by default, and no model downloads.

Status: early development. Requirements are in [docs](docs/Azaro%20Polish%20Product%20Requirements%20Document.md).

## Use

The window shows your document as a page. Check marks sentences amber (likely AI) or green (likely human), white means not sure. It is an estimate: new and humanized AI text is often read as human.

The verdict comes from two local models (Vanguard with GPTHero's trees, averaged with desklib) run by `helper/detect.py`. It needs the Python setup in `D:\Dev\venvs\polish` (or set `AZARO_POLISH_PYTHON`) and the models in `D:\Dev\hf`. Without them the window falls back to the rule checker.

Launch `Azaro Polish.exe` with no arguments to open the black-and-white desktop window (file picker and drag-and-drop for `.txt`, `.md`, `.docx`, and `.pdf` files up to 50 MB, Check with score, signals, flagged sentences and estimate disclaimer, and Polish with optional Offline, Local Ollama, or Cloud mode, model, and style).

Or run from a terminal or drop a `.txt`, `.md`, `.docx` or `.pdf` file onto `Azaro Polish.exe`:

1- Polish a file and see before/after estimate scores:
   `Azaro Polish.exe notes.md`
2- Polish only (writes `notes.polished.md`, never overwrites the input):
   `Azaro Polish.exe polish notes.md`
3- Check AI-likeness patterns only (offline heuristic estimate, not proof):
   `Azaro Polish.exe check notes.md`
   Shows the score, signal counts including the GPTHero MIT AI-vocab list (words already counted as AI phrases are skipped to avoid double counting), flagged sentences with plain reasons, and the estimate disclaimer.
4- Experiment with checker weights offline (prints proposed weights only, never edits defaults or input):
   `Azaro Polish.exe evolve samples.jsonl [--seed 42] [--generations 25]`
   Accepts JSONL (`{"label":"ai"|"human","text":"..."}`) or TSV (`label\ttext`) files with at least 2 human and 2 AI samples. Uses a deterministic stratified train/held-out split, selects on train MAE only, and tests the winner once on held-out (ties rejected). Small local sample sets are not calibration.

## Stronger rewrite with an LLM (optional)

Add `--ai local` or `--ai cloud` to any polish command:

- `--ai local` uses a model on this PC through Ollama (finds `ollama` on PATH, or set `AZARO_OLLAMA`). It takes the first installed model, or pass `--model qwen3.5`. Private and offline.
- `--ai cloud` uses the Claude CLI (`--model haiku` by default, or `sonnet`). Best quality, but your text is sent to Claude, and the app says so each run.
- `--style general|academic|blog|formal|friendly` sets the tone.

Each paragraph is rewritten by the model, passed through the rule pass, and scored by the offline checker. If the score is still high it retries up to 3 times and keeps the lowest. A reply that changes numbers, links or the length too much is rejected, and that paragraph falls back to the rules. Headings, code, lists, tables and very short paragraphs get the rules only. Without `--ai` nothing leaves the rule engine, so the default stays instant and offline. Because the retry loop uses the offline checker score, adding the AI-vocab signal in v0.2.0 also affects `--ai` scoring even though `src/llm.rs` did not change.

Supported inputs, up to 50 MB:

- `.txt` and `.md`: UTF-8, polished copy keeps the same type.
- `.docx`: polished copy keeps styles, headings, lists, images and headers. Headings and paragraphs with links, fields, notes, line breaks or tracked changes are left as they were. A paragraph with mixed bold or italic takes the look of its first run.
- `.pdf`: the text is read with Azaro Reader's PDF parser and written to `name.polished.docx` (or `.md` or `.txt` with `--out`). Layout and images are not carried over. Scanned PDFs with no text layer and password protected files give a clear error.

## Build

```
set RUSTUP_HOME=D:\Dev\rustup
set CARGO_HOME=D:\Dev\cargo
set CARGO_TARGET_DIR=D:\Dev\target\azaro-polish
set TEMP=D:\Dev\tmp\polish
set TMP=D:\Dev\tmp\polish
cargo build --release --offline
cargo test --offline
```

Copy `D:\Dev\target\azaro-polish\release\azaro-polish.exe` to `dist\Azaro Polish.exe`.
