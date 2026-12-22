<!-- Copyright (C) 2026 Joe Giralt -->
<!-- SPDX-License-Identifier: GPL-3.0-or-later -->

# 0412. Play PRISM's attacks live from recipes; build loops per note

- **Status:** Accepted (2026-12-22)
- **Deciders:** owner (live strikes, no stored attack audio); firmware (loops built per note)
- **Applies to:** `chimera-engine/src/dsp/prism/{strike,period,ifft}.rs`

## Context
PRISM's sounds layer a short struck attack over loop waves. The design (2026-12-17) rendered attacks into a fixed 48 KB of RAM at load. There is no such room: after the 12-voice move the ORBIT build has 2,400 B of AXI above its margin (ADR 0341), SRAM4 holds the stream rings (ADR 0188), D2 about 3 KB. One 150 ms strike at 48 kHz is 14.4 KB, so 48 KB would have held three. Flash is kept for features (owner).

The host prototype (`chimera-utils prism-listen`, approved by ear 2026-12-21) also found that a loop period built for another pitch moves a vowel's formants and can alias.

## Decision
1. A strike MUST be synthesized as it plays from its recipe (a few partials with ratio, level and decay; a noise burst with its band-pass and decay). No attack audio is stored in flash or RAM.
2. A recipe loop (harmonic set or vowel) MUST be built at note-on for the note's sounding pitch into the tone's own period buffer in the voice, with no partial above 20 kHz.
3. PRISM MUST NOT reserve RAM of its own; its state lives in the existing `EngineSlot`.
4. Recordings come later from the card, through TAPE's machinery and the shared arena.

## Check
`chimera-engine/tests/prism_strike_test.rs`, `prism_period_test.rs`; `memory_budget_test.rs` (`PrismEngine` no larger than the largest engine, `Voice` unchanged).

## Alternatives considered
- 48 KB from the 160 KiB arena: less room for Sounds and TAPE sources.
- Lowering the AXI margin (ADR 0087): a stability guard.
- Loops cached in DTCM's spare room (about 6 waves): vowels need a period every 2 semitones, which DTCM cannot hold.

## Consequences
- A strike costs cycles while it sounds instead of memory; it keeps its length at every pitch.
- A loop tone costs one 256-point inverse FFT at note-on.
- Supersedes nothing accepted: the reservation lived only in the design doc, which is amended.

## Sources
chimera#76; `docs/superpowers/specs/2026-12-17-prism-design.md`; ADR 0087, 0188, 0341; J. W. Cooley and J. W. Tukey, 1965.
