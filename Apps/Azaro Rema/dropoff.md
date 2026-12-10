# Dropoff

## 7 Dec 2026, Rema desktop app, parked for bigger projects

### Done
1- terminal portrait redrawn at 44x52 (`Azaro Zwake/src/portrait.rs`) and the private Maeve sprites now stack at full resolution (`wardrobe.rs`)
2- codixel skill tuned and added to Zwake, in `dist/azaro-zwake-data/shared/skills/` and `Azaro Zwake/skills/`
3- desktop plan written: `docs/plans/2026-12-07-azaro-rema-desktop.md`
4- three look variants built in `art/variants/` (sheet at `D:\Dev\rema-preview\variants-compare.png`), emotion sheet at `D:\Dev\rema-preview\emotions.png`
5- a first desktop app is in `src/` with a build at `dist/Azaro Rema.exe`, and Zwake has a `/rema` command and writes `rema-status.json`

### State
a- paused by Eng.Awni
b- the desktop app was not run, tested or reviewed while writing this entry, treat it as unverified
c- the app loads look `a` from `art/variants/`, no pick by Eng.Awni was seen in the global chat
d- nothing is committed, branch `azaro-pdf-v0.2`
e- Maeve art is private: never commit or ship it

### Next
1- run `/rema` and see what works
2- show Eng.Awni the face and body, and confirm the look
3- pick how to get new emotions (clap, wave, surprised, angry, crying, walking): a- existing layers only first (suggested), b- draw new layers with codixel, c- Eng.Awni supplies them
4- wanted: she stays on the right, walks off and back, watches the work, claps, shows many emotions, talks and is talked to like a personal assistant
5- Zwake `/main` stays the calendar and tasks desk without her face
6- wardrobe for clothes, hair, hair colour and eyes
