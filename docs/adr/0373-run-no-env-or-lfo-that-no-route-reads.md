<!-- Copyright (C) 2026 Joe Giralt -->
<!-- SPDX-License-Identifier: GPL-3.0-or-later -->

# 0373. Run no ENV or LFO that no route reads

- **Status:** Accepted (2026-12-02)
- **Deciders:** owner (the skip, its mid-note edge, the bank 1 exception), firmware (counts)
- **Applies to:** `chimera-engine/src/dsp/voice.rs` (`render_mono`'s modulator loop), `ModState::sources_read`, `Knobs::routes_read_bits`

## Context
Every voice ran its three ENVs and three LFOs each block, read or not. The factory set leaves a median 3 of the 6 slots unread, every INIT all 6 (host census, 2026-12-02). In the 0.4 unit profile (8 voices of 1 OP), the three unread ENVs took 25 to 33 cycles a voice-sample, `EnvA::advance` 6 to 8 more, the three LFOs 9 to 12. The owner approved the skip for 0.4.1, with the one place it can be heard.

## Decision
1. A voice MUST NOT run an ENV or LFO slot whose source no route reads this block. An LFO still runs on a DRUM hit (its pads read the Part's LFOs) and on the voices of the Part whose LFO page is up (its playhead). Read means: in any registry or fixed column of the Part's `ModState` at any amount (`sources_read`), still gliding out of a FREQ or Q column (`routes_read_bits`), or in the voice's last block's VCA routes. A slot not run reads 0 and keeps its state.
2. **The edge, accepted:** a route added mid-note starts its slot from the note-on if the slot hasn't run since; otherwise it resumes from where it stopped, its stage and level as they froze, even in release with the key up. A FREE LFO following the Part's clock retakes its phase; S&H draws resume. Stored Sounds add no route mid-note and render bit for bit.
3. No bill moves here (ADR 0262): `Voice::CHAIN_COST` and the modulators' terms wait for the unit rows below.

## Check
`chain_skips_test` renders the same notes with the skip taken and forced off (`dsp::skips`, test builds only): a FREQ route deleted mid-note (fails without `routes_read_bits`) and an ENV → VCA route deleted mid-note (fails without the last block's VCA routes). `drum_pad_mods_test::a_part_lfo_only_a_pad_reads_still_runs` fails without the DRUM exception; `unread_skip_test` pins the LFO page's playhead, the held ENV and the note-on restart. `chain_skips_factory_test` plays every factory Sound both ways, bit for bit. `lfo_slot_test::after_retrigger` routes its LFO from the start (at 0 till the retrigger): it asserted that an unread LFO ran on.

## Alternatives considered
- **Catch an unread ENV up when a route arrives** (replay the skipped blocks): needs its key history and the settings it would have run under.
- **Skip only the ENVs:** the LFOs are a quarter of the saving, and their one UI reader is kept by decision 1.

## Consequences
- **Cycles:** the 0.4 unit profile's share is about 10 to 14 an unread ENV and 3 to 4 an unread LFO (expected); the release ELF's shortest path through an ENV's `run_block` is 129 instructions a block, at least 3.2 cycles (a lower bound). INIT ALGO's six unread slots: about 40 to 55 expected.
- **Owed on the unit** (rev V, 12 voices, W): bench-routing `1 OP`, `ENV1 VCA`, `A VCA`, `1 DEST`, `3 LFO`, `LFO2 DEST`, `VEL 1R`, `VEL 4R`, `VEL 7R`, `MODS`; bench-algo `1 OP`; new rows `INIT ALGO` and `6 READ` (all six slots routed). `CHAIN_COST` may then fall, with a term back for each read slot.
- **Bank 1, an exception to its freeze (owner, 2026-12-02):** the read mask in `render_knobs` and `Knobs::ease` grows bank 1, with the fixed-column skip beside it, by +168 B on default and +200 B on ORBIT (+120 to +400 B a set, measured); every set's line in `tools/bank1-budget.txt` names this ADR. RAM: 2 B a Part (`Knobs`).
- The LFO page's playhead runs for its own Part only.

## Sources
ADR 0026, 0177, 0250, 0262, 0269, 0343; the voice-chain report of 2026-12-02 (private notes); private #1036.
