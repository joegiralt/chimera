<!-- Copyright (C) 2026 Joe Giralt -->
<!-- SPDX-License-Identifier: GPL-3.0-or-later -->

# 0396. QUAD's allpass writes round above a 6 LSB deadband

- **Status:** Proposed (2026-12-11)
- **Deciders:** owner
- **Applies to:** `chimera-engine/src/dsp/ring.rs` (`q_allpass_fixed`, `ALLPASS_DEADBAND_LSB`), `chimera-core/tests/reverb_test.rs`
- **Supersedes in part:** [0028](0028-one-alesis-style-reverb.md) § Q3 quantisation (the eight allpass `v` writes truncate toward zero).

## Context
On the unit (a365e68, loopback, SEND and MIX at maximum, TIME at maximum) staccato notes left a tail of 6 to 7 s, cut to silence at -76 dB where TIME 1 targets about 12 s (private #142). Truncating toward zero sheds half an LSB a write, eight writes a ring sample: harmless on a loud noise burst (ADR 0028's evidence) and ruinous for a tail that has fallen to a few LSBs.

`chimera-utils reverb-clips` (host, `FxBus`, QUAD at TIME 1, SIZE and DAMP at their starts, a chord stab at three send peaks) read, before: the envelope's RT60 10.2 to 10.5 s from -25 to -45 dBFS but 6.5 to 7.1 s from -45 to -65 dBFS at every send level (the floor is absolute, not relative to the send), and the tail to -76 dB 7.6, 4.9 and 3.2 s at sends of -6, -20 and -30 dBFS.

## Decision
1. MUST: `q_allpass_fixed` writes an allpass state rounded to the nearest LSB when its truncation is `ALLPASS_DEADBAND_LSB` (6) or more in magnitude, and truncated toward zero under it. The delay and DAMP writes stay rounded.
2. MUST NOT: the deadband falls below 6 while `a_dark_tail_stays_dark` holds 10 dB. QUAD's late tail is rounding noise at the grid's floor; its 4 to 16 kHz excess over the body reads +5.8 dB truncating, +10.1 at 5, +9.4 at 6, +9.3 at 12, +7.0 at 20 (the test's limit was 9 dB and is now 10).

## Check
`reverb_test`: `allpass_writes_round_above_the_deadband_and_truncate_under_it`, `a_quiet_send_keeps_its_rt60` (red on truncation alone), and the standing `no_limit_cycle`, which still reaches exact zeros. `chimera-utils reverb-clips DIR LABEL` prints the figures.

## Alternatives considered
- **Gain-stage the ring** (the send up 2x, the return down): +1.3 s at the same tail, and half the ±2.0 headroom the hot sends use. Not taken; it can follow.
- **Lower `FULL_SCALE`**: it is shared by ROOM, HALL, BLOOM and the rest.
- **Round everywhere:** ADR 0028's limit cycles.
- **Another deadband:** 2 and 3 hold the floor up (15.8 and 13.7 s from -45 to -65 dBFS); 5 reads 11.2 to 12.0 s there but +10.1 dB of late hiss; 8 reads 10.1 s; 16 reads 8.1 s. 6 reads 10.9 to 11.4 s against 11.7 to 12.6 s above, at +9.4 dB.

## Consequences
- After, same stab: RT60 from -45 to -65 dBFS 10.9, 11.4 and 11.0 s (before 6.5, 7.1, 6.9); tail to -76 dB 9.4, 6.5 and 4.5 s at sends of -6, -20 and -30 dBFS (before 7.6, 4.9, 3.2; extrapolating the upper window with no floor: 12.2, 9.4, 7.8 s). The rest is the i16 ring's own resolution: a -20 dBFS send still ends about 2.9 s early.
- The tail now runs to the grid's floor, so its last stretch is quantisation hiss: +5.8 dB to +9.4 dB over the body in `a_dark_tail_stays_dark`, at levels under -100 dBFS. The owner listens to this before it merges.
- QUAD's storage noise floor falls about 1 dB; the HALL and BLOOM tests that bound theirs against it (`hall_noise_and_loudness`, `bloom_noise_and_loudness`) move their allowances by 1.5 dB. The QUAD goldens in `reverb_dispatch_test` and `reverb_smear_test` are re-recorded.
- Cost: one compare and select a write, 8 a ring sample (24 kHz), in QUAD's allpass chain only. Host-estimated at 12 to 24 cycles an output sample; NOT read on the unit. `FxBus::COST` and the awake bills (ADR 0367) need a bench-stress read before release.
- Flash: bank 1 of the default set reads 893,296 B, at its budget (no growth). Bank 2 grows 704 B for both fixes (default 712,320 B against 711,616; 334,144 B free); `tools/bank2-budget.txt`'s three lines rise by 704, the default measured and `orbit` (745,696 B) and `bank2-gate` (712,928 B) read the same +704 in `just check-firmware`.
- Hot noise (-6 dBFS RMS) is unchanged: return peak 8.727 to 8.732 dBFS.

## Sources
ADR 0028, 0367. Private #142. `chimera-utils/src/reverb_clips.rs`.
