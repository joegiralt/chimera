<!-- Copyright (C) 2026 Joe Giralt -->
<!-- SPDX-License-Identifier: GPL-3.0-or-later -->

# 0373. Skip the modulators no route reads and the operators that can't sound

- **Status:** Accepted (2026-12-02)
- **Deciders:** owner (the two levers and their mid-note edge), firmware (counts)
- **Applies to:** `chimera-engine/src/dsp/voice.rs` (`render_mono`'s modulator loop), `chimera-engine/src/dsp/algo/engine.rs` (`AlgoEngine::block`, `idles`), `ModState::sources_read`, `Knobs::routes_read_bits`

## Context
Every voice ran its three ENVs and three LFOs each block whether or not a route read them, and ALGO prepared all six operators (pitch, mip, gain) though the kernel already skips a silent one. The factory set leaves a median 3 of the 6 modulator slots unread, every INIT all 6; 51 of 59 factory ALGO Sounds have one to three operators at LEVEL 0 with no route (host census, 2026-12-02). The 0.4 unit profile (8 voices of 1 OP) put the three unread ENVs at 25 to 33 cycles a sample a voice, `EnvA::advance` at 6 to 8 more and the three LFOs at 9 to 12; ALGO's block prep at 95 to 124, about a sixth of it an operator. The owner approved both skips for 0.4.1 with the one place they can be heard (below).

## Decision
1. A voice MUST NOT run an ENV slot whose source no route reads this block, nor an LFO slot, except on a DRUM hit (its pads read the LFOs) or a voice of the Part whose LFO page is up (its playhead). Read means: present in any registry column or fixed column of the Part's `ModState` at any amount (`sources_read`), still gliding in a FREQ or Q column (`routes_read_bits`), or in the voice's last block's VCA routes. An unrun slot reads 0 and keeps its state, its note-on pending.
2. `AlgoEngine::block` MUST NOT take the pitch, mip or gain of a table operator that can't sound this block (`idles`): LEVEL 0 as stored and as played, no route into its LEVEL, and gain 0 now. It hands the kernel a silent block at increment 0: its envelope runs, its phase holds, its mip holds.
3. **The edge, accepted:** a route added mid-note starts its ENV from the note-on and its LFO from where it stopped (a FREE LFO following the Part's clock retakes its phase; S&H draws resume); a LEVEL raised from 0 mid-note by a knob or edit starts its operator from the phase it held and its mip crossfades from the held one (it moves a mip a block). Stored Sounds, which add no route and raise no LEVEL mid-note, render bit for bit.
4. No bill moves here (ADR 0262): `Voice::CHAIN_COST`, ALGO's `COST_BASE` and the modulators' terms wait for the unit rows below.

## Check
`unread_skip_test` (an unread ENV holds; a late route starts it at the note-on; the LFO page never moves the sound) and `silent_op_test` (a silent operator's mip holds; raised, it sounds and catches up). Bit identity: `golden_test`, `light_golden_test`, `func_fill_hash_test` and the rest of `chimera-core`'s suites; every factory Sound's render through the `Instrument` (notes, a CUTOFF and RES move mid-note, releases) hashed against main, 104 of 104 equal. Two tests asserted the edge's old behaviour and change: `lfo_slot_test`'s `after_retrigger` now routes its LFO from the start (at 0 till the retrigger), and `algo_door_test`'s `DECAYING_BEFORE` is re-recorded (a lit operator now starts from the phase it held; its envelope still keeps its steps).

## Alternatives considered
- **Catch an unread ENV up when a route arrives** (replay the skipped blocks): needs its key history and the params it would have run under; the owner took the restart instead.
- **Skip only the ENVs:** the LFOs are a quarter of the saving and their one UI reader is kept by decision 1's exception.
- **Keep a silent operator's mip and phase moving** (pitch taken, gain skipped): bit for bit on every edit, but the pitch and mip are most of the per-operator prep, so half the saving.

## Consequences
- **Cycles (expected, counted in the PR):** about 10 to 14 an unread ENV, 3 to 4 an unread LFO, about 8 an idle operator; INIT ALGO about 62, 1 OP about 86, a typical factory ALGO Sound 30 to 45.
- **Bills:** none lowered. Owed on the unit (rev V, 12 voices, W): bench-routing `1 OP`, `ENV1 VCA`, `A VCA`, `1 DEST`, `3 LFO`, `LFO2 DEST`, `VEL 1R`, `VEL 4R`, `VEL 7R`, `MODS`; bench-algo `1 OP`, `ALT`, `6 OP`, `FLOOR`; new rows `INIT ALGO`, `6 READ` (all six slots routed) and `5 HELD` (five silent operators with a route at 0 into their LEVEL, which keeps them prepared). `COST_BASE` and `CHAIN_COST` may then fall, with a term back for each read slot and each prepared operator.
- **Bank 1, an exception to its freeze (owner, 2026-12-02):** the skip's read mask (`sources_read`, `Knobs`' gliding bits) and its tests in `render_knobs`; with the fixed-column skip that follows, bank 1 grows +168 B on default and +200 B on ORBIT, and every set's line in `tools/bank1-budget.txt` names this ADR. Bank 2: about +480 for the idle operators. RAM: 2 B a Part (`Knobs`).
- The LFO page's playhead keeps running for its own Part only.

## Sources
ADR 0026, 0060, 0177, 0250, 0262, 0269, 0343, 0362, 0368; `chimera-tester-designs` 2026-12-02 voice-chain report (private notes); private #1036.
