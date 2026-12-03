<!-- Copyright (C) 2026 Joe Giralt -->
<!-- SPDX-License-Identifier: GPL-3.0-or-later -->

# 0371. Bill CLEAN LP4's open top under a CUTOFF route that can reach it

- **Status:** Accepted (2026-12-02, the owner's decision to fix the under-bill)
- **Deciders:** owner (fix it), firmware (the rule and the figure)
- **Applies to:** `chimera-engine/src/dsp/voice/cost.rs` (`FilterTerms`), `chimera-engine/src/dsp/filter/clean/open/sweeps.rs`, `chimera-engine/src/dsp/filter/{fed,kind}.rs`, `chimera-engine/src/budget.rs` (`HEAVY_OVERHEAD`)
- **Supersedes in part:** [0343](0343-bills-from-the-0-4-unit-at-twelve-voices-each-part-billed-and-an-80-percent-share.md) decision 1's `CLEAN_OPEN_COST` 185

## Context
The 0.4.1 unit (rev V at 480 MHz, bench-routing on 10b08f49, 2026-12-01) read ENV TOP (1 OP through CLEAN LP4 at 16 kHz, ENV 2 BURST CYC into CUTOFF at 127) at W798 against a bill of 596; SVF MOVE (the same route at 1 kHz) read 507.

A block whose `g` moves and reaches the band (15.87 to 20 kHz) runs `OpenTop::call`'s per-sample loop (`Clean::moved`). On the default release ELF at 53a32629 that loop is 101 to 251 instructions a sample, 2 or 3 `vdiv` a path, against `moving::<2>`'s 64 and 2. `FilterTerms::bill` added `CLEAN_OPEN_COST` only under FB or a FREQ or Q tap, so a CUTOFF route into the band billed the moving path alone.

Every matrix source moves CUTOFF through the FREQ column (`fixed_moves`): ENV 1 to 3, LFO 1 to 3, VEL, NOTE (key tracking), WHEEL, PRESS and SLIDE (CC 74, MPE timbre); on DRUM, a pad's CUTOFF route too.

## Decision
1. **A voice MUST bill `CLEAN_OPEN_COST` when a CUTOFF route can sweep its LP4 into the open top** (`OpenTop::sweeps`): MODE LP4, a FREQ route, and the stored CUTOFF moved by every route at full swing (|amount| / 127 × 10 octaves) past `OpenTop::FROM_HZ`.
   - Not when CUTOFF sits at 20 kHz and every route is a positive amount from a 0-to-1 source (ENV of type A, VEL, WHEEL, PRESS, SLIDE): it stays clamped at the top, `g` never moves and the loop never runs.
   - The answer is bank 2's, through `FedDoor::sweeps`, as the band is: with the door closed LP4 has no open top and nothing is billed.
2. **The open top bills once**, under FB, a tap or a sweep: one loop, one term.
3. **`CLEAN_OPEN_COST` MUST be at or over every row that runs the loop:** 225. ENV TOP needs 202 (798 − 596); `sound_bill_test`'s model, which adds ENV TOP − SVF MOVE (291) to its moving term, needs 224 for SITAR DRONE.
4. **A DRUM pad's CLEAN shape bills it under any of its routes or the Part's CUTOFF route**: the kit's bill knows neither its MODE nor its CUTOFF.
5. **Knob moves stay unbilled** (ADR 0262 decision 4): a CUTOFF knob, a MIDI CC mapped to CUTOFF and a route amount easing to its new value write the parameter, not a route. A glide into the band runs the same loop under `glide_cost` (5) only, in the UI-move headroom, as CLEAN MOVE does.

## Check
- `cost_test::filter_bills::a_cutoff_route_into_the_open_top_bills_its_loop`: ENV TOP's patch bills at or over 798 (607 before), and LP2, a short reach and a pinned top bill nothing.
- `sound_bill_test` models the sweep (`SWEEP`) for every factory Sound.
- On the unit: bench-routing's ENV TOP MUST read at or under its new bill, 821 (596 + 225). SVF FB and TAP FREQ bill 943.

## Alternatives considered
- **Leaving NOTE and VEL out:** their step on a sounding voice's retrigger runs the loop for a block, on every voice at once under a repeated chord; it would bill no factory Sound less.
- **Any CUTOFF route on LP4:** PIXEL PLUCK (VEL +10 from 7 kHz, reaching 12 kHz) and CELLO SWELL (ENV A +40 at 20 kHz) would bill a loop they never run, two voices each on rev V.
- **A separate 205 term for the sweep, 185 kept for FB and taps:** the `max` grew bank 1 past its slack (72 B over), and the model still wanted 224.
- **Pinning SITAR DRONE in `KNOWN_UNDER`:** an under-bill we can close.

## Consequences
- **Voices** (QUAD, no ORBIT; all effects / its sends / none): SITAR DRONE rev V 6/6/7 → 5/5/5, rev Y 5/5/5 → 4/4/4. No other factory Sound's bill changes; none plays CLEAN under FB or a tap.
- **The formant floor's synthetic worst patch** under `ModRouting::HEAVY` (its CUTOFF route sweeps INIT's 20 kHz) keeps 2 voices without the tape, was 3: `HEAVY_OVERHEAD` now carries the open top. The formant gate stays 0.3's (ADR 0262).
- **Flash:** bank 1 −360 B on default, ORBIT, bank2-gate and ORBIT with usb-config-writer (inlining in `Instrument::recost`); bank 2 +576 B on each set, `OpenTop::sweeps` in `clean::open`'s S4 group.
- **CPU:** billing only; every render is bit for bit.
- **NOTE and VEL bill as sweeps.** They are latched at the note, but a note on a voice still sounding (`Voice::trigger` without `filter.reset`, or `retune`'s legato move) steps CUTOFF, and that block ramps through `Clean::moved`. A repeated chord retriggers every voice in one block, so the worst block needs the term; only a fresh voice starts unramped. No factory Sound's bill rests on it; the bench MODS row (ENV A and NOTE from 20 kHz) bills 225 over its steady reading for it.

## Sources
ADR 0262, 0338, 0343; the 0.4.1 unit's bench-routing run on 10b08f49 (2026-12-01).
