<!-- Copyright (C) 2026 Joe Giralt -->
<!-- SPDX-License-Identifier: GPL-3.0-or-later -->

# 0374. CLEAN LP4's cascade idles while fully open, and starts from rest when CUTOFF leaves the top

- **Status:** Accepted (2026-12-02)
- **Deciders:** owner (by ear, on the A/B below), firmware (counts)
- **Applies to:** `chimera-engine/src/dsp/filter/clean/open.rs` (`OpenTop::call`, bank 2)
- **Supersedes in part:** [0362](0362-sound-identical-loops-for-sines-envelope-b-and-the-open-filter.md) decision 3 (the fully open block ran the cascade for its states)

## Context
CLEAN LP4 at the top of its open band (ADR 0327) plays its input exactly (ADR 0362, 3), yet ran both SVF stages every sample to keep their states: 42 instructions a sample on the release ELF, about 67 cycles by ADR 0056's 1.606 an instruction; the 0.4 unit profile read 67 to 70. It is the default filter of ALGO, MODAL, TAPE and DRUM, and 21 factory Sounds rest there (host census, 2026-12-02).

The states matter only once the filter leaves the top. Started from rest instead, through the full `Instrument` (stereo float, 48 kHz, unnormalised; difference RMS / peak, dBFS): bass and chord stabs that stay at the top, bit for bit; a CUTOFF knob from 20 to 2 kHz, −126 / −85; a MODE switch LP4 → HP4 at the top, −107 / −64; a TYPE switch to LADDER at the top, −108 / −58; under routes (not shipped, decision 1), an LFO through the band −129 / −91 and an ENV dropping from fully open at each note −71 / −34. The owner heard them (2026-12-02) and heard no difference.

## Decision
1. `OpenTop::call` MUST NOT run the cascade for a block whose lifted `g` weighs the dry at 1 at both ends, while no route moves the filter (`FilterMods::glide`), no tap and no FB: the block is its input, and the stages' states and FB's signal rest. Under a route, tap or FB the cascade runs as before.
2. When the cascade next runs it starts from rest: a knob or edit taking CUTOFF off the top, a route, tap or FB arriving, a MODE change (whose warm start reads the states), a TYPE change (whose handoff reads them). No warming. The owner heard a MODE and a TYPE change at the open top, each from rest against today, and heard no difference (2026-12-02).
3. A note whose engine ends at the open top keeps its own ending: with the cascade at rest the filter doesn't ring, so the VCA's end ramp, or the engine's own end, takes the last block where the ringing filter's one-block fade did. The owner heard the largest case, HARP HIT, and heard no difference (2026-12-02).
4. **The bill:** a Sound whose CLEAN LP4 sits at the top with no route, tap or FB on FREQ or Q gets a credit of the cascade's cost, set from the unit row `LP4 10K` against `1 OP` (rev V, 12 voices, W) and taken only after that row is read (ADR 0262). Nothing is billed lower here. A routed or tapped Sound keeps its bill, and ADR 0371's bill for the open top under a route stands beside this credit.

## Check
`chain_skips_test` renders with the idle taken and forced off (`dsp::skips`, test builds only): the top plays its input, a knob leaving the top starts from rest, and FB or a tap at the top keeps the cascade running (each fails without its guard). Moved and re-taken under this ADR: the goldens `tape_oneshot` and `tape_oneshot_slice7` (87 samples, −162 dB peak) and nine `tape_legacy` rows (HARP HIT −67 dB RMS, −24 dB peak; the rest −125 dB or quieter), all decision 3.

## Alternatives considered
- **Idle under routes too, as the A/B first rendered:** a DRUM pad's routed sweep then restarts the cascade every pass, and `routed_pad_sweep_is_smooth` read −49.7 dB of high band against its −55 dB gate (the never-steppy rule).
- **Warm the cascade from the last input:** closer, never exact; not needed by ear.

## Consequences
- **Cycles:** about 67 a voice-sample on every CLEAN LP4 voice resting at the top (counted).
- **Bank 2:** +480 B (default). Bank 1: none.
- **Owed on the unit:** bench-routing `1 OP`, `SVF`, `CLEAN MOVE`, `1 CUTOFF`, `ENV TOP`; bench-algo `1 OP`, `MODAL`; new rows `LP4 10K`, `INIT ALGO`, `INIT MDL`, `TAPE 1SHOT`.
- ADR 0371's change touches the same code (`clean/open.rs`).

## Sources
ADR 0056, 0262, 0327, 0362, 0371; the voice-chain report and its A/B (private notes, 2026-12-02); private #695, private #1036.
