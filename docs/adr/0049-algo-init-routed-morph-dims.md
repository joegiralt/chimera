# 0049. Algo INIT is audibly routed; MORPH dims when A = B

- **Status:** Proposed
- **Deciders:** owner (private #188, private #189, 2026-09-29), firmware
- Supersedes part of 0024: the output scale is the carrier power, not the
  carrier count.
- **Note (ADR 0063):** INIT's operators release at RR 5, a T60 of about
  1.1 s (the owner's UAT, 2026-09-30), and INIT's OUT LEVEL is 45/128.

## Context
INIT was `AlgoParams::single(W1)`: operator 1 alone at LEVEL 99. Operator 1
is a carrier in all 32 algorithms, so every algorithm played the same sine
(spectral centroid 1.00 × f0 across all 32, private #189). Only the volume moved.
ADR 0024's output scale, `1 / sqrt(max(1, Σ c))` with `c` each carrier's
blended weight, counted silent carriers too, so switching ALGO jumped the
level by up to 7.8 dB.

MORPH blends ALG A into ALG B. INIT and six of the eight factory Sounds have
ALG A = ALG B, where MORPH is the identity. Yet the knob drew as live, and
ENV 2 → MORPH could be routed to no effect (private #188).

## Decision
- **INIT routes four operators.** Operator 1 is at LEVEL 99, operators 2–4
  at LEVEL 72 and operators 5–6 are silent. Every ratio is 1.00 on wave W1.
  ALG A is T1, ALG B is A1, MORPH is 0. `AlgoParams::single` stays for
  Sounds that want one operator.
- **Four, so INIT keeps eight voices.** `AlgoEngine::cost` charges an
  operator whose LEVEL is above 0. Four routed operators come to 691 per
  voice, and eight of them fit rev V's budget (ADR 0040), which
  `eight_init_voices_fit_rev_v` pins. Six operators would cost 819, and only
  six voices would fit.
- **LEVEL 72.**
  - At A3, T1's four-deep stack keeps a strong fundamental: 0.60, against
    0.40, 0.34 and 0.66 for harmonics 2–4.
  - LEVELs 66–70 nearly cancel it (0.03 at 68), so INIT would read an
    octave up.
  - Across the 32 algorithms the centroids spread 1.00–8.7 × f0, with T1 at
    8.7 and A1 at 1.0.
- **ALG B is A1.** With operators 5–6 silent, T1 is a single four-deep
  stack. A1 has no links and every operator is a carrier, so it is that
  stack's clean additive twin. MORPH then works as an FM-depth macro: each
  step towards B lowers every link's weight, and the centroid falls
  monotonically from bright to clean.
- **The output scale is the carrier power:**
  `1 / sqrt(max(1, Σ c·g²))`. Here `c` is each carrier's blended weight
  (`blend(carrier_a, carrier_b, m)`), and `g` the gain of its *stored*
  LEVEL (`LEVEL_GAIN[level]`). No matrix offset and no op VELOCITY go in.
  - The scale is a property of the patch. It changes only when a stored
    LEVEL, ALG A/B or MORPH changes, and it ramps across the block as
    before (`morph::carrier_power`, `carrier_norm`; `engine::stored_gains`).
  - A route into one carrier's LEVEL, from VEL, an ENV or an LFO, never
    moves another carrier. A soft note never makes another carrier louder.
  - At unit gains it is ADR 0024's count.
  - `max(1, ·)` means it never boosts.
  - It is continuous in the stored LEVEL, so a carrier set down through
    LEVEL 0 moves the scale smoothly.
  - INIT's loudness spread across the 32 algorithms falls from 9.0 dB (the
    count of sounding carriers, six-operator INIT) to 3.7 dB. It was 7.8 dB
    on the one-sine INIT.
- **Factory Sounds keep their sound through their data, not code.**
  - TX BASS, TX BRASS and MORPH KEYS: `out.volume` is 0.8 × old / new
    scale.
  - TX EPIANO, TX BELL and SAW LEAD reach the SVF, whose integrator states
    saturate, ahead of `out.volume`. So their carriers' LEVELs drop together
    in whole steps: 6 steps (4.5 dB) for EPIANO and BELL, 9 steps (6.75 dB)
    for SAW LEAD. The carrier power falls below 1 and the scale holds at 1,
    so the SVF sees the old level to within 0.27 dB. `out.volume` then trims
    the rest. No carrier of theirs has FEEDBACK, and none modulates another
    operator, so each LEVEL is a pure output gain.
  - SQR BASS feeds DRIVE, so its op 1 LEVEL drops to 95 (−3.0 dB, T1's old
    1 / √2). DRIVE 0.3 is trimmed to 0.29950 to take out LEVEL 95's
    +0.01 dB, so the clipper's input is unchanged.
  - Seven of the eight then render as before, to about 1e-7.
  - MORPH PAD is accepted by ear (private #192). Its LFO sweeps MORPH over 0–80,
    and the old scale followed that sweep: six carriers at A1, one at A17.
    The new scale holds at 1 (carrier power 0.23), which is exactly the
    MORPH-tracking loudness this ADR removes. Its volume matches at the
    base MORPH 40. Over the whole sweep it plays from +1.32 dB (towards
    MORPH 0) to −1.91 dB (towards 80) against before.
  - `factory_level_test.rs` holds each Sound to its 937b89f render, and
    MORPH PAD to that range over the whole sweep.
- **MORPH dims while ALG A = ALG B.**
  - `view::dimmed` rules it inapplicable. The knob and focus band draw
    dimmed, the encoder is ignored, and MIX+PLUS on it reports
    NOT MODULATABLE.
  - A route primed earlier stays. Its matrix column draws the way a dimmed
    cell does: the name and amounts in MID and the routes unlit, and the
    readout's effect in MID, tagged `INERT` (`mod_grid::inert_dests`).

## Alternatives considered
- **Keep INIT at one operator and teach algorithms in the manual.**
  Switching ALGO on a new Sound would still do nothing audible.
- **Six routed operators.** This was the first cut. It costs 819 per voice,
  which fits only six INIT voices on rev V, against ADR 0040's eight.
- **A count of sounding carriers (gain > 0).** This was the first cut too.
  It steps the scale 3 dB as a carrier's LEVEL crosses 0. When a velocity
  drives a carrier to 0, it makes the others louder on a soft note. At ratio
  1 it also leaves INIT's loudness spread across algorithms at 9 dB.
- **Gains after modulation (live LEVEL, velocity included).** This was
  the second cut. A VEL, ENV or LFO route into one carrier would pump the
  others: a soft note under VEL → LEVEL made another carrier louder, and an
  LFO on one carrier's LEVEL swung the others by 3 dB.
- **Factory compensation with `out.volume` alone.** It sits after the
  nonlinear SVF, so TX EPIANO, TX BELL and SAW LEAD stayed up to 0.13,
  0.83 and 0.54 dB off.
- **ALG B = A17.** In a four-operator INIT, T1 and A17 are the same stack,
  so MORPH would do nothing.
- **Hide MORPH when A = B.** The page layout would shift under the encoder.

## Consequences
- INIT peaks past full scale: about 1.27 at MORPH B, where four carriers
  sit in phase at one ratio, and 1.55 through REV 0.5 (private #193). private #190's gain
  staging, a voice-sum trim and a final limiter, is meant to cover it. The
  reverb goldens play a lone sine meanwhile.
- The stored LEVELs of TX EPIANO, TX BELL, SAW LEAD and SQR BASS change,
  so the LEVEL page shows new numbers. Their sound is unchanged. MORPH PAD
  moves −1.91..+1.32 dB over its sweep (private #192). A carrier LEVEL at a stored 0
  but raised by a route takes no share of the scale.
- INIT's loudness still varies 3.7 dB across algorithms. Its carriers are
  coherent at ratio 1, and the power norm assumes uncorrelated ones.
- Tests that meant "one sine" build it with `AlgoParams::single(W1)`. The A4
  pitch gate reads the period, not zero crossings.

## Sources
private #188, private #189, private #190, private #192, private #193; ADR 0024, 0040.
`chimera-core/src/dsp/algo/{params,morph,engine}.rs`,
`chimera-core/src/factory.rs`, `chimera-core/src/ui/{view,mod_grid}.rs`.
Tests: `algo_engine_test.rs` (`init_algorithms_differ`,
`the_output_scale_is_continuous_as_a_carrier_fades_out`,
`a_soft_note_never_makes_another_carrier_louder`), `algo_morph_test.rs`,
`algo_norm_test.rs`, `modulatable_test.rs`
(`env2_into_morph_is_heard_on_init`),
`instrument_test.rs` (`eight_init_voices_fit_rev_v`),
`factory_level_test.rs`, `morph_dim_test.rs`.
