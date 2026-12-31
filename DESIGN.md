# Ionic design

**One ink. Density is the meaning.** Ionic prints in a single blue. Solid blue is time that is certainly yours. The less ink, the less of you was there. The site, the terminal (`█ ▓ ░ ·`) and the logo all follow this.

| State | Ink |
| --- | --- |
| Working | Solid |
| Reviewing | Three quarters |
| Agent alone, and every agent lane | Half, as a 2 px checker |
| Unclear | A dotted outline |
| Away | None |

There is no second accent colour. State is always readable without colour.

## Mark

A clock ring with a gap, and a hand whose dot has just left through it: a tracked minute, and an ion. The hand and the dot also read as a tilted "i". The files are `docs/brand/mark.svg` and `web/public/favicon.svg`. Use it in blue on paper or white on blue. Keep clear space of one dot around it. Don't rotate it, outline it or split its colours.

## Tokens

| Token | Light | Dark |
| --- | --- | --- |
| canvas | `#F3F5FC` | `#080B1F` |
| surface | `#FFFFFF` | `#0D1230` |
| sunken | `#E8ECFA` | `#151B42` |
| line | `#CCD4F2` | `#262E62` |
| ink | `#0B1240` | `#E6EAFF` |
| quiet | `#4D5786` | `#9AA5DA` |
| blue | `#2036F5` | `#8496FF` |
| sky, the landing ground | `#2036F5` | `#0E1450` |

## Type

- **Funnel Display** for headings (500) and totals (300, up to 104 px). Totals are the loudest thing on any app page.
- **Funnel Sans** for reading.
- **DM Mono** for anything you operate or measure: navigation, buttons, clock times, durations in rows, commands.

Sizes are 13, 14, 16, 20, 28 and 40, plus the fluid headline and totals. Sentence case everywhere, no all-caps labels.

## Space and shape

4, 8, 12, 16, 24, 32, 48, 64, 96. Corners are square. The only round thing is the clock. Content sits in one 1138 px column between two hairline rails. Data goes in white panels that touch both rails. No floating cards and no shadows.

## Motion

120 to 180 ms ease-out on hover and press. The example day fills once in 900 ms. The landing clock turns once a minute and points at the real second; it can be paused, and it stops when it is off screen. With reduced motion nothing moves.

## Words

Say "your time" and "agent time". Plain sentences, no exclamation marks, no streaks, ranks or guilt. Say what is stored and what is not. Durations read `2h 32m`.
