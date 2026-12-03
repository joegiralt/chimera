<!-- Copyright (C) 2026 Joe Giralt -->
<!-- SPDX-License-Identifier: GPL-3.0-or-later -->

# 0375. Skip the prep of ALGO operators that can't sound

- **Status:** Accepted (2026-12-02)
- **Deciders:** owner (the skip and its mid-note edge), firmware (counts)
- **Applies to:** `chimera-engine/src/dsp/algo/engine.rs` (`AlgoEngine::block`, `idle_ops`)

## Context
ALGO took every operator's pitch, mip and gain each block, though the kernel already skips a silent one. 51 of 59 factory ALGO Sounds have one to three operators at LEVEL 0 with no route (host census, 2026-12-02). In the 0.4 unit profile, ALGO's block prep took 95 to 124 cycles a voice-sample with six operators. The owner approved the skip for 0.4.1, with the one place it can be heard.

## Decision
1. `AlgoEngine::block` MUST NOT take the pitch, mip or gain of a table operator that can't sound this block (`idle_ops`): LEVEL 0 as stored and as played, no route into its LEVEL, and gain exactly 0 now. It hands the kernel a silent block at increment 0: the operator's envelope runs, its phase and mip hold. A route into its LEVEL keeps it prepared, whatever the route's offset this block.
2. **The edge, accepted:** a LEVEL raised from 0 mid-note by a knob or an edit starts its operator from the phase it held, and its mip crossfades from the held one (a mip a block). Stored Sounds raise no LEVEL mid-note and render bit for bit.
3. No bill moves here (ADR 0262): ALGO's `COST_BASE` and `COST_OP` wait for the unit rows below.

## Check
`chain_skips_test::a_routed_level_0_operator_plays_as_before` renders a LEVEL-0 operator under an ENV attack both ways and fails without the route guard. `silent_op_test` pins the held mip and the raised operator. `chain_skips_factory_test` plays every factory Sound with the skip taken and forced off, bit for bit. `algo_door_test`'s `DECAYING_LIT` (was `DECAYING_BEFORE`) is re-recorded: a lit operator starts from the phase it held; its envelope keeps its steps.

## Alternatives considered
- **Keep an idle operator's pitch and mip moving, its gain skipped:** bit for bit on every edit, but pitch and mip are most of the per-operator prep, so about half the saving.

## Consequences
- **Cycles:** the release ELF's counted pieces skipped are about 140 instructions a block an operator (pitch 36, `detune_at` 7, `target_gain` 55, mip about 40): about 3.5 cycles a voice-sample. The 0.4 unit profile suggests up to 8 (an estimate). 1 OP skips five operators, INIT ALGO two.
- **Owed on the unit** (rev V, 12 voices, W): bench-algo `1 OP`, `ALT`, `6 OP`; new rows `INIT ALGO` and `5 HELD` (five silent operators with a route at 0 into their LEVEL, which keeps them prepared). `COST_BASE` may then fall, with a term back for each prepared operator.
- **Bank 2:** +480 B (default). Bank 1: none.

## Sources
ADR 0212, 0262, 0343, 0362; the voice-chain report of 2026-12-02 (private notes); private #1036.
