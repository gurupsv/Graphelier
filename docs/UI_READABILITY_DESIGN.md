# UI readability: fonts, headings, dividers

Status: phases 1 and 2 implemented; phase 3 proposed. "Today" below describes the app before phase 1. Phase 2 also
bundles Inter Bold and IBM Plex Mono Medium and SemiBold, about 2 MB in all.

## What is on screen today

| | Today | Where |
| --- | --- | --- |
| UI font | **Ubuntu Light** (egui's bundled default); Hack for monospace | `theme::install_fonts` |
| Weights | one; Semi and Bold are faked by drawing the text again slightly shifted | `theme::text` |
| Section heading | 10 pt, uppercase, muted grey, light weight | `ui_kit::section` |
| Field label / body / hint | 11.5 / 11-12 / 11 pt | `ui_kit`, panels |
| Divider | 1 px `#E7E4ED` on white, contrast **1.26:1** (dark: `#343140`, 1.36:1) | `ui_kit::separator` |

Why headings look like plain text: they are *smaller* than the text under them, and use the hint colour. The
`.strong()` call on them does nothing, because egui's `strong` only changes the colour and `.color(..)` overrides it.
So no widget built with `RichText` is ever bold, including `ui_kit::label` and buttons.

## Plan

Three phases, each usable on its own, in this order.

### 1. Headings and dividers (no new files)

* `ui_kit::section`: 14 pt, `ink`, sentence case ("Shared instructions"), 4 pt below. Until phase 2 there is no real
  bold, so size and colour carry it.
* New `ui_kit::section_header` for the folding sections ("Tools for agents", "Generated Python") so they match.
* New colour token `divider`: light `#CBC6D6` (1.67:1), dark `#4D4960` (1.99:1). `ui_kit::separator` uses it, with
  14 pt above and 8 pt below instead of 4 / 4.
* The lines between the main panels (top bar, tabs, library, inspector, status bar) use `divider` too. Card and field
  outlines keep `border`, so sections stand out from boxes.

This covers State & tools, Settings, Profiles, tool library, team sharing and the inspector, which share `ui_kit`.

### 2. A readable font

* Bundle **Inter** (Regular, Medium, SemiBold) and **IBM Plex Mono** (Regular), the fonts the Figma design uses. Both are
  OFL; the files and licences go in `assets/fonts/` and are embedded with `include_bytes!`. About 1 MB more binary, no
  new crate.
* `install_fonts`: Inter first in Proportional, Plex Mono first in Monospace; the current fonts stay as fallbacks, so
  no symbol is lost. Add families `medium` and `semibold`.
* `theme::text`: map `W` to those families and remove the overdraw.
* Headings and labels in `ui_kit` use SemiBold / Medium.

Inter is wider than Ubuntu Light, and much of the app is painted at fixed positions, so expect clipping or overlaps.
`ui_tests::no_screen_paints_text_over_text` finds overlaps; clipped text needs a look by eye.

### 3. A type scale

Put the sizes in `theme.rs` and replace the literals:

| Role | Now | Proposed |
| --- | --- | --- |
| Page title | 22 | 22 |
| Section heading | 10 | 14 SemiBold |
| Field label | 11.5 | 12.5 Medium |
| Body and fields | 12 | 13 |
| Hint | 11 | 12, muted |
| Smallest (tags, chips) | 10 | 11 |

Hints are long paragraphs: also cap their width at about 620 px.

## Not included

* Field outlines are as faint as the dividers are now. Raising them to 3:1 (WCAG 1.4.11) changes the look of every
  form; decide after phase 1.
* A text-size setting.

## Done when

* `cargo test` and `cargo clippy --all-targets` are clean.
* State & tools, Settings, inspector, canvas, Run tab and Run viewer are checked by eye in light and dark.
* `docs/agents/ui.md`, `docs/agents/gaps.md` and the README "stand-ins" note are updated (phase 2).
