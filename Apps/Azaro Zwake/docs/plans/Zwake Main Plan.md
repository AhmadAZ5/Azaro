# Zwake Main plan

Status: planned on 16 Dec 2026, nothing built yet. Waiting for go.

## Goal
Zwake Main is the orchestrator inside Zwake. You talk, it plans, you say yes, it does the work with a team and reports. It is its own window app, not a terminal screen.

## Where it lives
- Folder `main` inside `Apps/Azaro Zwake`. The old separate Zwake Main folder is retired once this works.
- `/main` or `zwake main` opens `Azaro Zwake Main.exe`. Plain `zwake` stays normal terminal Zwake.
- A standalone window with no console behind it. It opens Azaro Terminal itself for tasks. No PowerShell, no default shell fallback.
- Built the way Azaro Files and Azaro Terminal are (winit, softbuffer, tiny-skia), so it stays light.
- `/view` flips between the interactive window and the terminal look. Click, drag and drop, Ctrl+C and Ctrl+V for big text.
- No character art or character name anywhere in Zwake. The character is its own standalone app.

## What it does
1- You talk about today, tomorrow and the week. It reads your past tasks and how you ask.
2- It says the plan back ("one, two, three, right?"). If you say no it redoes it until you say yes.
3- After yes it opens a Zwake in each folder (for example each university folder), makes the team and the plan, and each agent does its task.
4- Zwake Main checks the result itself and sends bad work back ("not like this, do it better"). You only see the final result.
5- You review, then say good, bad or amazing. That is saved as a reward per model and per kind of job, next to the rubric score. No weights change.
6- Jarvis mode: it notices things on its own, like a new download. It opens the file, works out where it belongs, moves it, and tells you. If unsure it leaves it and says so. It never deletes. Every move has an undo.
7- Project work: you say what you want, it opens the folder and sets everything up.
8- It ignores studying for you and anything only you can do. It reviews your work, matches your voice and spelling, formats to the brief, matches command verbs, and checks sources and citations. It does not hide AI use from detectors.

## Asks first, always
Sending or deleting mail, other people's calendars, spending money, posting, deleting files, anything outside the D drive. Everything it writes goes to D. Sign in keys stay on D, never in chat, never in the repo.

## Build order
1- Window, talk, plan, repeat back, open a Zwake per folder, morning brief, agent cards, review inbox.
2- Good and bad rating feeding the learning, trust that grows per folder.
3- Jarvis watching, starting with downloads and the undo center.
4- Brief reader (deadline, criteria, command verbs into a rubric).
5- Calendar and Gmail, read first, then actions after the repeat back.

## Ideas parked
Voice through Azaro Voice, "while you were away" log, focus mode, cost meter per job.

## Who
Zaid the window and desk, Sara and Z the orchestrator in Zwake's engine, Omar tests and cleanup. File list given before any edit. Nothing committed or pushed.

## Known fixes first
- No default shell fallback, Azaro Terminal only.
- No filter delay on the main window's reply path.
