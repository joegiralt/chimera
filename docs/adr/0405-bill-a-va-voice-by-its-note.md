<!-- Copyright (C) 2026 Joe Giralt -->
<!-- SPDX-License-Identifier: GPL-3.0-or-later -->

# 0405. Bill a VA voice by its note

- **Status:** Proposed (2026-12-14)
- **Deciders:** owner (12 voices, phase 3, lever V3 and its bank 1 growth), firmware (the bands)
- **Applies to:** `chimera-engine/src/dsp/va/climb.rs`, `chimera-engine/src/dsp/va/mod.rs` (`VaEngine::mode_cost`), `chimera-engine/src/dsp/voice/cost.rs` (`HighNote`), `chimera-engine/src/instrument/steal.rs`
- **Would supersede in part:** [0218](0218-bills-follow-the-0-3-readings-both-ways.md) and [0343](0343-bills-from-the-0-4-unit-at-twelve-voices-each-part-billed-and-an-80-percent-share.md) (each VA MODE billed at its worst voice, whatever its note)

## Context
A VA oscillator's corrections come once a wrap, so a voice costs more the higher it plays. Each MODE was billed at its top voice (ADR 0218): every bass note paid for note 120. The 0.4.1 unit read each MODE off WAVE's anchors, twelve voices a semitone apart from notes 48, 72, 96, 108 and 116 (rev V at 480 MHz, 2026-12-14; ROUTING bench `VA MODE`). MIX reads 549, 568, 576, 610 and 625; SOFT SYNC 570 to 704. A formant Sound's spans are already billed by the note through `HighNote` (ADR 0131).

## Decision
1. `VaEngine::mode_cost` MUST bill a MODE at its lowest notes: its top voice's bill (`top_cost`, unchanged) less its climb to the top band.
2. `HighNote` MUST add a VA voice's climb for the band its pitch can reach, at note-on and at every re-bill, with no recost work of its own billed. The bands' tops are the rows' highest notes: 59, 83, 107, 119, and up.
3. The reach is the note with the PITCH offset, TUNING (up only), its key's offset in the Part's tuning table (Scala or MTS, up only, read again at each re-bill), the bend's range, every PITCH route at full swing, the higher oscillator's CRSE and FINE, and a glide steal's start. A route into an oscillator's CRSE or FINE MUST bill the top band (`Reach::VaAnywhere`).
4. The climbs, cycles a sample over the lowest band (`Climb::of`): each row's costliest added voice over the row from note 48's, rounded up to 5.

| MODE | to 83 | to 107 | to 119 | above |
|---|---|---|---|---|
| MIX | 15 | 35 | 55 | 75 |
| SYNC | 15 | 35 | 65 | 85 |
| RING | 15 | 30 | 65 | 70 |
| XOR | 20 | 20 | 45 | 80 |
| BITS | 15 | 25 | 65 | 80 |
| FM | 30 | 65 | 90 | 105 |
| LOOPFM | 10 | 20 | 25 | 25 |
| AM | 25 | 65 | 80 | 120 |
| MAX | 20 | 30 | 55 | 80 |
| SOFT SYNC | 15 | 45 | 110 | 140 |
| PHASE | 25 | 40 | 80 | 100 |

5. A held note still playing another MODE than the stored one MUST bill the playing MODE's top voice (`held_model_extra`).

## Check
`sound_bill_test::va_rows_are_billed_at_or_over_their_readings_by_note` holds every MODE's five rows to their readings. `cost_test::va` pins the bands, the reach, a 7-EDO key and a held MODE.

## Alternatives considered
- **MIX alone.** The other MODEs climb as much or more, and factory Sounds play them.
- **A line in the note, not bands.** The rows are five points; between them a line bills under a step.
- **The term in bank 2.** `HighNote` is admission's, bank 1's, and the owner approved the growth.

## Consequences
- The bench's VA voice (MIX) bills 566 to note 59, 581 to 83, 601 to 107, 621 to 119 and 641 above, with ADR 0404's ENV credit; 671 before. On the unit INIT VA holds 10 of twelve keys from 48 to 70 at 80 % load, with no overrun or shed; main holds 8.
- A start books its MODE's climb to the top band with its bill (ADR 0404 decision 6).
- Of 31 factory VA Sounds 17 gain a voice at their lowest notes (the median goes from 7 to 8).
- Bank 1 +1,608 B with ADR 0404's share (ORBIT set 910,112 to 911,720; 5,784 B left under the line), `tools/bank1-budget.txt` raised under this ADR. Rev Y not measured.
- The voices a Part shows before a note plays are its lowest notes'.

## Sources
ADR 0131, 0218, 0262, 0343, 0404. `chimera-releases#36`, `chimera#329`.
