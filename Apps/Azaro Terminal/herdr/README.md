# Azaro mods for the Herdr app

Small add-ons for the [Herdr app](https://github.com/herdrdev/herdr-app), kept here so the source stays in this repo. Herdr is a separate project under Apache 2.0, and none of its code is copied here

## One click install

`setup/build.cmd` builds `Azaro Herdr Setup.exe` (about 12 KB) into `Apps/Azaro Terminal` with the C# compiler that ships with Windows. Run it with Herdr installed: it makes the `azaro` layout if missing (Herdr must be open for that), copies the mod and theme, sets the theme and checks the mod. It keeps the old layout as `azaro.json.bak`. The exe is unsigned, so other PCs show a SmartScreen warning

## azaro-usage

A bottom bar with whole PC CPU, RAM and NVIDIA GPU usage, read every 5 seconds while the window is visible. Windows only. The Intel GPU is not shown

Status: works in Herdr app 0.1.18 on Windows. Its memory and battery cost are not measured yet

To install:

1- copy a shipped layout, because Herdr replaces its own layouts on every start: `herdr-app do layout.clone '{"name":"main","as":"azaro"}'`

2- copy `mods/azaro-usage` into the `mods` folder of your Herdr app home. Herdr added the bar to the copied layout by itself, so don't add it by hand or you get two

3- run `herdr-app check` on that copy

## azaro theme

Black Herdr theme from the [Azaro colours](../../../brand/palette.md). Status colours come from it in every shipped mod: blocked yellow, working aqua, done green

To install: copy `themes/azaro.json` into the `themes` folder of your Herdr app home and set `"theme": "azaro"` on the root of your layout

## Check

`node check-usage.mjs` tests the parsers. Add `--live` to read this PC

## Not built yet

A full ring around a blocked pane. The pane frame has only one focus colour, nothing per status, so this needs a fork
