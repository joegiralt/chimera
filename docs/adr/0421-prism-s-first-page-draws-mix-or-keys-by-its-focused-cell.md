<!-- Copyright (C) 2026 Joe Giralt -->
<!-- SPDX-License-Identifier: GPL-3.0-or-later -->

# 0421. Make PRISM HOME draw MIX or KEYS by its focused cell

- **Status:** Proposed (2026-12-28)
- **Deciders:** owner, firmware
- **Applies to:** `chimera-core/src/ui/prism/picture/{home,mix,keys}.rs`, `chimera-core/src/ui/prism/picture/amp.rs`, `docs/guide/PRISM.md`

## Context
HOME's picture held four ideas at once: AMP's envelopes on a dB axis, the layered note's ALL line, a key-range strip and pan ticks. Five of its six cells barely moved it: LEVEL shifted a curve a little, and WAVE and PAN did not change it at all. The owner called it "a mess ... too much, doesn't mean anything" and approved the PRISM glyph review (26 Dec 2026), which proposes splitting it by the cells' two jobs. The review asks whether MIX should be faders or beams; this ADR records faders, the review's literal mockup, as stage 1 built it.

## Decision
1. HOME's picture MUST follow its focused cell (`home::Glyph::of`): TONE, WAVE and LEVEL draw **MIX**; LOW, HIGH and PAN draw **KEYS**.
2. **MIX** is the JD-800 palette: each tone a column with its letter, one period of its wave, the wave's name, its role (`STRIKE` for a strike wave, else `LOOP`) and a fader at LEVEL's gain on one dB scale (0 to −48 dB) shared by all four; then ALL, the power sum of the tones that play C4. On ALL every fader is an outline.
3. **KEYS** is the prism fan: the note's white light enters a prism and splits; each tone's beam lands on the keyboard over LOW to HIGH. Beams add as light, so overlaps glow brighter. PAN is a crossfader at the top right: the edited tone's cap, the other tones' ticks.
4. The tones in time, with the ALL line, MUST be AMP's picture, not HOME's.
5. Each knob on HOME MUST visibly change the picture it is shown with.

## Check
`chimera-core/tests/prism_picture_home_test.rs` (LEVEL grows its fader, WAVE names wave and role, ALL outlines, LOW and HIGH move the beam's edges, overlaps add, PAN moves its cap, focus picks the glyph, AMP tags ALL); `screen_golden_test::prism_home_picture_follows_its_cells`; the `prism_home_*` and `prism_amp*` goldens.

## Alternatives considered
- **Keep one picture for all six cells.** It is what the owner rejected.
- **MIX as beams into the prism, the summed wave out.** It shows the composite but the balance worse; the review's open question, left for the owner.
- **Draw the shared `Gauge::Crossfader` for PAN.** It is bank-1 code drawn at the arc's fixed place through a `DrawTarget`; calling it from a picture would add a bank-1 instance. KEYS draws the same shape from `theme::XF_*` through `Paint`.

## Consequences
- Bank 2 grows (ADR 0420); bank 1 does not.
- PAN still trims level rather than placing the tone while the voice is mono (chimera#138); KEYS draws it as a place.
- Later review stages (PITCH, F.ENV, L1/L2 "where it goes", the arc's replacement) are not decided here.

## Sources
- ADR 0417 (ALL), ADR 0420.
- PRISM glyph review, 26 Dec 2026, and the owner's reply.
- chimera#138.
