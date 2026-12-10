# Azaro Rema Custom Art Placeholder

Use your own drawing and add it here. Drop layered RGBA PNG files in this folder and Zwake will load them automatically for Rema in `/main` and `/wardrobe` (or keep private layers outside git in `azaro-zwake-data/main/maeve/`).

Source of the current local layers in this folder: copied from `Apps/Azaro Zwake/dist/azaro-zwake-data/main/maeve/` (extracted once from the private local archive via `D:\Dev\tools\unpack-maeve.py`). The 18 PNG files stay gitignored via `.gitignore`, and variant looks are kept in their own separate folders so these original layers are never overwritten.

Credit: Layered character rig and wardrobe slot layout inspired by Maeve's Academy (thank you to its creator). Any private game art kept locally is private and not MIT; only this placeholder README is tracked in git.

## Expected layer filenames (RGBA PNG, same canvas size)

1- `back_hair.png`
2- `back_hair_ponytail.png`
3- `body_clothed.png`
4- `body_bare.png` (optional, non-explicit bust layer, off by default)
5- `outfit_og.png`
6- `outfit_worn.png`
7- `head.png`
8- `eyes_open.png`
9- `eyes_half.png`
10- `eyes_blink.png`
11- `brows_neutral.png`
12- `brows_soft.png`
13- `mouth_neutral.png`
14- `mouth_happy.png`
15- `mouth_talk.png`
16- `front_hair.png`
17- `front_hair_b.png`
18- `hat.png`

## Wardrobe slots

1- `Body`: `Clothed`, `Bare`
2- `Hair Style`: `Long`, `Ponytail`, `SideSwept`
3- `Hair Color`: `Copper`, `Auburn`, `Chestnut`, `Blonde`, `Raven`
4- `Outfit`: `Blouse`, `Vest`, `Turtleneck`
5- `Coat`: `Blazer`, `Trench`, `None`
6- `Glasses`: `None`, `Gold`, `Dark`
7- `Pin`: `Yellow`, `Aqua`, `None`
8- `Mood`: `Warm`, `Calm`, `Focused`

Terminal grid size when sampled: `44x52` pixels (`44` columns by `26` half-block rows).
