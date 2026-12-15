<!-- Copyright (C) 2026 Joe Giralt -->
<!-- SPDX-License-Identifier: GPL-3.0-or-later -->

# 0404. Credit a voice's bill for the stages its Sound skips

- **Status:** Proposed (2026-12-14)
- **Deciders:** owner (12 voices, phase 3: lower the bills to what the unit reads, sound-identical only), firmware (the terms)
- **Applies to:** `chimera-engine/src/dsp/voice/gate/kern/credit.rs`, `chimera-engine/src/dsp/voice/gate.rs` (`GateCost`), `chimera-engine/src/dsp/voice/cost.rs` (`Voice::cost`, `Voice::start_slack`), `chimera-engine/src/instrument/onsets.rs`, `chimera-engine/src/instrument/sym_admit.rs` (`passing_in`), `chimera-desktop/tests/sound_bill_test.rs`
- **Would supersede in part:** [0362](0362-sound-identical-loops-for-sines-envelope-b-and-the-open-filter.md) (its bills wait for rows), [0373](0373-run-no-env-or-lfo-that-no-route-reads.md) decision 3, [0374](0374-clean-lp4s-cascade-idles-while-fully-open.md) decision 4 (the figure)

## Context
ADR 0362, 0373, 0374 and 0375 made a voice run only what its Sound reads and left every bill where ADR 0343 put it, waiting for unit rows. The rows were read on the 0.4.1 unit (rev V at 480 MHz, 12 voices, 2026-12-14; ROUTING and ALGO benches). A bare 1 OP voice reads 333 against a bill of 513, but no constant can be dropped: with all six modulators read, CLEAN's cascade run and five silent operators prepared the same voice reads 563. Rows that skip nothing sit near their bills (SEM 449 of 523, LP24 HOT 468 of 548).

Bank 1 is frozen (ADR 0198) and holds every bill.

## Decision
1. A voice's bill MUST be its terms' sum (ADR 0343), less a credit for each stage its Sound and routes keep from running. The credits are bank 2's (`Credit::of`), taken where the gate's bill already crosses the door; with the door closed a voice bills whole.
2. The credits, cycles a sample, each at or under what its row pair reads the stage saves:

| Stage skipped | Credit | Row pair (W; top voice) |
|---|---|---|
| An ENV slot no route names (ADR 0373) | ALGO 15, VA 10 | (3 ENV RD − 3 VEL RD) / 3: 25; 26 |
| CLEAN LP4 at rest fully open: no route, tap or FB on FREQ or Q (ADR 0374) | ALGO 65 | LP4 10K − 1 OP: 76; 69 |
| A sounding sine operator while every sounding table is a sine (ADR 0362) | ALGO 15 | (A16+17 − A16+17 S) / 6: 15 |
| ENV type B in ENV mode on the VCA (ADR 0362) | ALGO 30 | B GLIDE − B CURVE: 48; 34 |

3. The sines' credit MUST NOT be taken where the kernel never runs the one-table loop: under a fast pitch route (`pitch_ramps`, the ramped kernel). A link read a sample late would skip it too: no pair of the 32 algorithms has one, which `credit_test` holds, and the bill does not build the plan to ask (it read 1 to 2 % of a block on the unit).
4. A knob glides to its stored value over some 250 blocks and its stage runs until it lands (ADR 0112). While a Part's CUTOFF or RES glides its voices MUST bill the filter's credit back, and while an operator LEVEL glides the sines' (`Credit::withheld`, a passing extra of each voice), from the edit's own block: its bill is read before the knobs take the move (`Knobs::pending`).
5. An unread LFO MUST NOT be credited: the LFO page runs its Part's LFOs for the playhead. A silent operator's prep (ADR 0375) is not: with the ENV term at 15, SEM and LP24 HOT leave no room. MODAL, TAPE and DRUM are not: no row of theirs reads a stage both ways.
6. ADR 0366's start costs were fitted over the whole bills. `onset_in` MUST add what a note's bill has come down (`Voice::start_slack`) to the block's starts wherever it books the bill, and MUST NOT where the note steals. A key several Parts hear MUST be booked a Part at a time, as the allocator admits it: booked whole or not at all, a layered key with room for one more voice left that voice out of its block's count (97 % modelled under the master tape's budget).

## Check
`credit_test` pins each credit and the ramped kernel's none; `param_motion_test` holds a gliding CUTOFF, RES and LEVEL at or over the bill until they land. `sound_bill_test` takes what each skipped stage saves off its 0.4 model, read from the Sound, and fails a credit over it. `strike_burst_test::the_paced_model_covers_the_units_bursts` holds the paced model over the unit's bursts.

## Alternatives considered
- **Lower `COST_BASE`, `CHAIN_COST` or `ModRouting::BASE`.** Under-billed wherever the stages run: those rows had 74 to 91 over their readings.
- **The slack on every start, steals too.** The unit shed 5 voices over six re-struck 14-key bursts (98 %). **No slack** lets too many starts go in a block.

## Consequences
- Bills: 1 OP 513 to 403; INIT ALGO 795 to 640 (8 to 10 voices with every effect awake); a six-sine Sound 903 to 703. Of 59 factory ALGO Sounds 31 gain a voice or more.
- Bursts on the unit (shipping image, 14 keys in one write, six times over what rings, then 8 to 14 from silence): INIT ALGO peaks 84 % with 10 voices (main 79 % with 8), INIT VA 92 % with 10 (main 92 % with 8), MODAL STRING 93 %; no overrun or shed. The paced model reads VA's eight keys 5.4 under the unit (87 %), unfitted.
- Rev Y is not measured. Its ninth ALGO voice leaves a block room for one steal where 0.4.1 had two, so 14 keys from silence leave four for the cap's block, which models 97 %, over the net's 95 (13 keys: 94.7). The model reads rev V's ALGO bursts of ten keys and more 7 over the unit. Holding the bound would take rev Y's ninth voice back or two more blocks of wait (ADR 0366's cap).
- Bank 2 +1,760 B and bank 1 +1,608 B with ADR 0405, measured together (ORBIT set: bank 2 751,616 to 753,376, its S4-S5 region 1,696 B free; bank 1 910,112 to 911,720).
- 9 of 476 factory QA renders differ from main: chords that now keep notes admission refused. The render code is untouched.

## Sources
ADR 0112, 0198, 0262, 0343, 0362, 0366, 0373, 0374, 0375, 0405. `chimera-releases#36`.
