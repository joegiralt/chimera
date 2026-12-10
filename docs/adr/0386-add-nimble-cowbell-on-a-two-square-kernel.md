<!-- Copyright (C) 2026 Joe Giralt -->
<!-- SPDX-License-Identifier: GPL-3.0-or-later -->

# 0386. Add NIMBLE COWBELL: two squares into a band-pass, a NIMBLE kernel of its own

- **Status:** Proposed (2026-12-09)
- **Deciders:** owner (2026-12-09: a NIMBLE cowbell, if it can be cheap; 2026-12-10: its sound, the name BELL and the bank-1 +80 B approved, and INIT's pad 11 moved to it), firmware (pad 11's knobs)
- **Would supersede in part:** [0381](0381-nimble-a-cheap-drum-line-in-bank-2-with-live-knobs.md) decision 7 (the bank-1 exception's size) and decision 8's method (static count × 1.5), for NIMBLE BELL only; [0387](0387-drum-init-s-kit-plays-the-nimble-line.md) decision 1's pad 11 (the RIM stand-in).
- **Applies to:** `chimera-engine/src/dsp/drum/nimble/cowbell.rs`, `nimble/{mod,specs}.rs`; `types/machine.rs` (`NimbleMachine::Cowbell`, `Machine::NimbleCowbell`, `NimbleKernel::Cowbell`, `COWBELL_BILL`); `laws/lookup.rs`, `laws.rs`, `variety.rs`, `randomize/kern/drum.rs`; `chimera-core/src/ui/kit_band.rs`; `chimera-engine/src/dsp/drum/types.rs` (`Kit::init_row`); `tools/bank*-budget.txt`

## Context
The owner asked for a cowbell on the NIMBLE line (ADR 0381) if it is cheap. TONE COWBELL bills 417, 2,117 bumped (ADR 0383, 0287). NIMBLE HAT already plays squares into a ZDF band-pass and bills 267, from its unit reading of 348 with its knobs turned (ADR 0383). The classic analog-drum-machine cowbell is two squares at 540 and 800 Hz, summed, under a two-stage envelope, into a band-pass (TR-808 service notes; Werner, Abel & Smith, AES 137, 2014). Bank 1 is frozen (ADR 0198).

## Decision
1. **The machine.** `NimbleMachine::Cowbell` on a fifth NIMBLE kernel, `NimbleKernel::Cowbell`: two naive squares summed to −1, 0 or 1, into HAT's band-pass (`SvfCoefs::band`, `Svf`), under a strike stage plus a tail stage mixed by TAIL. No noise, no high-pass. HAT and BELL MUST share one square bank, `parts::Squares<N>` (phases, increments and their per-sample ramp); HAT's golden stays bit-identical. The output has no gain stage of its own: at velocity 127 the defaults peak near −3 dBFS, as BD, SD and CLAP do. Credited in `cowbell.rs`; no firmware code or tables.
2. **Codes.** MACHINE value 19 and disk code 20 (`NIMBLE_COWBELL`), appended: no value or code moves (ADR 0045, 0381 decision 2).
3. **Name.** `NIMBLE BELL`, short `BELL`: `NIMBLE COWBELL` does not fit beside its icon (`every_machine_name_fits_beside_its_icon`). The UI never names a product.
4. **Knobs** (H unused), laws and defaults (the classic at its defaults):

   | Knob | Law | Default |
   |---|---|---|
   | A PITCH | 270–1,080 Hz expo, the lower square | 64 (543 Hz) |
   | B DECAY | tail T60 0.05–2 s expo | 72 (0.41 s) |
   | C STRIKE | strike T60 0.002–0.2 s expo | 75 (31 ms) |
   | D TAIL | tail level 0–1 | 38 (0.30) |
   | E TONE | band-pass 500–10,000 Hz expo | 71 (2.66 kHz) |
   | F RES | band-pass Q 0.5–8 expo | 32 (1.0) |
   | G SPREAD | interval over 540:800, 0–2 (1 at 64) | 64 (800/540) |

   The 540 and 800 Hz and the interval are documented; TONE, RES and the stage lengths are a design choice set before the owner listens.
5. **Live knobs, VARIETY, RANDOMIZE** as the rest of NIMBLE (ADR 0381 decision 5). VARIETY moves PITCH up to ±8 cents, as TONE COWBELL's, and never SPREAD. RANDOMIZE never moves PITCH or SPREAD.
6. **Bill, UNIT-FIT:** `COWBELL_BILL` 225, from the host estimate with a 30 % margin, until a unit reading replaces it by ADR 0383's rule. This departs from ADR 0381 decision 8 (static count × 1.5). That rule underbilled: CLAP was counted 257 and read 268 (351 less the 83 rest). Scaling HAT's unit reading by the two kernels' counts carries the unit's real ratio of cycles to count, so it is the stricter estimate. The M7 static counts (`tools/loop_count.py`, the orbit release ELF of this branch): COWBELL's loop 60 cycles a sample against HAT's 120, beside `nimble::render`'s 15 and a glide's 37 that both share. HAT's kernel read 265 on the unit (348 less the 83 rest) for its count of 172. COWBELL's 112 scales to about 173.
7. The kernel MUST live in `.bank2_nimble.cowbell.*` behind `NimbleDoor`. Only closed-door data goes in bank 1: the name, the short name, the defaults, the ident and the match arms. This extends ADR 0381's bank-1 exception, which the owner set at about 1 KB for six machines. With BELL, NIMBLE's gross is 1,092 B on default and ORBIT (1,012 B under ADR 0381). The owner approved the extension (2026-12-10).
8. **INIT's pad 11.** `Kit::DEFAULT`'s pad 11 (the cowbell's place) MUST be NIMBLE BELL at PITCH 68 and DECAY 30, every other knob its default: the RIM stand-in's 560 Hz and 0.12 s T60 (ADR 0387), now as the lower square and the tail. Pads 1–10 and 12 stay as ADR 0387 has them.

## Check
- `chimera-engine` `drum::nimble::tests` (each over `NimbleMachine::ALL`): sounds and ends, every knob changes and moves a hit, the per-sample ramp, glides landing.
- `chimera-core`: `nimble_test` (golden `NIMBLE BELL`, PITCH turned never steps, the codec round trip with a bell pad, code 21 unknown), `drum_types_test`, `drum_none_test`, `disk_codes_test`, `drum_bill_test::an_unread_machine_bills_over_its_estimate`, `drum_variety_test`, `drum_variety_roll_test`, `focus_glyph_test`, the `ed describe` fixtures.
- `drum_kit_codec_test::default_kit_is_the_rytm_layout` pins pad 11's whole KnobSet by value.
- `just check-bank1`, `check-bank2`, `check-door-placed`.

## Alternatives considered
- **TONE COWBELL's metal kernel:** 417 and more. That is the cost NIMBLE exists to avoid.
- **HAT with four squares muted:** HAT has no two-stage envelope, and its six-square loop costs twice as much.
- **`NIMBLE COWBELL` as the name:** it crowds the icon on the focus band.
- **DRIVE or NOISE on H:** neither is part of the classic. Left out to keep the kernel at 60.

## Consequences
- Voices: on the estimate, a bell bills 42 under HAT. Neither rev V nor rev Y was measured.
- Bank 1 over main 70a1977d: +80 B on default, the gate and the USB-writer builds (default 893,296 B); ORBIT +88 B (908,544 B: +80 BELL, +8 booked as merged with main); −96 to +136 B on the bench and probe sets. ORBIT now sits 8,960 B under the 917,504 B SD-flash limit. Bank 2 +2,144 B on default and the gate, +2,176 B on ORBIT, almost all in S6 (247,552 B left). The shared square bank accounts for 96 B of that. HAT's static count stays 120 cycles a sample.
- Owed: the unit reading (NIMBLE BELL struck alone, still and turned) to replace the 225. INIT's pad 11 is the only factory place it plays.
- The DRUM guide (chimera-releases) doesn't list the machine yet.

## Sources
ADR 0045, 0198, 0262, 0274, 0287, 0381, 0383. Roland TR-808 service notes (the cowbell's 540 and 800 Hz). K. J. Werner, J. S. Abel, J. O. Smith, "More Cowbell: a physically-informed, circuit-bendable, digital model of the TR-808 cowbell", AES 137th Convention, 2014. G. Reid, "Synthesizing Cowbells and Claves", Synth Secrets, Sound On Sound. Zavalishin, "The Art of VA Filter Design", 2012. Simper, SVF note, Cytomic 2013.
