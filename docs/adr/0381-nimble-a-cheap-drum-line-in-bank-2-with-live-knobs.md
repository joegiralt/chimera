<!-- Copyright (C) 2026 Joe Giralt -->
<!-- SPDX-License-Identifier: GPL-3.0-or-later -->

# 0381. NIMBLE: a cheap DRUM line in bank 2, its knobs live

- **Status:** Proposed (2026-12-04): the owner accepts it once he has heard the clips
- **Deciders:** owner (2026-12-04: ship the NIMBLE line in 0.4.1, "the nimble stuff sounds just as good as the regular stuff"; a bank-1 exception of 100–300 B first, then about 1 KB, 924–964 B measured, for the line with live knobs; LFO and envelope routes to machine knobs left to 0.5), firmware
- **Applies to:** `chimera-engine/src/dsp/drum/nimble/**`; `types/machine.rs` (`NimbleMachine`, the `*_BILL`s), `laws/` (`lookup.rs`, `nimble.rs`), `kernel/mod.rs`, `engine.rs` (`follow`, `FOLLOW_DECODE_COST`), `view.rs` (`pad_if_newer`); `chimera-stm32/build.rs` (the S6 group); `tools/bank*-budget.txt`; `tools/factory-sounds/drum.toml` (NIMBLE)
- **Would supersede in part:** [0318](0318-a-pad-s-machine-can-be-none.md) "Its place in the list: last"; [0269](0269-per-pad-filter-amp-and-modulation.md) "The machine's knobs … stay latched", for NIMBLE's machines only.

## Context
Today's DRUM kernels bill 577–1,457 cycles a sample; INIT's 12 pads need 11,730 against rev V's 7,121 of room for hits (drum-lines and drum-room reports, 2026-12-04). The owner heard the drum-lines report's clean-room prototypes and chose to ship them in 0.4.1 beside today's machines, with every knob live on a ringing hit. Bank 1 is frozen (ADR 0198).

## Decision
1. Six machines on four kernels: NIMBLE BD, TOM and RIM on the resonator; SD, HAT (closed and open by DECAY) and CLAP on their own. Today's twelve MUST keep their names and codes.
2. Codes 14–19 (13 is NONE's), frozen in `disk_codes_v1.txt`. MACHINE values 13–18: `Machine`'s discriminant MUST be its value, so NONE stays at 12 and no value moves.
3. Clean-room ports of the prototypes the owner heard, credited in each file: the TR-808 bass drum as a pulsed damped resonator (Werner, Abel & Smith, DAFx-14) on the coupled-form oscillator (Gordon & Smith, ICMC 1985); six squares at the TR-808's ratios (TR-808 service notes; Werner, Abel & Smith, ICMC–SMC 2014) into a ZDF band-pass (Zavalishin 2012; Simper 2013); the TR-808 snare and clap structures (service notes); xorshift noise (Marsaglia 2003). No firmware code or tables. Each kernel MUST null against its prototype under −90 dB at the values our laws give, and the knobs' defaults MUST be the heard settings.
4. Each machine has 7–8 labelled knobs, reachable from the pad page, VARIETY and RANDOMIZE.
5. Live knobs: a publish MUST move only the knobs it changed (VARIETY's draw stays on the rest); each glides at the KNOB coefficient and MUST land on its law value with no last step bigger than the one before it: within a thousandth of its target (an exponential law) or of its law's span (any other), it stops slowing and steps on at that pace (about 180 blocks for a linear full-span jump, 260 for an exponential law down its whole hundredfold). Every kernel coefficient MUST ramp a sample across the block, except CLAP's CLAPS and SPREAD, which move the claps still to come by event (CLAPS down to those struck starts the tail).
6. Kernels, laws and specs MUST be in bank 2's first S6 group (`.bank2_nimble.*` sections), reached only through `NimbleDoor`. Closed, a NIMBLE pad loads, saves and shows its name, strikes nothing, and a hit ringing when the door closes ends.
7. Bank-1 exception (owner, 2026-12-04): the door's stubs and the closed-door data (names, defaults, idents).
8. Bills, UNIT-FIT: each kernel's worst block (a publish while its knobs glide), static count × 1.5: `RESONATOR_BILL` 237, `SNARE_BILL` 323, `HAT_BILL` 305, `CLAP_BILL` 257, until unit readings replace them (ADR 0274). `FOLLOW_DECODE_COST` rises to 135 for the whole pad's decode.
9. Factory kits on the line: NIMBLE (`Kit::nimble`, `S9100209`), and 6OH6, 8OH8 and 9OH9 (`S9100210`–`S9100212`), inspired by the 606, 808 and 909 and not emulations of them; each trimmed to its QA limiter gate as ADR 0382 trims every factory kit. A NONE pad is exempt from the kit QA's pad gates. INIT, TINZ and every other kit and Sound are unchanged.

## Check
- `chimera-engine` `drum::nimble::tests`: the nulls (BD, SD, HAT, CLAP), the defaults' constants, every knob changes and moves a hit, the per-sample ramp, the glide's landing and its stepless end, CLAPS' tail.
- `chimera-core`: `nimble_test` (goldens, no stepped pitch, no jump, codec), `nimble_door_test` (closed door), `strike_burst_test::a_nimble_kit_strikes_whole_beside_a_held_chord`, `drum_none_test`, `disk_codes_test`.
- `just check-bank1`, `check-bank2`, `check-door-placed` (`drum::nimble::`), `door-check`.

## Alternatives considered
- Latched knobs, as today's: about 110 B less bank 1; the owner wants them live.
- Kernels in bank 1: about 11 KB of a frozen bank.
- NONE moved last: `ed set PAD<n>.MACHINE #12` and the editor's numbers would move.

## Consequences
- The NIMBLE kit struck whole beside a held VA triad peaks at 79.0 % (rev V) and 88.0 % (rev Y) by the model; INIT alone at 99.5 % and 113.4 %. A four-note chord fills the 12-voice pool.
- Bank 1 grows 980–1,020 B on the shipping sets, about 60 B over the owner's first measurement (the follow's wiring and the closed door's end of a ringing hit); bank 2 about 12.2 KB, 249 KB of S6–S7 left.
- Owed on the unit (rev V): each kernel struck alone, still and turned, for the bills. The owner's ear on TOM, RIM and the kit. LFO and envelope routes to machine knobs: 0.5.

## Sources
ADR 0045, 0056, 0198, 0262, 0269, 0274, 0318, 0372, 0379; the drum-lines and drum-room reports (2026-12-04); the papers in decision 3.
