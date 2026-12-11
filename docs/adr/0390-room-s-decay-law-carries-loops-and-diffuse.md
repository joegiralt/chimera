<!-- Copyright (C) 2026 Joe Giralt -->
<!-- SPDX-License-Identifier: GPL-3.0-or-later -->

# 0390. ROOM's decay law carries LOOPS and DIFFUSE

- **Status:** Proposed (2026-12-11)
- **Deciders:** owner
- **Applies to:** `chimera-engine/src/dsp/rev/room.rs` (`COUPLED`, `coupled`), `chimera-core/tests/reverb_loop_test/room_tail.rs`
- **Supersedes in part:** [0095](0095-every-reverb-type-matches-its-midiverb-ii-presets.md) § ROOM v2's Φ (DECAY to stage gain), fitted at LOOPS 18° and DAMP 10 kHz.

## Context
At DECAY 1 ROOM's 1 kHz RT60 read short once LOOPS (θ) and DIFFUSE rose (private #373: -9 to -16 % at DIFFUSE 1). `reverb-clips`' noise-burst RT60 (DAMP open, SMEAR 0, target 2.0 s), before: DIFFUSE 1: -26 % to -18 % at θ 90°, -18 % to -14 % at 45°, -6 % to 0 % at θ 0. The repo's own `band_rt60` reads about 8 points higher than the host's.

## Decision
1. MUST: `retarget` scales each stage's trip by `coupled(sin θ, g⁴, k)` = 1 - sin θ (0.015 + g⁴ (0.525 + 0.15 (1 - k)/0.6)), with g the stage allpass's coefficient and k the SIZE scale. It runs when the knobs change, not per sample.
2. The constants sit three quarters of the way to the host's fit, so both metrics land within about 7 %.

## Check
`room_rt60_holds_at_high_loops_and_diffuse` (±10 % of 2.0 s at five LOOPS, DIFFUSE and SIZE points), `room_rt60_tracks_decay_to_2_s`.

## Alternatives considered
- **A full refit of Φ against the MidiVerb II presets:** needs the emulator, which this work did not have; not taken.
- **The host's fit alone:** reads +10 % in the repo's harness at SIZE 1.

## Consequences
- After, the host's RT60 against target, DIFFUSE 1: -7 % to -1 % at θ 45 to 90° (before -26 % to -14 %); DIFFUSE ½: -8 % to -1 % (before -16 % to -6 %); DIFFUSE 0: -6 % to 0 % (before -9 % to -3 %); θ 0 unchanged (-7 % to +0 %).
- ROOM's presets with high LOOPS or DIFFUSE ring longer by up to the amounts above. Their fits were made against the old law and were NOT re-run against the MidiVerb II. Re-run `mv-verify ROOM` where the emulator exists.
- Cost: none in the audio loop; eight multiplies on a knob change.

## Sources
ADR 0095. Private #373. `chimera-utils/src/reverb_clips.rs`.
