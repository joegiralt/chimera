<!-- Copyright (C) 2026 Joe Giralt -->
<!-- SPDX-License-Identifier: GPL-3.0-or-later -->

# 0403. Truncate QUAD's allpass writes while SIZE fades

- **Status:** Proposed (2026-12-12)
- **Deciders:** firmware
- **Applies to:** `chimera-engine/src/dsp/ring.rs` (`Ring::run`, `q_allpass_fixed`), `chimera-engine/src/dsp/fx_bus/awake.rs` (`bus_cost`)
- **Would supersede in part:** [0396](0396-quad-s-allpass-writes-round-above-a-six-lsb-deadband.md) decision 1 (every allpass write rounds from 6 LSB up)

## Context
ADR 0396 left its cost unread. On the unit (rev V at 480 MHz, bench-stress, main d0a53cdc, 2026-12-12) every set with the reverb awake read over its bill (ADR 0361):

| Set awake | Bill | d0a53cdc | Integer rounding | This ADR |
|---|---|---|---|---|
| REV | 925 | 969 | 955 | 913 |
| CHO+REV | 1,040 | 1,076 | 1,063 | 1,023 |
| DLY+REV | 1,225 | 1,259 | 1,246 | 1,205 |
| all | 1,255 | 1,303 | 1,292 | 1,250 |

The bills' worst block has a SIZE crossfade always running (`worst_reverb`). `REV QUAD S`, where no fade runs, read 120 against 118 before 0396: the rounding costs only in the fade's copy of the loop.

## Decision
1. While a SIZE crossfade runs (`XF`), `Ring::run` MUST write the allpass states with `q_trunc_fixed`, as 0.4.0 did. Every other block keeps ADR 0396's `q_allpass_fixed`.
2. `q_allpass_fixed` MUST compile without a float compare or a branch: one convert in half LSBs, a carry from three sign bits, a shift and the clamp. Its output is the float form's, bit for bit.
3. The bus's bills stay as they are.

## Check
- `reverb_test`'s `allpass_writes_are_the_float_forms`: every eighth of an LSB past the i16 range and its neighbouring floats. `a_quiet_send_keeps_its_rt60` holds 0396's tail.
- `reverb_dispatch_test`'s six goldens, whose SIZE steps, pin the fade.
- On the unit, bench-stress: `AWAKE`'s REV, `ASLEEP`'s DLY and CHO and `BUS+V` at or under their bills. No host check reads cycles.

## Alternatives considered
- **Raise the bills** to 960, 1,065, 1,250 and 1,295 (the integer rounding's readings): FIFTH SLIDE, FLUTTER KEYS, VOWEL BUZZ, THROAT SING, NULL CHOIR and NYLON lose a voice each, TUBULAR one with its sends alone (`sound_bill_test`).
- **The integer rounding in the fade too:** still 21 to 37 over.
- **Revert 0396:** QUAD's quiet tails end early again.

## Consequences
- Sound: only a ring whose SIZE has just moved differs. Over `reverb_dispatch_test`'s renders, which step SIZE every 37 blocks, the difference is 66 to 72 dB under the signal (RMS), peak -55.6 dBFS. The tail loses up to half an LSB a write for the fade's 720 ring samples, 30 ms a step. Turning SIZE on a quiet tail shortens it a little, as in 0.4.0.
- Voices: none lost. RAM: none. Flash: no bank 1 growth in any budgeted build (`orbit` 910,116 B).
- Rev Y not read.

## Sources
ADR 0361, 0367, 0396; unit logs of 2026-12-12; private #142.
