# 0357. Turn OSC 1's rate at a stepped modulator's steps in VA FM

- **Status:** Proposed (2026-11-30)
- **Deciders:** owner (the ear, and the voice it costs a stepped FM Sound), firmware
- **Amends:** [0159](0159-va-fm-runs-osc-1-through-zero.md) points 1, 7 and 8; reuses [0160](0160-va-phase-offsets-osc-1-s-phase-by-osc-2.md) point 3's marks

## Context
FM under a saw or pulse OSC 2 aliased up to 11 dB more than under a sine one with a saw carrier (C6, BLEND 1: −23.3 dB; private #650). OSC 2's 2-point BLEP spreads its step over two samples, so OSC 1 read a step of its rate as two wrong rates: its own edges near the step were timed by them.

## Decision
1. **A stepped OSC 2** (WAVE2's ramp past the triangle in the block) renders naive at its steps and marks them (`door::osc2_steps`). OSC 1's PHASE instance takes each mark: up to the step the read and its edges move at the rate before it, after it at the rate after (`door::jump`, `Turn`), and the output's slope `W₁'·Δrate` is a polyBLAMP there. PHASE's turn has one rate on both sides and no BLAMP: its bits are unchanged.
2. **Half a sample earlier.** A sample's rate is the modulator's value held over the sample, as if half a sample early, so each mark moves half a sample earlier (`fm::held_at`), and steps meeting in one slot are one at their weighted time.
3. **A continuous OSC 2** (sine, triangle) plays the path it did, bit for bit, and bills 590.
4. **The bill.** A stepped OSC 2 adds `COST_FM_STEPS` 70 (counted on the release ELF, ADR 0118 point 9, not read on the unit: OSC 1 +14.5, OSC 2 +3.3, six turns 31.9, their marks 3.8, the marks' move 8.3 = 61.8). Billed with WAVE2 past the triangle, or a route on it; a sounding voice by its playing WAVE2.
5. **Bank 2 whole.** `VaEngine::render_fm` is bank 2's (S4 groups), reached through the solos' table; closed, FM is silent as before.

## Alternatives considered
- **The step as a box average of the rate** (the sample's exact motion, no turn; about 8 cycles). Worse than the BLEP (−19.2 dB at C6): the edges' timing inside the sample is the alias.
- **A 4-point kernel** (private #451). It widens every corrector and the latency; the error was in the rate, not the kernel.
- **FM's bill raised for every wave.** Sine and triangle modulators would lose a voice for nothing.

## Consequences
- Alias at BLEND 1 with a saw carrier and a saw modulator, dB, before and after: C5 +0 −26.9, −49.5; +12 −27.7, −50.4; +7 −30.7, −52.0; C6 +0 −23.3, −47.3; +12 −24.5, −46.9; +7 −27.6, −48.4. A continuous carrier gains 1 to 12 dB. Worst of all stepped cells −39.7 dB (C6 +12, saw carrier, BLEND ½; −42.2 before: that cell and its pulse carrier are 2.4 dB worse).
- A stepped FM Sound at INIT's filter plays 6 voices on rev V (7 before), 5 on rev Y (5), 6 beside ORBIT (7) and 6 with the master tape (7). No factory Sound plays FM.
- Past six steps a block OSC 2 corrects them as before and the old alias returns (as PHASE, private #688).

## Sources
- Välimäki & Huovilainen 2007 (polyBLEP); Esqueda, Välimäki & Bilbao, DAFx-16 (polyBLAMP at corners); ADR 0158 to 0160.
