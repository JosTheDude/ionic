# Ionic design

**Two charges, two inks.** Ions come in two signs, and so does a day with agents. You are plus, printed in vermilion. Agents are minus, printed in blue. Paper and black do everything else. If something is vermilion or blue, it is somebody's time.

Density says how sure we are: solid is time that is certainly yours, and dither is time that ran without you or was only partly yours. The terminal does the same with `█ ▓ ░ ·`.

| State | Ink |
| --- | --- |
| Working | Vermilion, solid |
| Reviewing | Vermilion, three quarters |
| Agent alone, and every agent lane | Blue, a 2 px checker |
| Unclear | A dotted outline |
| Away | None |

State is always readable without colour, from density and labels.

## What we avoid

Ionic should not be mistaken for another product. So these are out, even where they would look good:

- Funnel Display, Funnel Sans, or any similar wide friendly grotesk
- A blue, violet or indigo page or hero
- A headline on the left with an install box under it and a picture on the right
- A clock, dial or ring as the main picture, or as the logo
- A pixel edge that dissolves one section into the next, and pixel landscapes
- Mascots, and numerals drawn in dots
- Stock phrases such as "focus time" and "see where your time goes"

## The page

- A demo you can drag, explained in plain words
- A live dither field, edge to edge, and a giant wordmark
- Grey paper, one column between hairline rails
- Very large numerals with room around them
- The install command near the top, square controls
- One very large, blunt headline

## The field

The landing picture is an electric field, and it is the example day being played. The plus charge grows while you work, the minus charges while agents run, and the rings are lines of equal potential. Dragging the timeline under it moves the day, the field and the totals together. It is never just decoration: if there is no data to drive a field, don't draw one.

## Mark

"Ionic" has two i's. The first carries a plus, the second a minus. The square mark is those two letters: a solid stem for you and a dithered one for agents, like two bars of a day. Files: `docs/brand/wordmark.svg`, `docs/brand/mark.svg`, `web/public/favicon.svg`. The letters are ink or paper, the charges always keep their colours. Keep one stem of clear space around it.

## Tokens

| Token | Light | Dark |
| --- | --- | --- |
| canvas | `#F1F1F0` | `#0E0E10` |
| surface | `#FAFAF9` | `#161619` |
| sunken | `#E4E4E2` | `#222226` |
| line | `#CFCFCC` | `#35353A` |
| ink | `#141416` | `#F1F1F0` |
| quiet | `#5A5A5F` | `#A3A3A9` |
| plus | `#FF4A1C` | `#FF5B30` |
| minus | `#2B3BF0` | `#6F7DFF` |

Buttons, links and focus rings are ink. Never set small text in vermilion: it is too light on paper.

## Type

- **Special Gothic Expanded** for headings. The landing headline goes up to 116 px.
- **Special Gothic** for reading and for totals, up to 116 px.
- **Martian Mono**, slightly condensed, for anything you operate or measure: navigation, buttons, times, commands.

Sentence case everywhere, no all-caps labels.

## Space and shape

4, 8, 12, 16, 24, 32, 48, 64, 96. Corners are square. Content sits in one 1138 px column between two hairline rails. Data goes in lighter panels that touch both rails. No floating cards and no shadows.

## Motion

120 to 180 ms ease-out on hover and press. The field plays the example day in 48 seconds; it can be paused, and it stops when it is off screen or being dragged. With reduced motion it shows the finished day and still answers to dragging.

## Words

Say "your time" and "agent time". Plain sentences, no exclamation marks, no streaks, ranks or guilt. Say what is stored and what is not. Durations read `2h 32m`.
