<!-- Copyright (C) 2026 Joe Giralt -->
<!-- SPDX-License-Identifier: GPL-3.0-or-later -->

# 0379. Bill a DRUM hit at its own machine in the onset model

- **Status:** Accepted (2026-12-04)
- **Deciders:** owner (chose "bill drum hits by what they cost" and approved merging this billing fix, 2026-12-04), firmware
- **Applies to:** `chimera-engine/src/instrument/onsets.rs` (`onset_in`, `DRUM_START`)
- **Supersedes in part:** [0366](0366-a-blocks-live-note-ons-start-as-its-room-allows.md) decision 2 (a DRUM note's bill, its start cost, and the block's first note-on always playing, for a hit beside a fade)

## Context
The owner asked to give drums more room (2026-12-04). Pads 1–12 struck together, a block apart from nothing, through `strike_burst_test`'s model (budgets from `SampleBudget::for_cpu`):

- INIT's kit has 8 voice groups (ADR 0280), so at most 8 hits sound. Rev V sounded 7, rev Y 6: the CPU budget is the limit, not the pool.
- `onset_in` billed every DRUM note at its Part's `PartBill::whole`, the kit's costliest bill (INIT: 2,985, IMPULSE floored and swept). ADR 0287 says no DRUM admission reads that bound; `drum_on` admits a hit at its own machine (675–1,555 on INIT). Past the budget the bookings stood, so later hits were billed their start alone. Peaks: INIT 105.4 % (rev V) and 140.1 % (rev Y), no chokes 100.8 % and 110.9 %.
- Every block still over its deadline once hits were billed their own held a choke or CUT victim fading: the voice bills its whole cost for `Voice::FADE`, two blocks. `sounding_cost` already counts it; the block's first note-on played over it anyway.
- A DRUM start was billed ALGO's `START`, 175, never fitted. The host times 8 DRUM starts at 1.3× ALGO's, and the host compresses the engines' differences (VA: 0.80 on the host, 0.40 on the unit).
- The machine bills are ADR 0274's `load_pct` averages × 1.1 − 83, never re-read with ADR 0262's worst-marginal-block method or at twelve voices; ADR 0343 re-read ALGO, MODAL and VA only.

Source: the drum-room report's probe on `ef538be1` (2026-12-04), reproduced by this decision's test. All modelled, none read on the unit.

## Decision
1. `onset_in` MUST book a DRUM note at its own pad's hit, `PartBill::hit(HitKernel::Sounding(DrumHit::bill))`, the bill `drum_on` admits, never `PartBill::whole`. A NONE pad MUST book and start nothing.
2. A hit's booking MUST always be added to the block's, never dropped past the budget as a synth note's is: what it chokes, CUTs or steals fades beside it.
3. A DRUM hit that is its block's first heard note-on MUST wait when it takes the model past `ONSET_PERCENT` while a voice of its Part fades from a choke or CUT (`VoiceSlot::dying`; a steal inside the Part rebooks its slot, not dying, and isn't seen). Another Part's fade MUST NOT hold it. The fade frees its room within two blocks. A program change on its channel and `WAIT_CAP` still let it play. Every other first note-on plays as ADR 0366 says.
4. A DRUM start MUST bill `DRUM_START`, its own constant: 175, ALGO's, until a unit session fits it on rev V with ADR 0366's burst method (marked `UNIT-FIT` in `onsets.rs`).
5. Admission's fit (`Allocator::pick_where`, `live_cost`) MUST NOT count a choke or CUT victim's fade under this decision. Counted there, the burst lost hits (rev V the SNARE, rev Y the open HAT): a sound change, in bank 1. It is the owner's call (the report's option 3).

## Check
`chimera-core/tests/strike_burst_test.rs`:
- `a_drum_burst_is_paced_by_its_hits`: INIT and no-choke kits on rev V and rev Y. Each peak within 0.5 points of the table below, at most one block past its deadline, all 12 hits taken, and on rev V each choke group's last pad sounding. Billing at `whole` again fails it (INIT rev V 105.4 %); dropping point 3 fails it (97.7 %, and rev Y's 107 % block).
- `a_drum_burst_keeps_its_order` publishes INIT's kit (it published none, so only 2 hits sounded).

`a_fade_in_another_part_never_holds_a_hit` holds point 3's own-Part scan. Point 4 is a rename at the same value: no test can tell.

## Alternatives considered
- **Count the fade in admission** (point 5): fewer hits.
- **Cheaper kernels, sound-identical** (the report's option 2): yield unknown until profiled; the next step if rev Y must reach 8.
- **A cycle reserve, or 12 groups:** cycles are the limit; 12 groups need 1.65–2× the room.

## Consequences
- Peaks (worst block of the burst, model):

  | Kit | Rev V | Rev Y |
  |---|---|---|
  | INIT, before | 105.4 % | 140.1 % |
  | INIT, after | 99.5 % (the block `WAIT_CAP` lets go) | 113.4 % (the same) |
  | No chokes, before | 100.8 % | 110.9 % |
  | No chokes, after | 90.0 % | 91.5 % |

  Point 3 moves INIT's over-budget blocks into the cap's block: rev Y's block 3 (107.0 %) is gone and the cap's block rises 2.1 points. Rev Y's block after it reads 98.2 %, the second fade block of the cap block's steals.
- A hit `drum_on` later refuses still counts its booking for the rest of its block (point 2): the model errs high, the safe side, and `WAIT_CAP` bounds the wait it adds.
- Hits sounding are unchanged (rev V 7 of 8, rev Y 6 of 8); only starts move, by up to `WAIT_CAP`. Renders are bit-identical: no golden drives the onset model.
- The drum-machine stealing rule that followed this report (ADR 0380, branch `drum-room-041`) is held by the owner until cheaper drum lines are researched (2026-12-04).
- Synth Parts are untouched. Bank 1 over `03c4b85e`'s lines: default −56 B, ORBIT and ORBIT with the USB config writer −48 B, bank2-gate −56 B; the bench sets −160 to +24 B (non-shipping, within ADR 0198's 64 B). Bank 2: +128 B on default, ORBIT and bank2-gate. Every line is set to its measurement.
- **Owed on the unit (rev V):** the DRUM start (point 4). And each `Machine::cost` re-read with ADR 0262's worst-marginal-block method at twelve voices, as ADR 0343 read the synth engines, to replace ADR 0274's averaged readings (whether to keep its 10 % margin is the owner's call; until then the constants stand; a decision of its own when the readings exist). The report models 8 of 8 groups on rev V if the readings land at their values without the 10 %. Rev Y stays modelled. An ORBIT-and-kit burst test is still owed.

## Sources
ADR 0262, 0274, 0280, 0287, 0343, 0366. The drum-room report and its probe (2026-12-04, on `ef538be1`).
