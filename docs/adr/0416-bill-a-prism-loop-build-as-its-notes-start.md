<!-- Copyright (C) 2026 Joe Giralt -->
<!-- SPDX-License-Identifier: GPL-3.0-or-later -->

# 0416. Bill a PRISM loop's build as its note's start

- **Status:** Proposed (2026-12-23)
- **Deciders:** firmware
- **Applies to:** `chimera-engine/src/dsp/prism/kern.rs`, `chimera-engine/src/instrument/onsets.rs` (`start_cost`), `chimera-engine/src/budget.rs` (`LOOP_BUILD`)

## Context
A PRISM loop tone builds its period for the note's own pitch, one inverse FFT (ADR 0412). On the unit a build takes 81,672–116,548 cycles (`Tone::build`, mean of 16, rev V at 480 MHz, bench-prism on 6c93b695): a fifth of a 640,000-cycle block on rev V, more of rev Y's 533,333.

PRISM's first firmware ran at most one build an audio block and billed none. Its block start was guessed from a voice rendering twice under one count. A newly struck voice rendering before the counting one took the last block's leftover build, so a chord's first block could run two. On the unit (cafb9ccb, rev V) struck BELL PAD chords of 6–8 keys peaked at 110–113 % with overruns and sheds, and SOUNDTRACK's 6-key chord at 108 %. The host replay (`strike_burst_test` `prism`) models the old code's 5-key chord block at 119.6 %: five starts, two builds, none billed.

## Decision
1. A loop's period MUST be built in its note's first render (`kern::render`). No per-block build limit or block count stays in `kern`.
2. A PRISM note's start MUST bill `LOOP_BUILD` (2,004 cycles a sample, ceil(1.1 × 116,548 / 64), as ADR 0274 bills a reading) for each loop tone that is on, in `onsets::start_cost`. ADR 0366's onset model then paces a chord: a note whose start, builds in, doesn't fit the 91 % ceiling waits a block.
3. The build MUST NOT enter the voice's bill (`PrismEngine::cost`, `sound_cost`): the build is one block's work, and the steady share it would take is the held voices'.

## Check
`chimera-core/tests/strike_burst_test/prism.rs` (`a_chord_of_loops_is_paced_by_its_builds`): every key starts, and a block that starts more than one note stays under `ONSET_PERCENT` with its builds counted (`period::counted`). It fails on the old code at 119.6 %. `prism_door_test` `a_chord_builds_its_loops_in_its_first_block`.

## Alternatives considered
- **Fix the block count only, one build a block unbilled.** Rev V fits by the margin (SOUNDTRACK held to 8 read 88 % on the unit), rev Y's 20 % margin is smaller than one build.
- **The build in the voice's bill until it is built.** Exact for a lone note, but a held loop Sound pays it against the 80 % share: a held four-tone loop Sound's last note needs 2,004 more of it, about two notes' bills (arithmetic, not run), and the host held the struck bell pad at 4, not 5, on rev V.
- **A build sliced over blocks.** Each in-flight build needs its own 2 KB of float scratch; no RAM for twelve voices.

## Consequences
- Voices: unchanged (`prism_bill_test`: four SAWs 7 rev V / 5 rev Y, struck bell pad 5 / 4).
- A chord's loops start with their notes, not one block apart: all nine factory Sounds now meet `factory_matches_prototype`'s bars, so its held gaps are gone. Starts spread over up to about one block a note when builds don't fit together (8 vowel keys over 4 blocks, about 5 ms).
- A block's first note starts whatever the room (ADR 0366). Past a struck bell pad's capacity, that note's block models 103 % on rev V and 111 % on rev Y. The unit reads lower than the model for PRISM (SOUNDTRACK at 94 % booked read 88 % with a build); rev Y is unmeasured.
- `LOOP_BUILD` is the costliest build (AH at a low note); a cheaper build (chimera#134's speed pass) lowers it.
- Bank 1: −8 B on every set (`PrismEngine` loses its `seen` field). Bank 2: +32 B on default, orbit and bank2-gate (the start cost, less the limiter), within ADR 0415's 64 B.

## Sources
- ADR 0211 (one period search a block), 0274 (bills from readings), 0366 (onset pacing), 0412 (loops built at note-on).
- PRISM plan Task 9 (build readings) and Task 10 (unit chords); chimera#134.
