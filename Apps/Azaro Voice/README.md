# Azaro Voice

Hold a key, talk, and the text is typed where you are. Fully offline, English and Arabic.

Status: early development, Windows only. Requirements are in [docs](docs/Azaro%20Voice%20Product%20Requirements%20Document.md).

## Use

1. Put a Whisper model in a `models` folder next to `Azaro Voice.exe`. The one in use here is `ggml-large-v3-turbo-q5_0.bin` (547 MB) from [ggerganov/whisper.cpp](https://huggingface.co/ggerganov/whisper.cpp)
2. Run `Azaro Voice.exe`. It sits in the tray
3. Hold `Ctrl+Space`, talk, release. Or tap it twice to talk hands free, then press it once to finish (`Esc` cancels)
4. "My words" in General opens `data/vocab.md`: names to recognise, `heard => written` fixes, and `!no final period`

## Log Keeper

Start it from its page or the tray. It records your microphone and what the computer plays, writes a transcript marked You and Them, and saves it as a Markdown note. Audio is not saved. Summaries come from a local [Ollama](https://ollama.com) model, every 3 minutes and at the end. The notes folder and model are `notes_dir` and `summary_model` in `data/settings.txt`. Use headphones, or the other side is picked up twice. Tell people you are recording.

Settings and history are saved in `data` next to the exe. Closing the window keeps the app running, quit from the tray.

It cannot type into apps running as administrator unless it runs as administrator too.

## Build

Needs Rust, CMake, the C++ build tools, the [Vulkan SDK](https://vulkan.lunarg.com/sdk/home) (`VULKAN_SDK`) and libclang (`LIBCLANG_PATH`). Keep the target folder path short, the Vulkan build makes very deep paths.

```
cargo build --release
cargo test --release
```

Copy `target/release/azaro-voice.exe` to `dist/Azaro Voice.exe`.

## Credits

The layout is inspired by [Handy](https://github.com/cjpais/Handy) by CJ Pais (MIT). The code here is our own. Speech recognition is [whisper.cpp](https://github.com/ggml-org/whisper.cpp) through [whisper-rs](https://codeberg.org/tazz4843/whisper-rs).
