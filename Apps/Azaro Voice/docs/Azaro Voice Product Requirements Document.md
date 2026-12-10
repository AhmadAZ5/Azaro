# Azaro Voice Product Requirements Document

## Goal

Replace Wispr Flow with a light, free, offline dictation app. Hold a key, speak English or Arabic, and the text appears where the cursor is.

## v0.1

1. Global talk key, hold to talk or press to start and stop, Escape cancels in the second mode
2. Records the chosen microphone only while talking
3. Whisper on the graphics card through Vulkan, no Python, no network
4. Pastes into the focused app, then restores the previous clipboard text
5. Floating bar that never takes focus: listening, writing, problems
6. Tray icon, single copy, closing the window hides to the tray
7. Settings window laid out like Handy: General, Models, History, About, in the Azaro palette
8. Model is unloaded after a chosen idle time
9. In hold mode, two quick taps lock recording on until the next press
10. History grouped under one heading per day, newest at the bottom
11. A personal word list: hints for Whisper, fixes, and leaving the final full stop off

## Log Keeper

1. Records microphone and system playback, Start and Stop from the page or tray
2. Cuts at pauses (6 to 25 seconds) and transcribes while the meeting runs
3. Markdown note per log, saved after every line, audio never written to disk
4. Summary every 3 minutes, on demand, and after Stop, from Ollama on this computer
5. No names for people on the other side

## Files

| File | Job |
|---|---|
| `src/main.rs` | windows, tray, talk key, the record to paste flow |
| `src/stt.rs` | Whisper |
| `src/audio.rs` | microphone and resampling |
| `src/logkeeper.rs`, `src/logpage.rs` | Log Keeper |
| `src/taps.rs` | hold and double tap |
| `src/vocab.rs` | the personal word list |
| `src/platform.rs` | Windows only parts |
| `src/ui.rs`, `src/draw.rs`, `src/font.rs` | drawing, `font.rs` is copied from Azaro Files |
| `src/settings.rs` | settings and history |

## Not in v0.1

1. AI cleanup of the wording
2. Downloading models from inside the app
3. Linux
4. Custom talk keys beyond the preset list, and keys made only of modifiers

## Measured

On an RTX 4060 laptop with `large-v3-turbo-q5_0`, an 11 second English clip is written in under half a second once the model is loaded. Loading takes about a second, except the very first time for a new build, about 10 seconds while the shaders compile.

Hidden in the tray it uses about 130 MB of working set, but Windows commits about 1.4 GB for the graphics side. The model takes about 800 MB of graphics memory while loaded. Both are worth bringing down.
