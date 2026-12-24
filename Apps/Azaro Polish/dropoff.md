# Dropoff

## 24 Dec 2026, document viewer 0.5.0

Done:
1- Check shows the document as a page with amber and green sentences, verdict panel on the right, Details button for the old rules, new `helper/detect.py`, `src/detector.rs`, `src/view.rs`, GPTHero's trees with its MIT notice, `dist/Azaro Polish.exe` rebuilt
2- tried one sample docx: the human paragraph was marked human, a 2026 model's paragraph was also marked likely human (11/100 overall)

State:
1- nothing committed, works on this laptop only (Python and models on D), clicking a sentence, Details, scrolling and Polish in the new layout not tried by hand

Next:
a- decide whether to drop green, since missed AI shows up green

## 24 Dec 2026, trained our own trees

Done:
1- searched methods, tested `Vanguard` and GPTHero's fitted trees, then trained our own (`D:\Dev\ref\polish-eval\train.py`: MAGE, ELI5, 293 local qwen rewrites, 4 detectors plus style counts)
2- WasIt, new AI ranking score: GPTHero trees 0.861, `desklib` 0.766, `Vanguard` 0.737, our forest 0.713. Our forest flags 49% of WasIt human. The rewrites changed nothing

State:
1- our trees are worse than GPTHero's, don't use them. Nothing wired into the app

Next:
a- decide: use GPTHero's recipe, or retrain with modern training data and a separate validation set

## 23 Dec 2026, hard test results

Done:
1- `D:\Dev\ref\polish-eval\hard.py` on TextSight and WasIt (811 WasIt human and 104 AI rows have no text, skipped). At 50, WasIt: `Axiomorph` 8% human flagged, 44% AI caught, 20% humanized caught. `desklib` 19%, 59%, 48%. `tmr` 79%, 86%, 85%

State:
1- no detector is good enough on new and humanized AI text, the forest is now worth trying

Next:
a- train the forest on eli5 plus MAGE, test on these two sets only

## 23 Dec 2026, datasets for the forest

Done:
1- downloaded to `D:\Dev\ref\polish-eval\sets`: `mild-rgb/eli5-human-vs-ai` (2026 AI text, human side must be rebuilt), `wasitaigeneratedcom/ai-detector-benchmark-2026-09` (2,572 texts with humanized ones), `textsightai/ai-text-detection-benchmark-2026` (700, mostly human)

Next:
a- train on eli5 plus MAGE, keep WasIt and TextSight for testing only, never train on RAID

## 23 Dec 2026, random forest test

Done:
1- `D:\Dev\ref\polish-eval\rf.py`: forest over the three detectors plus Polish's measurements, trained on one HC3 domain and tested on the other
2- forest (models + rules) flags 0.5% and 2.0% of human and catches 99.5% of AI, `Axiomorph` alone flags 0% and 3% and catches 100%. Forest on rules only: out-of-bag 94% but 56% of AI caught across domains

State:
1- no gain over `Axiomorph` alone on this data, nothing changed in the app

Next:
a- harder test set (local qwen text and Eng.Awni's writing) before deciding on the forest

## 23 Dec 2026, detector comparison

Done:
1- compared three detectors on 200 pairs each of HC3 wiki and finance, spacing cleaned (`D:\Dev\ref\polish-eval\compare.py`, `results.txt`). Human flagged at 50: `tmr` 56% and 44%, `desklib` 11% and 12%, `Axiomorph-Detect-v1` 3% and 0%. All catch 100% of AI at 50

State:
1- leading choice is `Axiomorph-Detect-v1`, not wired into the app. `v2` needs a login, skipped
2- laptop blue screened (`0x19C`) during the first run, the rerun went through
3- document viewer with green and yellow highlights is planned, waiting for go

Next:
a- test on Eng.Awni's own writing and on newer AI text (local qwen)

## 23 Dec 2026, new look and first model test

Done:
1- version 0.4.0: colour logo on a black tile, one big drop box until a file is loaded, result box only when there is a result, big score with a bar, button hover, new `dist/Azaro Polish.exe`, 58 tests pass
2- set up `tmr-ai-text-detector` on D (`D:\Dev\venvs\polish`, `D:\Dev\hf`), test script `D:\Dev\ref\polish-eval\eval.py`
3- tested on 200 human and 200 ChatGPT HC3 wiki answers: model AUROC 0.996 but flags 74% of human at 50, Polish rules AUROC 0.851 and catch 2% of AI at 50

State:
1- nothing committed or pushed, the model is not wired into the app
2- HC3 is older ChatGPT text, so this is the easy test

Next:
a- test on Eng.Awni's own writing against local qwen text (waiting for the folder)
b- pick the model's cut-off from that test, then decide how to run it inside the app

## 2026-12-23

Done:
1- Replaced the 2026-12-20 three-tab plan with a simple black-and-white desktop window per Eng.Awni's request (version 0.3.0). Launching `Azaro Polish.exe` with no arguments opens the window; all CLI subcommands continue working with console subsystem wait/exit-code semantics preserved.
2- Added shared `src/polish.rs`, `src/gui.rs`, `check_gui_input` and `next_free_polished_path` in `src/io.rs`, `CREATE_NO_WINDOW` and AI failure/rejection stats in `src/llm.rs`, and `NEWS` bump in `src/lib.rs`.
3- Header renders `brand/logo/apps/polish/polish32.txt` with `make-logo.py`'s `bw()` palette on white; window icon uses `azaro-polish.ico` / `make-logo.py` palette.

## 2026-12-20

Done:
1- Agreed the plan for Azaro Polish as a window app, offline by default. Three tabs: Detect (drop a .docx up to 30,000 words, pages split and labelled AI, Mixed or Human with a reason each, sentence highlights), Humanise (only the AI parts, then a Detect AI % button to re-check), Scans (before and after of every job). Download opens a Save As dialog with the name `name_polished.docx`. Scans are kept inside the Azaro Polish app folder, next to the exe.
2- Plan for the engine: evolve the checker weights offline with a seeded natural selection tool, add GPTHero's vocabulary list (MIT, credit in a NOTICE file), accept new weights only if they beat the baseline on a held-out set. The optional rewrite loop with a meaning check stays behind `--ai`.
3- Cloned GPTHero to `D:\Dev\ref\gpthero\repo` as a design reference only. Its repo has a tuned tree recipe ("evolved 2026-12-18") but no code that mixes outside detectors by natural selection.
4- Logo chosen and built: option 1, white page with a yellow folded corner, aqua heading and a yellow sparkle. Added `brand/app-icons/polish-icons.py`, edited `brand/logo/make-logo.py` (WHITE and GREY palette, Polish in the app lists), built `brand/logo/apps/polish` and `brand/logo/bw/apps/polish`. Polish `build.rs` now uses `azaro-polish.ico`. Rebuilt `dist/Azaro Polish.exe` with the icon. The Polish folder shows the Polish logo through `desktop.ini`.
5- Test drafts of the logo options are in `brand/tests` (c-pen-nib, a-polished-page, a2-page-colours, a3-white-yellow).

State:
1- Nothing is committed or pushed. Branch is `azaro-pdf-v0.2`.
2- No engine or window code is written yet. `src` is the old command-line tool.
3- The icon sizes 16 to 48 are sampled from a 32 px master, not hand drawn as the brand rules ask. The sparkle drops out on the black on white twin.
4- Mistakes this session: used the generic folder icon for a moment (reverted), and edited brand files without naming them first.

Next:
a- Hand place the 16, 20, 24 and 30 px icon grids, then rebuild the logo pack.
b- On go, start the plan: branch `polish-evolve`, baseline tests and scores, then the eval set (ask before using any outside texts).
c- Add the Polish row to the table in `brand/logo/README.md` and commit the brand work, only when asked.
