<!-- Copyright (C) 2026 Joe Giralt -->
<!-- SPDX-License-Identifier: GPL-3.0-or-later -->

# 0397. ROOM's decay law carries LOOPS and DIFFUSE

- **Status:** Proposed (2026-12-11)
- **Deciders:** owner
- **Applies to:** `chimera-engine/src/dsp/rev/room.rs` (`COUPLED`, `coupled`), `chimera-core/tests/reverb_loop_test/room_tail.rs`
- **Supersedes in part:** [0095](0095-every-reverb-type-matches-its-midiverb-ii-presets.md) § ROOM v2's Φ (DECAY to stage gain), fitted at LOOPS 18° and DAMP 10 kHz.

## Context
At DECAY 1 ROOM's 1 kHz RT60 read short once LOOPS (θ) and DIFFUSE rose (private #373: -9 to -16 % at DIFFUSE 1). `reverb-clips`' noise-burst RT60 (DAMP open, SMEAR 0, target 2.0 s), before: DIFFUSE 1: -26 % to -18 % at θ 90°, -18 % to -14 % at 45°, -6 % to 0 % at θ 0. The repo's own `band_rt60` reads about 8 points higher than the host's.

The suspected mechanism, not proven: Φ's `slow()` credits each stage allpass with holding the tail for its slow modes (group delay up to (1 + g)/(1 − g) of its length). With θ at 0 the four loops are uncoupled and that holds. Once the loops couple, energy moves between loops at each reflection and spends less of its trip in any one allpass's slow modes, so `slow()` over-credits the allpass and the tail goes early. The error grows with g⁴ (the slow modes' weight) and with θ, and is larger at small SIZE, where the allpass is more of the trip, as measured. It is a fixed loss rate rather than a share: DECAY ½ (0.63 s) reads 5–10 % long at every LOOPS, DECAY 1 reads short, so the correction is one third as big at ½.

## Decision
1. MUST: `retarget` scales each stage's trip by `coupled(reflect, g⁴, size_k)` = 1 - reflect · (flat + g⁴ (per_g4 + per_g4_small (1 - size_k)/0.6)), with `reflect` = sin θ · `share` with `COUPLED` = (0.015, 0.525, 0.15), g the stage allpass's coefficient and `size_k` the SIZE scale. `share` is RT60 / 2 s, at most 1: a fixed rate of level taken from the tail is the same share of the trip at DECAY 1 and a third of it at ½. It runs when the knobs change, not per sample.
2. The constants sit three quarters of the way to the host's fit (see Meters), so both metrics land within about 8 %.

## Meters
`band_rt60` (1 s of noise, band-passed twice, Schroeder, T20) and `reverb-clips`' (3 s of noise, T20 with the floor taken off) each read a synthetic noise decay of 1, 2 and 4 s within 1.5 % (both tests assert 1.5 %; `the_rt60_meter_reads_a_known_decay`, `noise_rt60_reads_a_known_decay`). Neither is biased; the 8 points are the shorter charge against a ROOM tail that is not one exponential. The three-quarter fit therefore holds because the two stimuli bracket the tail, not because either meter is wrong.

## Check
`room_rt60_holds_at_high_loops_and_diffuse` (±10 % of 2.0 s at five LOOPS, DIFFUSE and SIZE points; at DECAY ¼ LOOPS 1 within 5 % of LOOPS 0), `room_rt60_tracks_decay_to_2_s`, the two meter tests.

## Alternatives considered
- **A full refit of Φ against the MidiVerb II presets:** needs the emulator, which this work did not have; not taken.
- **The host's fit alone:** reads +10 % in the repo's harness at SIZE 1.
- **`coupled` on the allpass term only** (`d + AP · slow · c`, c scaled 2.1× for the allpass's share of the trip): one grid run, no refit, max error 7.4 % against 8.0 % for the whole-trip form, but it overshoots +6 to +7 % at SIZE 0 and LOOPS above ½ where the whole-trip form reads -5 to -7 %. Not clearly better; the whole-trip form stays.
- **A share linear in RT60 from 0.63 s:** read -8.8 % at DECAY ¾; the fixed-rate share reads -5.7 %.

## Consequences
- After, the host's RT60 against target at DECAY 1, DIFFUSE 1: -7 % to -1 % at θ 45 to 90° (before -26 % to -14 %); DIFFUSE ½: -8 % to -1 % (before -16 % to -6 %); DIFFUSE 0: -6 % to 0 % (before -9 % to -3 %); θ 0 unchanged (-7 % to +0 %). Across all 27 grid points the worst is 8 %.
- Harness, LOOPS 1 DIFFUSE 1 SIZE ½: DECAY ¼ +11.4 % (LOOPS 0 +8.9 %, main +10.2 %), ½ +8.5 % (main +5.2 %), ¾ -5.7 %, 1 +6.3 %.
- ROOM's presets with high LOOPS or DIFFUSE ring longer by up to the amounts above. Their fits were made against the old law and were NOT re-run against the MidiVerb II. Re-run `mv-verify ROOM` where the emulator exists: https://github.com/joegiralt/chimera/issues/98.
- Cost: none in the audio loop; a divide-free share and eight multiplies on a knob change.

## Sources
ADR 0095. Private #373. `chimera-utils/src/reverb_clips.rs`.
