<!-- Copyright (C) 2026 Joe Giralt -->
<!-- SPDX-License-Identifier: GPL-3.0-or-later -->

# 0367. Bill the sets with the reverb asleep its tail's floor

- **Status:** Accepted (2026-12-02)
- **Deciders:** owner
- **Applies to:** `chimera-engine/src/dsp/fx_bus/awake.rs` (`bus_cost`), `chimera-stm32/src/bench/{fx,pages,rig,stress}.rs`
- **Supersedes in part:** [0361](0361-the-bus-bills-the-effects-awake.md), its table's bills for the four sets with the reverb asleep

## Context
ADR 0361 bills the bus by the set of effects awake, each set at its 0.4 reading and up to 42 more, the margin meant to cover what a reverb at rest after a tail still runs. The 0.4.1 unit (rev V at 480 MHz, bench-stress on main 10b08f49, 2026-12-01) read the bus asleep after a tail at 569, 569 and 570 (`TAIL D0`, `D38`, `D122`) against a bill of 560: the tail leaves 44 to 45 over the bus asleep without one (525). Every other set read at or under its bill: CHO 634, DLY 802, CHO+DLY 915; REV 913, CHO+REV 1,023, DLY+REV 1,208, all 1,248.

The same run's WAKE rows (STILL 559,535, REVS 651,017 of 512,000) read the 36 keys the bench struck in one block, not a wake: those blocks are the note-start bursts, a separate fault.

## Decision
1. `bus_cost` MUST bill none 575, CHO 680, DLY 850 and CHO+DLY 965. The four sets with the reverb awake keep 0361's bills (925, 1,040, 1,225, 1,255).
2. Only none's bill rests on a tail reading (570, rounded up to 575). The other three add the same 45 to a reading without a tail, extrapolated: no row has read those sets after a tail. CHO and DLY add it to their 0.4.1 readings (634, 802); CHO+DLY to 0.4's 920, since 0.4.1's 915 + 45 is 960, 0361's bill unchanged. `TAIL CD` settles it.
3. bench-stress MUST read the three: `TAIL CHO`, `DLY` and `CD` on the BUS AWAKE screen, each set left fed after a tail at DAMP 0.95 (the costliest TAIL row), REV SEND 0. A reading over its bill raises the bill (ADR 0262's rule), in a new ADR.
4. The WAKE rows MUST measure a wake: every Part's keys go down one at a time over the warm blocks, so no key of the pool's fill lands in a timed block (WAKE NOTE's wake is itself a note-on, by design), and the screen's `AT` line gives the timed block each row's worst came in.

## Check
- `sound_bill_test` (`-- --nocapture`) prints every factory Sound's voices by these bills; `bus_awake_test` holds the wakes to them.
- On the unit, bench-stress: `TAIL D0`, `D38`, `D122` at or under 575; `TAIL CHO` under 680, `DLY` under 850, `CD` under 965; WAKE's rows each no more than 1 % over STILL. A row whose `AT` is before its wake (100, REVS 600) has its worst in the background, not the wake: read it with STILL, not as a fault.

## Alternatives considered
- **The reverb billed whenever the delay is fed** (no REV SEND wake): costs two factory ALGO Sounds a voice with their own sends, and six INIT rows their delay-only voice, and the REVS overrun was the strike burst, not the wake.
- **Reverting 0361 for 0.4.1:** loses every voice it gave (46 factory Sounds with their own sends, 58 with the effects off), for an overrun it didn't cause.

## Consequences
- **Voices** (one Part, rev V, QUAD, no ORBIT, by `sound_bill_test`'s room): no factory Sound loses a voice in any column. Of the INIT rows only SYMP (891) loses one, effects off: 8,000 − 24 − 280 − 560 left 7,136, room for 8; any bill over 568 leaves 7, and the reading needs 570. Rev Y not counted.
- DLY's 850 is 802 + 45 + 3; 0.4's DLY reading (806) plus 45 would be 851. `TAIL DLY` settles it.
- The note-start bursts are their own fix; WAKE no longer reads them.
- No bank 1 change.

## Sources
ADR 0214, 0261, 0262, 0343, 0361. Unit log of 2026-12-01 (bench-stress, main 10b08f49). private #504.
