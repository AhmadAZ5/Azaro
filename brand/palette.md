# Azaro colours

| Name | Hex | Contrast on black | Contrast on white |
|---|---|---|---|
| Azaro yellow | `#FFF601` | 18.4:1 | 1.1:1 |
| Azaro aqua | `#00F1E7` | 14.7:1 | 1.4:1 |

Black is the main background for both colours. On white, use the black logo

Don't use either colour for text or thin lines on white. Yellow against aqua is about 1.25:1, so don't rely on those two alone to tell things apart

Logo status: the logo is pixel art made from k3 kufi: italic AZ, kufi aro, red dissolve with a thin line (italic 4 in `logo-drafts/compare-final.png`). Every size and file type is in `brand/logo`. No dot above the Z

Red `#FF4D5E` is used in the logo only for the dissolve pixels

Shaped app icons also use two shades for edges and shadows: dark aqua `#00A8A2` and dark yellow `#D9A400`. Icons only, never text. The Files icon bevel adds light yellow `#FFFB8F` and darker yellow `#A87B00`. The Reader icon uses those two plus light aqua `#A0FFF9` and darker aqua `#00706C`. The Voice bars use the yellow bevel shades with light and dark aqua

## App and terminal palette

Used first in the Herdr theme (`Apps/Azaro Terminal/herdr/themes/azaro.json`). `node brand/check-contrast.mjs` checks every text colour is at least 4.5:1 on black

| Role | Hex |
|---|---|
| background | `#000000` |
| chrome (sidebars, bars) | `#0B0B0B` |
| surface | `#121212` |
| border | `#262626` |
| selection | `#2B2B2B` |
| text | `#EDEDED` |
| muted text | `#9A9A9A` |
| accent, buttons, cursor | yellow, with black text on it |
| red | `#FF4D5E` |
| green | `#3DFF7A` |
| blue | `#4D9DFF` |
| magenta | `#FF5CF0` |
| grey (comments) | `#767676` |

## Agent status

1- blocked: yellow, the strongest colour, it needs you
2- working: aqua
3- done: green
4- idle: grey

Blocked and working are too close to tell apart by colour, so they also differ by shape: a "Needs you" label vs a spinner
