# 0358. Take fourteen jumps a block in VA PHASE

- **Status:** Proposed (2026-11-30)
- **Deciders:** owner (the ear), firmware
- **Amends:** [0160](0160-va-phase-offsets-osc-1-s-phase-by-osc-2.md) points 3 and 8 (`PM_JUMPS` 6)

## Context
PHASE takes each step of a saw or pulse OSC 2 as one jump of OSC 1's read, six a block at most (ADR 0160). Past six the old path aliases worse than none: a pulse over 2.25 kHz or a saw over 4.5 kHz read −11 to −34 dB (private #688). The budget was the bill's: a jump counts about 340 cycles at its dearest wave pair, 41 more for its mark.

## Decision
1. `PM_JUMPS` is 14: a pulse modulator to 5.25 kHz, a saw to 10.5 kHz.
2. Each listing render is given its budget (`VarOsc::list_up_to`). AM keeps its own six (`AM_STEPS`), its renders bit-identical; only AM's six are listed. PHASE finds its marks in `mk` (a pass over the block), so no list and no RAM grows.
3. `COST_PHASE` stays 590. The 0.4 unit's PHASE row at its top voice (an 8.4 kHz saw OSC 2, six jumps full) reads 686 a voice against a bill of 751; the eight more count 47.6 on the release ELF (ADR 0118 point 9): 734, and the pass over the marks 6.4: 740. `sound_bill_test` takes 740. The unit has not read it.

## Alternatives considered
- **A cheaper jump** (inlined, or its two evaluations shared). Not needed for this budget; the jump is out of line so the loop's way without one stays as it was.
- **No cap.** A pulse at the 0.45 ceiling steps 58 times a block, about 345 cycles a sample.

## Consequences
- Worst alias over the cells from 6 to 14 steps a block (C6 and C7, carriers at all four anchors, BLEND ¼, ½ and 1): −40.8 dB (from −11.7 to −34.3). Past 14 the old path and its alias stay.
- No voice is lost in any room.

## Sources
- ADR 0160, 0343; Välimäki & Huovilainen 2007 (polyBLEP).
