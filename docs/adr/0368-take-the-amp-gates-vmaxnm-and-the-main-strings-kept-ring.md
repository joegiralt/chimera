<!-- Copyright (C) 2026 Joe Giralt -->
<!-- SPDX-License-Identifier: GPL-3.0-or-later -->

# 0368. Take the amp gate's vmaxnm and the main string's kept ring; leave the rest of chimera-releases#41 till a bill can see it

- **Status:** Proposed (2026-12-02)
- **Deciders:** firmware, for the owner's review (chimera-releases#41, items 2 to 7)
- **Applies to:** `chimera-engine/src/dsp/gate.rs`, `chimera-engine/src/dsp/modal/{block,loop_parts,string,sympathetic}.rs`

## Context
Of chimera-releases#41's ten sound-identical savings, 1 and 8 to 10 are in (ADR 0341, 0343, 0361, 0362). A voice is admitted by its Sound's bill, its worst block's marginal cost (ADR 0262, 0343): a saving gives a voice only where it lowers that block and a bill then follows a unit row. Items 2 to 7, counted on the default release ELF (`rust-objdump`, 10b08f49 and this branch; ADR 0056's 1.606 cycles an instruction) and checked against the 104 factory Sounds:

| Item | Before → after, a voice | Worst block it lowers | Taken |
|---|---|---|---|
| 3, the amp gate's two peaks (bank 1) | 24.3 → 12 instructions a sample from note-off, counted: each peak's 3 `vcmp`, 3 `vmrs` and 3 selects become one `vmaxnm` | released voices of 55 of 59 ALGO and all 5 MODAL factory Sounds | yes |
| 3, MODAL's block peak | 7.8 → 12 a sample, counted: LLVM already takes `vmaxnm` 15 times in 16 and unrolls 16-fold; the helper's `asm!` stops the unrolling | none | no |
| 7, the main string's ring | a `powf`, an `expf` and three `vdiv` a block fewer, about 6 cycles a sample (estimated, libm's paths not traced); the test costs 18 instructions a block, counted | STRING and SYMP with DAMP and pitch unrouted: INIT MODAL, NYLON, SITAR DRONE | yes |
| 2, MORPH's endpoint links | 4 instructions a link a sample (ADR 0362's counts) | none: all nine factory Sounds with ALG A ≠ B route MORPH | no |
| 6, Q-only taps (bank 1) | 48 → about 20 a sample (estimated) | none: no factory Sound taps Q without FREQ | no |
| 5, held ALGO pitch, gain and mip | under FLOOR's 25 a sample (unit, W: the prep, chain and pool of six silent operators) | steady Sounds only, beside routed ones on one `COST_BASE` | no |
| 4, sparse route plans | under 1 a sample a route: VEL 7R − VEL 4R reads 1 for three routes (unit, W) | none worth a plan; MODS reads under its bill | no |

## Decision
1. `AmpGate`'s `peak` MUST take its maximum through `dsp::maxnm`: every operand is an `|x|` from +0, so the bits are `f32::max`'s. A signalling NaN, or a denormal under the unit's flush-to-zero, would differ; neither reaches a voice's buffer, every sample being an arithmetic result. `ModalEngine::block`'s `max_level` MUST NOT use it.
2. `StringVoice` MUST keep its main string's ring (`Damping`): `(fall, 1 − cos w)` keyed by the bits of DAMP, f0 and w, taken again when any moves; BRIGHT's share and the make-up stay per block. `Damping::main_string` stays inlined into `modal::kern`, bank 2 (ADR 0215).
3. No bill moves (ADR 0262).
4. Items 2, 5 and 6 wait for a bill that can see them (an endpoint plan's links, a steady ALGO base, a Q-only tap); item 4 has under a cycle a route to win.

## Check
`the_kept_ring_plays_main_string_bit_for_bit` fails on a key missing DAMP, f0 or w; `golden_test` (every factory Sound through its release) and the MODAL suites hold every bit; `memory_budget_test` pins the voice at 6,760 B. Decision 1 has no host check: off the M7, `maxnm` is `f32::max`.

## Alternatives considered
- **BOWED's lifted ring** (`lifted`): the same ring would serve; a lifted bow is not its worst block.
- **The bus compressor's peak** (`WholeMix`): the bus bills by ADR 0361's table; left to that work.
- **The ring keyed on f0 alone**: w follows f0 at every call today; a key on what is read holds if that changes.

## Consequences
- **Sound:** bit for bit.
- **Voices:** none expected with today's bills. `CHAIN_COST` bills the gate's scans at 3 instructions a sample each (ADR 0110); they ran 12, and now 6: a released voice runs nearer its bill. `COST_STRING` is set by MDL STR+, whose routed DAMP misses the ring.
- **Flash, default / ORBIT / bank2-gate over a40c23fb (9e7c986c reads the same):** bank 1 −1,408 / −1,576 / −1,280; bank 2 +224 / +224 / +192. RAM: 24 B a voice.
- **Owed on the unit** (rev V, W): bench-routing MDL STR, STR0, STR E, SYM, SYM0, SYM+ and SYM LFO a few cycles lower, bench-algo MODAL likewise; STR+, BOW, BOW+, RES and every ALGO row unchanged. No row times a released voice: the gate's saving shows in `just accept-scene` only.

## Sources
chimera-releases#41 (dspmax, items 2 to 7); ADR 0056, 0110, 0215, 0262, 0341, 0343, 0361, 0362.
