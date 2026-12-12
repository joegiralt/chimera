<!-- Copyright (C) 2026 Joe Giralt -->
<!-- SPDX-License-Identifier: GPL-3.0-or-later -->

# 0399. CLASSIC LFOs apply OFST again

- **Status:** Proposed (2026-12-11)
- **Deciders:** owner (asked for OFST to work if it costs no bank-1 byte), firmware
- **Applies to:** `chimera-engine/src/dsp/lfo.rs` (`Lfo::process`, `LfoParams::offset`)
- **Would supersede in part:** [0036](0036-cascadia-style-modulators.md), its LFO slots line ("OFFSET stored but no longer applied")

## Context
ADR 0036 kept OFFSET stored but stopped applying it: a constant on a source only shifts its destination, and no Sound set it. The LFO page dropped the cell (ADR 0177), but OFST stayed a CC and NRPN target (LFO n param 5) in the guides' charts, so a mapped knob did nothing (private #917).

## Decision
1. `Lfo::process` MUST add `LfoParams::offset` after DEPTH and clamp the sum to ±1: `clamp(raw · DEPTH + OFST, −1, 1)`. CLASSIC only; FUNC is unchanged.
2. OFST stays off the LFO page (ADR 0177); CC, NRPN and MIDI MAP reach it.
3. OFST MUST ease as a knob does (`Smoothing::KNOB`, was `Unheard`): a jump from −1 to +1 never clicks.
4. OFST 0 (the default, and every factory Sound) plays as before, bit for bit.

## Check
`chimera-core/tests/lfo_test.rs` `lfo_offset_shifts_the_output` (it replaces `lfo_offset_is_not_applied`; `lfo_slot_test`'s `offset_is_no_longer_applied` goes, both asserted ADR 0036's rule). `param_declarations_test` (OFST is heard, so not `Unheard`) and `param_sweep_test` (no click on an OFST jump). Goldens at OFST 0 unchanged (`just test`).

## Alternatives considered
- **Drop OFST as a CC and NRPN target:** removes a control stock PreenFM3 has (private #301) and saves no byte.
- **Apply it to FUNC too:** FUNC has no DEPTH and its own forms; left for the 0.5 parity work.
- **Put OFST back on the page:** TYPE took its cell (ADR 0177); a page change is its own decision.

## Consequences
- Bank 1, measured with this PR (`just bank-measure`, 2026-12-12): +128 B on `orbit` and `orbit,usb-config-writer` against main after #87, #88 and #91 (+160 before them; +216 on `bench-orbit`, now under its line). Of the growth, about 128 B is OFST (the add is free; the three OFST knobs' entries in `dsp::knobs::KNOBS` and their reads are not) and about 32 B is TONE TOM's 3 to 12 kHz noise clamp (chimera-releases#25). Bank 1 is frozen (ADR 0198); the owner approved the raise on 2026-12-12.
- Per Part: three more eased knobs a block (`Knobs`), and one add a block per CLASSIC LFO: no per-voice bill.
- An old Sound with OFST set (none in the factory library) now shifts its routes.
- LFO RATE as a matrix destination, the other half of private #917, stays open.

## Sources
ADR 0036, ADR 0177; private #917; `docs/superpowers/specs/2026-09-27-filter-routing-design.md` § LFO slots.
