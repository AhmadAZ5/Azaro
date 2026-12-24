# Zwake on the phone

## Goal
An APK that reaches Zwake from any network, files both ways and to the agent.

## Steps
1- Tailscale on PC and phone
2- PC never sleeps on charger, pairing link survives restarts, `--remote` starts the bridge
3- Upload to PC inbox or agent inbox, `/send` from PC to phone
4- APK: a WebView around the existing page
5- Test on mobile data, version 0.5.0
6- 0.6.0: adaptive icon, Android 8 to 15, the app updates itself from the PC

## Files to Create
`android/` (manifest, `Main.java`, `build.ps1`)

## Files to Modify
`src/web.rs`, `src/app.rs`, `src/main.rs`, `src/complete.rs`, `src/hq.rs`, `README.md`, Cargo files

## Reusability Notes
The APK only shows the page, so later phone features go in `web.rs`.

## Comments Plan
Saved token, cleaned upload names, upload limit, `/send` refused from the phone.
