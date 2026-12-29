<!-- Copyright (C) 2026 Joe Giralt -->
<!-- SPDX-License-Identifier: GPL-3.0-or-later -->

# 0417. PRISM's ALL edits every tone, keeping their differences

- **Status:** Proposed (2026-12-24)
- **Deciders:** owner (palette card A), firmware
- **Applies to:** `chimera-core/src/ui/prism/all.rs`, `chimera-core/src/ui/prism/select.rs`, `chimera-core/src/ui/prism/hints.rs`

## Context
PRISM layers four tones. The design spec (2026-12-17) puts ALL after D in the tone select. On any tone page each knob moves that setting on every tone that is on, as the JD-800's palette does. The owner picked palette card A of the mockups on 2026-12-17: the readout is a shift, and four small bars per cell show the tones' values. The spec also said the mod matrix reaches ALL. The owner deferred that on 2026-12-24 (chimera#137).

## Decision
1. A turn on ALL MUST move every tone that is on by the same number of steps, through `UiState::edit_to` (the cells' write), so the Sound reads edited and the voices glide. Tones that are off MUST NOT move.
2. End stops: `all::room` MUST clamp the turn so that no tone that is on passes its spec's minimum or maximum. The first tone to reach an end stops all of them, so the differences between the tones survive any sequence of turns.
3. A choice (an Enum spec or a `Names` format: ON, WAVE, F.MODE, an LFO's SHAPE and KEYTRIG) MUST read `--` (the grid's blank; the value font has no em dash) and ignore turns. Every cell reads `--` when no tone is on.
4. A cell reads the steps moved since ALL was entered on this page (`+12`, `-3`, `+0`). The count resets when ALL is entered, on every page change (`enter_page`), and when the Part's Sound is written by anything but ALL's own turn: a program change, a load, a CC (`all::check`). The focus band's label reads `ALL CUTOFF`.
5. Beside the value, each cell holds one bar per tone that is on, a row a tone in tone order, in the tone's colour (`all::foot`): 3 px tall, `1 + round(norm × 14)` px wide, its left edge at the cell's x + 46, the first bar's top 6 px below the label's baseline and each next one 5 px below it.
6. The hint reads `MIX + -/+ TONE · ALL TONES MOVE`.
7. The mod matrix MUST NOT reach ALL in this release. That is deferred to chimera#137 by the owner's choice.

## Check
`chimera-core/tests/prism_all_test.rs` covers the shift, the end stop and the restore, the no-tone case, the dashes, the page reset, the hint width and the bars. The `prism_all_filter` screen golden covers the drawing.

## Alternatives considered
- **Absolute values:** every tone is set to one value. This flattens the layers, which is the opposite of the palette.
- **Each tone clamped at its own end:** the others carry on. A turn and its reverse would then no longer restore the Sound.
- **Scaling the values (multiplicative):** this does not suit signed settings (PAN, FINE). CUTOFF's octave steps already scale.
- **Card A's `ALL +12` in the focus value:** the cell and the focus band share one text path, and telling them apart costs bank 1 (ADR 0198). The label carries ALL instead.

## Consequences
- **Bank 1:** about +240 B on orbit for the foot call and the reset, within the owner's 1 KB cap for the pictures plan (2026-12-24). Voices are not affected (UI only). The shift adds 26 B of UI RAM.
- **Float rounding:** CUTOFF moves in octave steps, so a turn and its reverse restore it within float rounding, not bit for bit.
- **Glyph revision:** the four-bar cells are wanted in the owner's glyph revision (2026-12-24), and tone A's colour will move off the UI accent. `ui::prism::colour` and `all::foot` are the places to change.

## Sources
- `docs/superpowers/specs/2026-12-17-prism-design.md` (UI section)
- `docs/superpowers/plans/2026-12-24-prism-pictures.md` Task 5
- chimera#137
- ADR 0198
