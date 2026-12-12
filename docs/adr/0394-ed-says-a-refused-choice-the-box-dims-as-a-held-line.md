<!-- Copyright (C) 2026 Joe Giralt -->
<!-- SPDX-License-Identifier: GPL-3.0-or-later -->

# 0394. `ed` says a refused choice the box dims as a `held` line

- **Status:** Proposed (2026-12-11)
- **Deciders:** firmware (private #1002, the dimmed-values point)
- **Applies to:** `chimera-core/src/console/ed/value.rs` (`reading`, `dimmed`, `line`), `chimera-core/src/console/ed/since/walk.rs`, `chimera-core/src/console/ed/since.rs` (`Bits::held`); the editor's `Protocol.elm`

## Context
A turn onto a choice the box refuses (ADR 0151: a WAVE or ALG A/B past the formant budget, a TAPE MODEL or DIRECTION a streamed source can't play, a CHOKE making a 9th group, a MAX VOICES or RESERVE) lands on it: the cell shows it dimmed, the focus band says why, and nothing is stored. `ed get` and `ed since` said only the stored value, so the editor showed the old choice where the box showed the refused one.

## Decision
1. Where the box dims a refused choice in a cell (`UiState::held_choice`: the focused cell, on the shown Part, a CHOKE on its pad), `ed get` and `ed since` MUST follow that cell's `val` line with `held <addr> <normalized> "<text>"`: the choice's place and the box's text for it.
2. The `val` line MUST stay the stored value: the refused choice is never stored, and ADR 0392's round trip holds.
3. `ed since` MUST tell a hold that comes or goes as a change of the cell: its compared bits are the held code while it shows (`Bits::held`, a NaN no stored value is).
4. `PROTOCOL` stays 4: the line is an addition, and the editor that reads it MUST ship in the same release.

## Check
`console_ed_engines_test` (`a_dimmed_choice_is_said_as_held`).

## Alternatives considered
- **Print the held choice in the `val` line:** the editor would mirror a value the unit doesn't hold; `ed set` of it would store what the box refused.
- **A sixth word on `val`:** the editor reads `val` as exactly five words; old editors would drop every value.
- **Bump `PROTOCOL`:** locks the released editor out of every unit, not only out of the held cells.

## Consequences
- The editor (chimera-releases `editor/src/Protocol.elm`, `Model.elm`) needs a `held` answer line and a dimmed state for its cell, cleared by the next `val` for that cell with no `held` after. The released editor reads `held` as `Unknown` and shows each as THE UNIT SAID A LINE THIS EDITOR CAN'T READ; its values stay right.
- Each `ed since` walk calls `held_choice` once; bank 2 only, never in audio. Not measured.

## Sources
ADR 0151, ADR 0276, ADR 0297, ADR 0392; private #1002.
