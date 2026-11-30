# 0359. Correct VA RING where locked oscillators' steps meet

- **Status:** Proposed (2026-11-30)
- **Deciders:** owner (the ear, and rev Y's sixth RING voice), firmware
- **Amends:** [0118](0118-build-va-as-two-variable-wave-oscillators-an-operator-a-sub-and-stability.md) point 3 (RING's coincident-edge exception) and [0343](0343-bills-from-the-0-4-unit-at-twelve-voices-each-part-billed-and-an-80-percent-share.md) (RING's bill)

## Context
RING multiplies two waves, each corrected at its own steps by a 2-point polyBLEP. Where both step within two samples the residuals multiply: for a coincident step the product is `ΔaΔb(r − r²)` off before it and `ΔaΔb(r + r²)` after. Detuned oscillators meet seldom; locked ones (CRSE2 0, 12, FINE2 0, STABILITY 1) meet every time: −31.5 dB at C6 with saws, −25.5 dB with shaped pulses (private #449).

## Decision
1. **Locked only.** RING is corrected while OSC 2's pitch over OSC 1's is a ratio of a denominator up to 4 within a 30th of a cent (`ring::locked`, the block's middle). Any other block plays the plain renders, bit for bit as before.
2. **The steps listed.** Locked, both oscillators render naive at their steps and list them, six a block each (AM's instances, ADR 0321); past six an oscillator corrects its own. Each listed step gets its own polyBLEP in place, so every sample away from a pair is as before.
3. **A pair within two samples** (one sample interval, or two neighbouring ones) adds to the product what the two single corrections of the product's two steps would give, less what the multiplied residuals gave (`Fixes::meet`). It is exact at a coincidence. No latency is added; what reaches past the block's end is carried.
4. **Bank 2 whole** (`render_ring_steps`), reached through the solos' table; closed, RING plays bank 1's plain product as before.
5. **The bill.** `COST_RING` 540 to 600: the listing instances 10.7, the steps' and pairs' work 47.6 (counted on the release ELF, ADR 0118 point 9, six steps a block an oscillator; not read on the unit).

## Alternatives considered
- **The pair term for every RING block.** Detuned 6 cents it is 5.9 dB worse (−47.2 to −41.3 dB): a near pair is a narrow pulse, which a 2-point kernel aliases more than the multiplied residuals do. ADR 0118 found the same of its cross term. Fading the term out with the pair's distance did no better.
- **AM's product rule at every step.** Coincidences to −82 dB, but up to 8.6 dB worse where a step meets a curved wave (the wave's value at the step is extrapolated).

## Consequences
- The gate (`ring_alias_gate`): 512 cells, notes C5 and C6, CRSE2 0, 7 (just) and 12, FINE2 +6, all anchors, BLEND ½ and 1, SHAPE 0 and ¾. Locked cells, worst: SHAPE 0 −31.5 to −47.8 dB, SHAPE ¾ −25.5 to −47.8. No cell is worse by 0.3 dB; the detuned ones are bit-identical. −45 dB everywhere at SHAPE 0.
- A RING Sound at INIT's filter keeps 7 voices on rev V, beside ORBIT and with the master tape; rev Y goes from 6 to 5. The three factory RING Sounds keep their voices on rev V.
- Below STABILITY 1 a locked block draws the jitter in AM's order (OSC 2 first).

## Sources
- Välimäki & Huovilainen 2007 (polyBLEP); ADR 0118, 0163, 0283, 0321.
