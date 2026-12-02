<!-- Copyright (C) 2026 Joe Giralt -->
<!-- SPDX-License-Identifier: GPL-3.0-or-later -->

# 0368. Take the amp gate's vmaxnm and the main string's kept ring; leave the rest of chimera-releases#41 till a bill can see it

- **Status:** Accepted (2026-12-02)
- **Deciders:** owner (asked for the review's savings, approved the recommendations), firmware (counts)
- **Applies to:** `chimera-engine/src/dsp/gate.rs`, `chimera-engine/src/dsp/modal/{block,loop_parts,string,sympathetic}.rs`

## Context
Of chimera-releases#41's ten sound-identical savings, 1 and 8 to 10 are in (ADR 0341, 0343, 0361, 0362). A voice is admitted by its Sound's worst-block bill (ADR 0262, 0343), so a saving gives a voice only where it lowers that block and a bill then follows a unit row. Items 2 to 7 were counted on the default release ELF (`rust-objdump`, ADR 0056's 1.606 cycles an instruction) and checked against the 104 factory Sounds; chimera#45 carries each item's figures.

| Item | Before → after, a voice | Taken |
|---|---|---|
| 3, the amp gate's two peaks (bank 1) | 24.3 → 12 instructions a sample from note-off, counted | yes |
| 3, MODAL's block peak | 7.8 → 12, counted: the helper's `asm!` stops LLVM's 16-fold unroll | no |
| 7, the main string's ring | a `powf`, an `expf` and three `vdiv` a held block fewer, about 6 cycles a sample (estimated) | yes |
| 2, MORPH's endpoint links | no factory Sound holds an endpoint: all nine with ALG A ≠ B route MORPH | no |
| 6, Q-only taps (bank 1) | no factory Sound taps Q without FREQ | no |
| 5, held ALGO pitch, gain, mip | under FLOOR's 25 a sample (unit), steady Sounds only | no |
| 4, sparse route plans | under 1 a sample a route (unit: VEL 7R − VEL 4R) | no |

## Decision
1. `AmpGate`'s `peak` MUST take its maximum through `dsp::maxnm`: every operand is an `|x|` from +0, so the bits are `f32::max`'s on every input a voice's buffer holds. `ModalEngine::block`'s `max_level` MUST NOT use it.
2. `StringVoice` MUST keep its main string's ring (`Damping`): `(fall, 1 − cos w)` keyed by the bits of DAMP, f0 and w, taken again when any moves; BRIGHT's share and the make-up stay per block. `Damping::main_string` stays inlined into `modal::kern`, bank 2 (ADR 0215).
3. No bill moves: the bench rows named below are owed before any bill moves.
4. Items 2, 5 and 6 wait for a bill that can see them (an endpoint plan's links, a steady ALGO base, a Q-only tap); item 4 has under a cycle a route to win.

## Check
`the_kept_ring_plays_main_string_bit_for_bit` fails on a key missing DAMP, f0 or w; `golden_test` and the MODAL suites hold every bit; `memory_budget_test` pins the voice at 6,760 B. Decision 1 has no host check: off the M7, `maxnm` is `f32::max`.

## Alternatives considered
- **BOWED's lifted ring:** a lifted bow is not its worst block.
- **The bus compressor's peak:** the bus bills by ADR 0361's table; left to that work.
- **The ring keyed on f0 alone:** a key on what is read holds if w stops following f0.

## Consequences
- **Sound:** bit for bit. **Voices:** none expected with today's bills; a released voice runs nearer `CHAIN_COST` (ADR 0110), and `COST_STRING` is set by MDL STR+, whose routed DAMP misses the ring.
- **Flash, default / ORBIT / bank2-gate over a40c23fb:** bank 1 −1,408 / −1,576 / −1,280; bank 2 +224 / +224 / +192. RAM: 24 B a voice.
- **Owed on the unit** (rev V, W): bench-routing MDL STR, STR0, STR E, SYM, SYM0, SYM+ and SYM LFO and bench-algo MODAL a few cycles lower; STR+, BOW, BOW+, RES and every ALGO row unchanged. No row times a released voice: the gate shows in `just accept-scene` only.

## Sources
chimera-releases#41 (dspmax, items 2 to 7); chimera#45; ADR 0056, 0110, 0215, 0262, 0341, 0343, 0361, 0362.
