<!-- Copyright (C) 2026 Joe Giralt -->
<!-- SPDX-License-Identifier: GPL-3.0-or-later -->

# 0382. DRUM plays 9 dB up at the VCA, its factory kits trimmed to their gate

- **Status:** Accepted (2026-12-05; the kits' trims 2026-12-06)
- **Deciders:** owner (2026-12-05: +9 dB, by ear over a held chord, "the only one that I can hear is the deep +9 drums"; 2026-12-06: the factory kits trimmed to their QA gate, "go with whatever you suggest"), firmware
- **Applies to:** `chimera-engine/src/dsp/engines.rs` (`DRUM_OUT_GAIN`, `EngineSlot::out_gain`); `tools/factory-sounds/drum.toml` (each kit's `trim`); every DRUM kit and Sound

## Context
The owner could not hear the drums over a held chord. A voice's VCA plays OUT LEVEL × its engine's `out_gain` (`Voice::render`, ADR 0058's mechanism). VA (`VA_OUT_GAIN`, +11.2 dB) and TAPE (`TAPE_OUT_GAIN`, +12.5 dB) are calibrated to ADR 0109's reference; DRUM kept ALGO's 1.0 from DRUM slice 1 (fb2972cb), with no ADR, at the same OUT LEVEL default (`INIT_VOLUME`, −9.1 dB). Measured through the `Instrument` (`drum_level_test::drum_level_figures`, host, release), a hit at velocity 127 peaked 9 to 11 dB under VA INIT's C4 at velocity 100 (−3.8 dBFS). Over a held VA INIT C minor 9 (five notes, velocity 90), with SMART EQ 95, drums FRONT and the chord BACK, the kick band (40–120 Hz) sat 9.3 dB (NIMBLE) and 7.6 dB (INIT) under the chord; SMART EQ alone gained 1–2 dB (the drum-level renders, 2026-12-05). The owner heard 0, +6 and +9 dB and chose +9.

## Decision
1. `EngineSlot::out_gain` MUST return `DRUM_OUT_GAIN` = 2.818 383 (+9.0 dB) for DRUM, a constant beside `VA_OUT_GAIN` and `TAPE_OUT_GAIN`. ALGO stays the reference at 1.0.
2. It is applied at the voice's VCA with OUT LEVEL, as ADR 0058's gains are: nothing before the VCA moves (kernels, pad FILTER, AMP, the LPG's judgement of silence), and a hit's gain never steps under it.
3. Each factory kit's `trim` MUST hold its own QA groove to the kit gate's `LIMIT_SINGLE_DB` (1.0 dB of limiting, unchanged): the highest trim that passes, to its 0.1 dB step. The factory kits were levelled to that gate before; untrimmed at +9 their grooves took 7.5 to 7.8 dB. Trimmed, they play within 0.5 dB of before, and INIT's kit and kits made from it come up. No synth Sound or golden changes; TINZ (a TAPE source) is untouched.

## Check
- `chimera-core/tests/drum_level_test.rs::a_kick_sits_with_a_va_note`: INIT's kick within 3 dB of VA INIT's C4 peak (10.9 dB under before).
- `chimera-desktop/tests/factory_kits_test.rs::every_factory_kit_groove_passes_the_limiter_gate`: the kit gate's limiter reading on every factory kit; `measure_kit_trims` (ignored) measures the trims.
- The goldens re-recorded for it: `golden_test::drum_slice1_kit_matches`, `drum_slice1_vel_test`, `factory_kits_variety_test::drum_variety_kit_golden`.

## Alternatives considered
- +6 dB: the kick band still 3.4 (NIMBLE) and 1.6 dB (INIT) under the chord; the owner could not hear it.
- SMART EQ alone: it cuts the lower role and never lifts the drums; 1–2 dB.
- A higher DRUM OUT LEVEL default: saved projects and factory kits keep their stored level, so only new Parts would move.
- +9 with the factory kits untrimmed: 7.5 dB of limiting on their grooves, the kicks' crest 0.7 to 1.5 dB lower; every kit fails the gate.
- Raising the gate: it judges every kit's peaks; the owner kept it.
- A per-machine trim: today's machines and NIMBLE's already sit together.

## Consequences
- Single hits at velocity 127, INIT kit (before → after, dBFS): TONE KICK −14.7 → −5.7; TONE SNARE −12.3 → −4.4; PLAIN IMPULSE −15.5 → −6.5; TONE CLAP −17.9 → −7.4; TONE TOM −14.2 to −13.9 → −5.3 to −4.9; METAL HAT −18.4 / −22.8 → −10.6 / −12.4; TONE CYMBAL −18.1 → −7.9; TONE COWBELL −15.6 → −6.6; BODY SHAKER −20.8 → −13.5. NIMBLE's (nimble-041 with the same gain): BD −5.2 / −4.6, SD −5.8, RIM −4.7, CLAP −7.6 / −8.3, TOM −6.3 to −6.0, HAT −14.2 to −12.0.
- All 12 INIT pads at once, velocity 127: 7.7 dBFS unlimited, so the limiter takes 9.4 dB (1.5 dB before).
- The groove over the held chord: the limiter ducks the mix 3.3 dB on average (5.5 at the deepest eighth) on the chord alone, 3.4 (5.6) with today's drums and 3.6 (6.1) at +9: the drums add 0.3 dB to the chord's duck; the kits' trims come from the kit gate (decision 3), not from this. The chord is in the limiter by itself.
- The factory kits' trims (dB, before → after; untrimmed limiting; the groove's peak and RMS before → after, dBFS): BOOM BOX −0.7 → −9.2 (7.5 dB; −4.1 → −3.9, −18.2 → −17.7); TICK BOX −1.5 → −10.2 (7.6; −4.0 → −3.9, −23.3 → −23.0); PUNCH BOX −1.2 → −9.8 (7.5; −4.1 → −3.9, −17.6 → −17.2); HAND DRUMS −2.0 → −10.5 (7.5; −4.1 → −3.9, −26.4 → −26.0); PATCH PERC −3.3 → −12.2 (7.8; −4.0 → −3.9, −28.4 → −28.3); RUST GAMELAN −1.5 → −10.1 (7.6; −4.1 → −3.9, −24.3 → −23.9); WOBBLE KIT −0.8 → −9.5 (7.6; −4.1 → −3.9, −20.4 → −20.1); SUB KEYS −1.2 → −9.8 (7.6; −4.1 → −3.9, −13.9 → −13.5).
- DRUM INIT's kit and saved kits play 9 dB louder against every synth. INIT has no factory Source and no QA groove, so no trim; on BOOM BOX's groove it takes 1.7 dB. NIMBLE's kit is trimmed, and its golden re-recorded, when nimble-041 rebases.
- The trims change the kits' bytes, so their `approved` stamps no longer match: each shows NEW on the QA page until the owner re-approves it.
- Cost: bank 1 −32 B on every set, measured (the compiler's layout; not traced), bank 2 unchanged; no cycles (a constant in OUT LEVEL's block-rate ramp).

## Sources
ADR 0058, 0063, 0109, 0296; fb2972cb (DRUM slice 1); the drum-level renders (2026-12-05).
