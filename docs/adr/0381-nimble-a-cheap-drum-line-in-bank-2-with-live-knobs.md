<!-- Copyright (C) 2026 Joe Giralt -->
<!-- SPDX-License-Identifier: GPL-3.0-or-later -->

# 0381. NIMBLE: a cheap DRUM line in bank 2, its knobs live

- **Status:** Proposed (2026-12-04)
- **Deciders:** owner (2026-12-04: ship the NIMBLE line in 0.4.1, "the nimble stuff sounds just as good as the regular stuff"; a bank-1 stub of 100–300 B first, then about 1 KB, 920–960 B measured, for the line with live knobs; LFO and envelope routes to machine knobs left to 0.5), firmware
- **Applies to:** `chimera-engine/src/dsp/drum/nimble/**`, `chimera-engine/src/dsp/drum/types/machine.rs` (`Machine`'s NIMBLE arms, `NimbleMachine`, the `*_BILL`s), `laws.rs` (`spec`, `NimbleParams`, `MACHINE_NAMES`, `DEFAULTS`), `kernel/mod.rs` (the NIMBLE arms, `KernelState::follow`), `engine.rs` (`DrumEngine::follow`), `view.rs` (`pad_if_newer`), `chimera-stm32/build.rs` (the S6 group), `tools/bank1-budget.txt`, `tools/bank2-budget.txt`, `tools/factory-sounds/drum.toml` (NIMBLE)
- **Would supersede in part:** [0318](0318-a-pad-s-machine-can-be-none.md) "Its place in the list: last" (NIMBLE's machines follow NONE); [0269](0269-per-pad-filter-amp-and-modulation.md) "The machine's knobs … stay latched", for NIMBLE's machines only.

## Context
Today's DRUM kernels bill 577–1,457 cycles a sample: INIT's 12 pads need 11,730 against rev V's 7,121 and rev Y's 5,787 of room for hits (the drum-lines and drum-room reports, 2026-12-04). The drum-lines report prototyped cheap clean-room kernels on the host; the owner heard them (BD 808 and 909, SD, HAT closed and open, CLAP) and chose to ship them in 0.4.1, next to today's machines. The owner then asked that every NIMBLE knob be live and smooth on a ringing hit.

Bank 1 is frozen (ADR 0198). The line's closed-door data and stubs measure 920–960 B; the owner approved about 1 KB.

## Decision
1. **Six machines on four kernels.** NIMBLE BD, TOM and RIM share the resonator; NIMBLE SD, HAT (closed and open by DECAY) and CLAP have their own. `Machine` MUST keep today's twelve and their names; NIMBLE's are `Machine::NimbleBd`…`NimbleClap`, `Kernel::Nimble(NimbleKernel)`.
2. **Codes 14–19** (13 is NONE's), frozen in `disk_codes_v1.txt`, never reused (ADR 0045). An older firmware loads them as the pad's default, lossy, as any unknown code.
3. **MACHINE values:** slice 1's 0–11, NONE 12, NIMBLE's 13–18. `Machine`'s discriminant MUST be its MACHINE value, so no value moves.
4. **Provenance.** Clean-room ports of the drum-lines prototypes, each credited in its file: the TR-808's bridged-T as a pulsed damped resonator (Werner, Abel & Smith, DAFx-14) on the coupled-form oscillator (Gordon & Smith, ICMC 1985); six squares at the TR-808's ratios (TR-808 service notes; Werner & Abel, ICMC 2014) into a ZDF band-pass (Zavalishin 2012; Simper 2013); the 808 clap and snare (Reid, *Synth Secrets*, SOS 2002); xorshift noise (Marsaglia 2003). No firmware's code or tables. The settings the owner heard MUST play as heard: defaults are them, and a range extended past the prototype's puts its default on the same value.
5. **Knobs.** Each machine has 7–8 labelled knobs (`nimble::specs`), reachable as today's: the pad page, VARIETY (`variety::ROWS`), RANDOMIZE (`randomize::kern::drum::DIMS`) and whatever reaches a pad knob.
6. **Live knobs.** A publish of the hit's pad MUST move only the knobs it changed (VARIETY's draw stays on the rest); each glides to its law value at the KNOB coefficient a block and lands exactly; every kernel coefficient MUST ramp a sample across the block (`parts::ramped!`). A publish of another machine moves nothing.
7. **Placement.** Kernels, laws and specs MUST be in bank 2's first S6 group (`.bank2_nimble.*` sections, so the outliner pulls nothing into bank 1), reached only through `NimbleDoor` (`spec`, `strike`, `render`, `follow`). Their band-passes take tan as `sinf`/`cosf`, bank 1's already: `tanf` linked for them alone was 768 B, and a bank-2 copy broke `bench-algo,master-tape`, whose bank 1 calls it. Closed: a NIMBLE pad strikes nothing, its knobs show nothing, and it loads and saves.
8. **Bank-1 exception (owner, 2026-12-04):** the door's stubs and the closed-door data (names, defaults, idents, `has_knob`), measured below.
9. **Bills, UNIT-FIT.** Each kernel bills its static count on the M7 with its knobs moving × 1.5 (`RESONATOR_BILL` 195, `SNARE_BILL` 281, `HAT_BILL` 263, `CLAP_BILL` 297), until a unit reading replaces it by ADR 0274's formula.
10. **The factory kit NIMBLE** (`Kit::nimble`, drum.toml `S9100209`): INIT's layout on the line, eight voice groups. INIT, TINZ and every other kit and Sound are unchanged.

## Check
- `chimera-engine` `dsp::drum::nimble::tests`: `the_heard_settings_play_as_the_prototypes` (peak and RMS within 0.5 dB, length within 10 %, against the prototypes' code), `a_live_edit_ramps_every_coefficient_a_sample` (fails if a kernel drops its ramp), `every_knob_changes_the_sound`, `every_knob_moves_a_ringing_hit`, `another_machine_moves_nothing`, `an_edit_keeps_the_draw_on_the_other_knobs`.
- `chimera-core/tests/nimble_test.rs`: goldens per machine and for the NIMBLE kit through the `Instrument`; `a_turned_pitch_never_steps`, `a_jumped_knob_never_jumps_the_output`; codec round-trip and unknown-code fallback.
- `strike_burst_test::a_nimble_kit_strikes_whole_beside_a_held_chord`: rev V and rev Y.
- `drum_types_test`, `drum_none_test`, `disk_codes_test`; `just check-bank1`, `check-bank2`, `check-door-placed` (`drum::nimble::`), `door-check`.

## Alternatives considered
- **Latch NIMBLE's knobs as today's:** about 110 B less bank 1; the owner wants them live.
- **Kernels in bank 1:** ~12 KB; bank 1 is frozen.
- **NONE moved last (value 18):** one table less, but `ed set PAD<n>.MACHINE #12` and the editor's numbers would move.
- **Replace TONE CLAP with NIMBLE CLAP:** the owner kept today's machines' names.

## Consequences
- **Peaks** (`strike_burst_test`, model): the NIMBLE kit struck whole beside a held VA triad: rev V 77.3 %, rev Y 83.8 %; every hit taken, all eight groups and the chord sounding. INIT alone peaks at 99.5 % and 113.4 %. A four-note chord fills the 12-voice pool with the kit's 8 groups, and on rev Y a late hit then steals a chord voice: the pool binds, not cycles.
- **Flash** over `164eced2`, each set's measurement: bank 1 orbit +972 B, default +1,004, bank2-gate +1,012, orbit with the USB config writer +996, the bench sets +868 to +1,188 (non-shipping); bank 2 +11,616 (default, bank2-gate) and +11,648 (orbit), about 11 KB of it in S6 (250,208 B of S6–S7 still free) and the VARIETY and RANDOMIZE rows in S4. The owner's ~1 KB was given on the first measurement (924–964 B); the live follow's wiring and the bills' tables since add about 50 B.
- **Cycles** (static, a sample): still 80 (resonator), 120 (SD), 135 (HAT), 160 (CLAP); moving 130, 187, 175, 198. The moving share is a gliding block's retarget (38–67 a sample while a knob glides): the bills take it whole. Billed, 1.9× (CLAP) to 5.5× (HAT) under today's nearest.
- **Owed on the unit (rev V):** each NIMBLE kernel struck alone, still and with a knob moving (ADR 0274), replacing the `UNIT-FIT` bills. The owner's ear on TOM and RIM: no prototype of them was heard.
- **Open, 0.5:** pad LFO and envelope routes to machine knobs (any machine); 2OP, ROM and BODY.
- `docs/guide` does not yet describe NIMBLE's pages; annotated screenshots owed with the guide pass.

## Sources
ADR 0045, 0056, 0198, 0265, 0267, 0269, 0272, 0274, 0287, 0318, 0372, 0379. The drum-lines and drum-room reports (2026-12-04). Werner, Abel & Smith, DAFx-14; Werner & Abel, ICMC 2014; Gordon & Smith, ICMC 1985; Zavalishin 2012; Simper 2013; Reid, SOS 2002; Marsaglia 2003.
