<!-- Copyright (C) 2026 Joe Giralt -->
<!-- SPDX-License-Identifier: GPL-3.0-or-later -->

# 0404. Credit a voice's bill for the stages its Sound skips

- **Status:** Proposed (2026-12-14)
- **Deciders:** owner (12 voices, phase 3: lower the bills to what the unit reads, sound-identical only), firmware (the terms)
- **Applies to:** `chimera-engine/src/dsp/voice/gate/kern/credit.rs`, `chimera-engine/src/dsp/voice/gate.rs` (`GateCost`), `chimera-engine/src/dsp/voice/cost.rs` (`Voice::cost`, `Voice::start_slack`), `chimera-engine/src/instrument/onsets.rs`, `chimera-desktop/tests/sound_bill_test.rs`
- **Would supersede in part:** [0362](0362-sound-identical-loops-for-sines-envelope-b-and-the-open-filter.md) (its bills wait for rows), [0373](0373-run-no-env-or-lfo-that-no-route-reads.md) decision 3, [0374](0374-clean-lp4s-cascade-idles-while-fully-open.md) decision 4 (the figure)

## Context
ADR 0362, 0373, 0374 and 0375 made a voice run only what its Sound reads and left every bill where ADR 0343 put it, waiting for unit rows. The rows were read on the 0.4.1 unit (rev V at 480 MHz, 12 voices, 2026-12-14, 901b722b with this ADR's rows; ROUTING and ALGO benches). A bare 1 OP voice reads 333 against a bill of 513, but the gain is not a constant a base term can drop: with all six modulators read, CLEAN's cascade run and five silent operators prepared (`1 OP FULL`) the same voice reads 563. Rows that skip nothing sit near their bills: SEM 449 of 523, 3 ENV RD 444 of 535, LP24 HOT 468 of 548.

Bank 1 is frozen (ADR 0198) and holds every bill.

## Decision
1. A voice's bill MUST be its terms' sum (ADR 0343), less a credit for each stage its Sound and routes keep from running. The credits are bank 2's (`Credit::of`), taken where the gate's bill already crosses the door (`GateDoor::cost`); with the door closed a voice bills whole.
2. The credits, cycles a sample, each at or under what its row pair reads the stage saves and under what every row it applies to leaves over its reading:

| Stage skipped | Credit | Row pair (W; top voice) |
|---|---|---|
| An ENV slot no route names (ADR 0373) | ALGO 15, VA 10 | (3 ENV RD − 3 VEL RD) / 3: 25; 26 |
| CLEAN LP4 at rest fully open: no route, tap or FB on FREQ or Q (ADR 0374) | ALGO 65 | LP4 10K − 1 OP: 76; 69 |
| A sounding sine operator while every sounding table is a sine (ADR 0362) | ALGO 15 | (A16+17 − A16+17 S) / 6: 15 |
| ENV type B in ENV mode on the VCA (ADR 0362) | ALGO 30 | B GLIDE − B CURVE: 48; 34 |

3. An unread LFO MUST NOT be credited: the LFO page runs its Part's LFOs for the playhead. MODAL, TAPE and DRUM MUST NOT be credited: no row of theirs reads a stage both ways, and MODAL holds 12 voices already.
4. A silent operator's prep (ADR 0375) is not credited: with the ENV term at 15, SEM, HOT RES and LP24 HOT leave no room for it.
5. A credit is read from the Sound and its routes, as the bill is. A skip a voice's own state holds off for a few blocks is the UI share's (ADR 0262 point 4).
6. ADR 0366's start costs were fitted over the whole bills. `onset_in` MUST add what a note's bill has come down (`Voice::start_slack`: its credits, and on VA its MODE's climb to the top band, ADR 0405) to the block's starts wherever it books the bill, and MUST NOT where the note steals.
7. `sound_bill_test` keeps its 0.4 model and takes off what each skipped stage saves, read from the Sound, not from the credits.

## Check
`credit_test` pins each credit. `sound_bill_test::every_factory_sound_is_billed_at_or_over_its_reading` fails a credit over its stage's saving; `routing_rows_are_billed_at_or_over_their_readings` holds twelve credited rows to their readings. `cost_test` sums the terms with the credits forced off (`Skip::Credits`). `strike_burst_test::the_model_reads_the_units_bursts` holds the paced model to ADR 0366's unit bursts.

## Alternatives considered
- **Lower `COST_BASE`, `CHAIN_COST` or `ModRouting::BASE`.** A constant cut is under-billed wherever the stages run: the rows that run them had 74 to 91 over their readings at ADR 0343's bills.
- **Rebuild the model from the bare voice.** Stage costs read one at a time don't add: six modulators on six destinations read 119 (ALGO) and 130 (VA) together, 190 summed. Such a model flags 28 factory Sounds whose bills did not move.
- **The credits in bank 1.** About 1 KB against 6.9 KB left under the ORBIT line.
- **Credit the unread LFOs** (11 each). 33 a voice unbilled while the LFO page is up.
- **The slack on every start, steals too.** The model then paces a re-struck chord a key a block until the cap lets the rest go at once: the unit shed 5 voices over six 14-key bursts on INIT ALGO (98 %). **No slack.** The model reads a start under the unit and lets too many go in a block.

## Consequences
- Bills, before and after: 1 OP 513 to 403; INIT ALGO 795 to 640 (8 to 10 voices with every effect awake); a six-sine Sound 903 to 703. Of 59 factory ALGO Sounds 31 gain a voice or more with every effect awake; the median goes from 6 to 7. A Sound that reads its ENVs, routes its filter and plays no sine keeps its bill: the earlier ADRs saved it nothing.
- Bursts on the unit (shipping image, 14 keys in one write, six times over what rings, then 8 to 14 from silence): INIT ALGO peaks 82 % with 10 voices (main 78 % with 8), INIT VA 93 % with 10 (main 92 % with 8), MODAL STRING 93 %; no overrun or shed. More voices start, so the model paces longer: 14 ALGO keys from silence end in the cap's block on rev V (5.3 ms; at most three blocks on main), and on rev Y that block models 97 %. Rev Y is not measured.
- Bank 1 +0 B; bank 2 +1,568 B with ADR 0405's share (measured together, ORBIT set 751,616 to 753,184; S4-S5 has 1,856 B left). Rev Y not measured.
- 9 of 476 factory QA renders differ from main: chords that now keep notes admission refused. The render code is untouched; the other 467 are bit for bit.
- Open: `VA 6RD` (VA off WAVE's anchors, six modulators read) reads 716 at its top voice against 693, as on main; no issue is filed. The knob-move rows stay unbilled (ADR 0262 point 4): SEM SWEEP reads 466 against 478, CLEAN MOVE re-bills as its CUTOFF leaves the top.
- Not taken in phase 3: the moving filters' reciprocal by Newton step (rejected in ADR 0362; a two-step form left 215 of 476 renders differing, worst −48 dBFS) and the next voice's prefetch (a voice's second render is 23 cycles faster at 8 voices, not a state miss).

## Sources
ADR 0198, 0262, 0343, 0362, 0373, 0374, 0375, 0405. `chimera-releases#36`.
