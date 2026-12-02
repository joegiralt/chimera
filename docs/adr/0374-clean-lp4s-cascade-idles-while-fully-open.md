<!-- Copyright (C) 2026 Joe Giralt -->
<!-- SPDX-License-Identifier: GPL-3.0-or-later -->

# 0374. CLEAN LP4's cascade idles while fully open, and starts from rest when CUTOFF leaves the top

- **Status:** Accepted (2026-12-02)
- **Deciders:** owner (by ear, on the A/B below), firmware (counts)
- **Applies to:** `chimera-engine/src/dsp/filter/clean.rs` (`OpenTop::call`, bank 2)
- **Supersedes in part:** [0362](0362-sound-identical-loops-for-sines-envelope-b-and-the-open-filter.md) decision 3 (the fully open block ran the cascade for its states)

## Context
CLEAN LP4 at the top of its open band (ADR 0327) outputs its input exactly (ADR 0362, 3), but still ran both SVF stages every sample to keep their states: 42 instructions a sample on the release ELF (`rust-objdump`, `7cb95453`), about 70 cycles a voice-sample by ADR 0056's 1.606 an instruction, 67 to 70 read in the 0.4 unit profile. It is the default filter of ALGO, MODAL, TAPE and DRUM at 20 kHz, so every INIT Sound of those engines pays it, as do 21 factory Sounds that leave CLEAN LP4 at the top unrouted (12 ALGO, 8 DRUM, NYLON; host census, 2026-12-02).

The states matter only once CUTOFF comes down. Started from rest instead, rendered through the full `Instrument` (stereo float, 48 kHz, unnormalised; private notes, today against idled, difference of the two):

| Phrase | Difference RMS / peak, dBFS |
|---|---|
| Bass line, chord stabs (stay at the top) | none: bit for bit |
| CUTOFF knob 20 kHz to 2 kHz over a held chord | −126.4 / −84.6 |
| Pad, LFO on FREQ through the band | −129.4 / −91.1 |
| Lead, ENV (A 0) on FREQ: each note drops from fully open in one block | −70.6 / −34.0 |
| The same lead with a 3 ms amp attack | −77.5 / −39.4 |

The lead's difference is a blip under 1 ms long, 1.4 ms after each note-on, under the note's own onset. The owner listened to all of them, the 3 ms lead included, and could not hear a difference (2026-12-02). What ships is narrower than what he heard (decision 1): unrouted blocks only, so of these only the knob row applies.

## Decision
1. `OpenTop::call` MUST NOT run the cascade for a block whose lifted `g` weighs the dry at 1 at both ends (`weight(lifted(g)) == 1`) with no route moving the filter (`FilterMods::glide`), no tap and FB off: the block is its input, and the stages' states and FB's signal are set to rest. Under a route the cascade runs as before, so a routed sweep in and out of the top is unchanged (the A/B's lead and pad rows apply to neither build now).
2. When a knob or an edit takes CUTOFF off the top, or a route, tap or FB arrives, the cascade starts from rest. No warming.
3. A note whose engine ends at the open top keeps its own ending: with the cascade at rest the filter doesn't ring, so the VCA's end ramp, or the engine's own end, takes the last block where the ringing filter's one-block fade did. Nine `tape_legacy` renders move (HARP HIT −67 dB RMS, −24 dB peak over 100 samples; the rest −125 dB or quieter); the owner heard HARP HIT and heard no difference (2026-12-02).
4. **The bill:** a Sound whose CLEAN LP4 sits at the top with no route, tap or FB on FREQ or Q gets a credit of the cascade's cost, set from the unit row `LP4 10K` against `1 OP` (rev V, 12 voices, W) and applied only after that row is read (ADR 0262). Nothing is billed lower here. A routed or tapped Sound keeps its bill: its worst block leaves the top.

## Check
`golden_test`, `light_golden_test` and the factory renders. Two goldens move, `tape_oneshot` and `tape_oneshot_slice7`, re-recorded with this ADR named: their tape ends on a step, and with the cascade at rest the filter no longer reports ringing, so the VCA's end ramp takes the last block instead of the ringing filter's fade (87 samples differ, −162 dB peak, −208 dB RMS). The nine `tape_legacy` fixture rows are re-taken under this ADR (decision 3). `clean_open_test`'s open-top cases hold (they run under no glide, the routed path).

## Alternatives considered
- **Idle it under routes too, as the A/B rendered:** a DRUM pad's routed sweep in and out of the top then restarts the cascade every pass, and `drum_pad_mods_test`'s smoothness gate (`routed_pad_sweep_is_smooth`) read −49.7 dB of high band against its −55 dB (the owner's never-steppy rule); routed Sounds would gain only on average anyway, since their worst block leaves the top.
- **Warm the cascade over the last block's input when it leaves:** closer, never exact (its state rings near Nyquist for several blocks), and not needed by ear.
- **Keep running it (today):** about 70 cycles a voice on every default-filter voice, for a difference nobody heard.
- **A filter OFF kind:** a new choice, not a cheaper default; still open.

## Consequences
- **Cycles:** about 70 a voice-sample on every CLEAN LP4 voice at the top, counted; less on the blocks that leave it (unchanged).
- **Bank 2:** measured in the change; bank 1 none.
- **Owed on the unit:** bench-routing `1 OP`, `SVF`, `CLEAN MOVE`, `1 CUTOFF`, `ENV TOP`, bench-algo `1 OP`, `MODAL`, and the new `LP4 10K`, `INIT ALGO`, `INIT MDL`, `TAPE 1SHOT` rows.

## Sources
ADR 0056, 0262, 0327, 0362; the voice-chain report and its A/B (private notes, 2026-12-02); private #695, private #1036.
