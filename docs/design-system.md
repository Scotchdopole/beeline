# Beeline — Design System

Status: **approved 2026-12-20.** Interactive mockups: the "Beeline design mockups" canvas (private claude.ai artifact).
Native UI must follow these tokens; new UI reuses them instead of inventing new values.

## Idea

The shortest line from question to answer. White on dark acrylic, so the only colour on screen is the apps' own icons.
Answers (calculation, conversion) appear at the end of the line being typed, not in a separate result card.

## Logo

A magnifier with a honeycomb cell as its lens, one line weight, soft corners. `assets/logo/`: `beeline-icon.svg` (on the dark
tile: program files, website), `beeline-mark.svg` (alone: tray, drawn in `listener.rs` at the size Windows asks for) and
`beeline.ico` (16–256 px; the mark is larger on the tile at 32 px and below). White on dark, never coloured.

## Typeface

Segoe UI Variable (Windows 11 system font, nothing bundled), using its optical sizes:

| Role | Face | Size / weight |
|---|---|---|
| Query field, inline answer | Display | 24 / 400 |
| Calculator result | Display | 48 / 600, tabular figures |
| Result name | Text | 15 / 600 |
| Body, messages, rate line | Text | 14 / 400 |
| Secondary line, captions | Text | 12 / 400 |
| Key hint | Small | 11 / 400 |

## Colour

| Token | Value | Use |
|---|---|---|
| `text.primary` | white 95 % | query, selected row |
| `text.secondary` | white 86 % | result names, body |
| `text.muted` | white 58–62 % | answers, hints, captions (≥ 5.1:1) |
| `surface.acrylic` | live blur + `#1E1E22` at 60 % | panel |
| `surface.solid` | `#1F1F23` | transparency off / unsupported |
| `fill.selected` | white 11 % | selected row |
| `fill.hover` | white 5 % | hovered row |
| `fill.control` | white 8 % (hover 12 %, pressed 18 %) | buttons |
| `fill.key` | white 6 % (hover 12 %, pressed 18 %) | keypad keys, calculator view buttons (from the approved mockup) |
| `fill.key-strong` | white 20 % | the `=` key |
| `fill.fader` | white 28 % (chosen 90 %, muted 8 %, chosen and muted 28 %) | level of a mixer bar |
| `stroke.hairline` | white 8 % | dividers |
| `stroke.edge` | white 10 % | panel border |
| `focus.ring` | white 75 %, 2 px, 1 px offset | keyboard focus |

No accent colour. Errors are expressed with an icon and words, not colour.

## Shape and space

| Token | Value |
|---|---|
| Window radius | 24 px (drawn by Beeline, see ADR-006) |
| Result rows | 16 px (window radius − 8 px list inset) |
| Keypad keys, history items | 14 px |
| Buttons | 12 px |
| Key hints, swatches | 6 px |
| Spacing steps | 2, 6, 8, 12, 16, 24 px |
| Panel width | 680 px |
| Field height / row height | 64 px / 48 px |
| Mixer bar | 52 × 156 px, 16 px radius |
| Text inset (field, messages) | 24 px |
| Elevation | one level: soft window shadow |

## Motion

| Moment | Duration | Easing | What moves |
|---|---|---|---|
| Open | 300 ms | cubic-bezier(.2, .8, .2, 1) | fade in, 4 px lift (no zoom: Slint’s software renderer cannot scale) |
| Close | 180 ms | cubic-bezier(.4, 0, 1, 1) | fade out |
| Typing → results | 0 ms | — | results replace instantly; panel height follows in 200 ms |
| Keyboard selection | 0 ms | — | highlight jumps; mouse hover fades in 160 ms |
| Inline answer | 160 ms | ease-out | fades in; digits update in place |
| Expand to calculator | 400 ms | cubic-bezier(.2, .8, .2, 1) | panel grows down; content fades in over 280 ms after 120 ms |
| Back to search | 320 ms | cubic-bezier(.4, 0, .2, 1) | reverse of expand; expression kept |
| Swap currencies | 240 ms | ease-out | codes and amount cross-fade |
| Loading rates | after 400 ms | — | "Loading rates" text only if the wait is noticeable; no spinner |
| Reduced motion | 0 ms | — | Windows "Animation effects" off → every change instant |

Responsiveness rule: anything that answers typing or keyboard navigation is instant; only appearance changes animate.

## Components

- **Search field row:** magnifier, query (placeholder "Search, calculate or convert"), inline answer `= 250` in `text.muted`, calculator button (only for a valid expression).
- **Result row:** real app icon 28 px, name, optional "Settings" second line; when selected: "Open Enter" hint and, for elevatable apps, a shield button "Run as administrator (Ctrl+Shift+Enter)".
- **Conversion row:** rate line ("1 CZK = 0.0416 USD"), source and date line, Swap button.
- **Message row:** outline icon + one-line title + 12 px explanation. Used for launch failure and missing rates.
- **Calculator view:** back button with Esc hint, keypad toggle, expression field, Copy result, 48 px result, 5 × 4 keypad, History column (220 px) whose items insert their result.
  A long result shrinks (down to 20 px) to fit beside Copy result. Hints ("Can’t divide by zero") use Display 24 / 400 in `text.muted`; 48 px would not fit them. Empty History reads "Press Enter to save a result here."

## Copy rules

Sentence case, plain verbs, no apologies. Errors say what happened and what to do
("Couldn't open Malování — It may have been moved or uninstalled.").
Rates always show their source and date. App names are shown exactly as Windows shows them (often localized).
