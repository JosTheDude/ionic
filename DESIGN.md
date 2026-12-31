# Ionic design

**Two charges, two inks.** Ions come in two signs, and so does a day with agents. You are plus, printed in vermilion. Agents are minus, printed in blue. Paper and black do everything else. If something is vermilion or blue, it is somebody's time.

Density says how sure we are: solid is time that is certainly yours, and dither is time that ran without you or was only partly yours. The terminal does the same with `█ ▓ ░ ·`.

| State | Ink |
| --- | --- |
| Working | Vermilion, solid |
| Reviewing | Vermilion, three quarters |
| Agent alone, and every agent lane | Blue, a 2 px checker |
| You and agents together on the private dashboard | Vermilion overprinted with a 2 px square every 4 px, blue on light paper and canvas black in dark mode |
| Unclear | A dotted outline |
| Away | None |

State is always readable without colour, from density and labels. On phones the signed lane names move above the timeline in lane order. Clock labels thin out with the width of the chart.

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

The landing picture plays the example day. A plus stands for you and a minus for each project with agent time. The signs are cut out of the cores in paper. Each charge grows from a small base with the square root of time spent, scaled against the larger final total. The dithered lines fan out from the charges. Each ink advances with its lane's accumulated minutes, so returning to a minute restores the same picture. The agent readout uses the merged lane, even when projects overlap. Only draw a field when there is data to drive it.

## Reading the app

The private day and week dashboards divide recorded time into only you, you and agents together, and agents without you. Each slice occupies one place in the bar. Omit empty parts. Each duration rounds down independently to whole minutes. Never show overlap on public profiles or their previews.

Project bars in settings share a scale across both lanes and all projects. Sign-in shows how the example laptop and server lanes merge into one day.

## Mark

"Ionic" has two i's. The first carries a plus, the second a minus. The square mark is those two letters: a solid stem for you and a dithered one for agents, like two bars of a day. Files: `docs/brand/wordmark.svg`, `docs/brand/mark.svg`, `web/public/favicon.svg`. The letters are ink or paper, the charges always keep their colours. Keep one stem of clear space around it. Use the same plus and minus shapes beside lane names, readouts and totals. Use swatches where the fill needs a key.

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
- **Special Gothic** for reading and for totals, up to 112 px.
- **Martian Mono**, slightly condensed, for anything you operate or measure: navigation, buttons, times, commands.

Sentence case everywhere, no all-caps labels.

## Space and shape

4, 8, 12, 16, 24, 32, 48, 64, 96. Corners are square. Content sits in one 1138 px column between two hairline rails. Data goes in lighter panels that touch both rails. Adjacent panels share a single hairline. The sign-in example and welcome preview sit inside their own column, with a hairline around the example to distinguish sample data from account controls. No shadows.

## Motion

Things move because someone did something. 120 to 180 ms ease-out on hover and press, up to 260 ms where a sign turns.

- **The signs are the characters.** The wordmark's plus and minus turn on hover. Switches are a minus when off and a plus when on. Copying throws off a few pluses, and so does switching something on. Switching it off drops minuses.
- **Dither rises under a button**, plus ink for the main action and minus ink for the rest.
- **The field stays calm.** Nothing orbits or streams. The lines move only because the charges grow, the day plays once in a minute, and then it rests on the finished day. Dragging or using the range keys pauses it. It stops when both the field and timeline are off screen.
- **The pointer is one more plus.** It bends the lines around itself, more while pressed. Touch leaves the field alone so the page can scroll.
- **A total counts up only when it really grew**, after a sync. Never on page load.

Reduced motion turns all of this off and shows the finished day with manual controls.

## Words

Say "your time" and "agent time". On public profiles and the welcome preview, use "Own time" because the reader may be someone else. Plain sentences, no exclamation marks, no streaks, ranks or guilt. Say what is stored and what is not. Durations read `2h 32m`.
