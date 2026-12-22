<!-- Copyright (C) 2026 Joe Giralt -->
<!-- SPDX-License-Identifier: GPL-3.0-or-later -->

# 0411. Count PRISM's voices in tones, steal whole notes

- **Status:** Accepted (2026-12-17)
- **Deciders:** owner (counting in tones, whole-note stealing); firmware (billing through the existing allocator)
- **Applies to:** `chimera-engine/src/dsp/prism/**`, `chimera-engine/src/budget.rs` (PRISM's costs), `chimera-engine/src/dsp/engines.rs` (`EngineSlot::cost`)

## Context
PRISM (chimera#76) plays up to four layered tones per note. The owner asked why a 90s layered synth plays far more notes than Chimera's 12, and chose to count polyphony per tone, as those synths did, within the existing 12-voice pool (`MAX_VOICES`, `hw.rs`). A note that sounds one tone should cost one tone, not four.

## Decision
1. A PRISM note MUST bill only its sounding tones: a tone that is off or whose key range excludes the note costs nothing.
2. A one-shot strike tone MUST hand its tone back once it has played out, so a held chord keeps only its loop tones on the bill.
3. The tone count is the cycle bill (`EngineSlot::cost`), not a new cap: the voice allocator and its cross-Part stealing MUST NOT change for PRISM.
4. When the pool runs out, the allocator takes back a whole note (all its tones), released notes before held ones. Single tones are never stolen.

## Check
`chimera-core/tests/prism_bill_test.rs`: `bell_bill_drops_when_the_strike_ends`, `out_of_range_tone_costs_nothing`, `chord_steals_whole_notes`.

## Alternatives considered
- A separate tone pool with its own allocator: changes bank 1's allocator (frozen, ADR 0198) for the same result.
- Stealing single tones: the owner rejected it; a note losing its attack or its pad mid-chord sounds broken.
- A flat four-tone bill per note: a one-tone Sound would play as few notes as a four-tone one.

## Consequences
- How many notes a PRISM Sound affords follows from the cost per tone measured on the unit; the per-tone costs are set there (as ADR 0274 bills DRUM per hit).
- The UI's `N OF M TONES` readout comes with PRISM's pages.
- Still at most 12 notes: the pool does not grow.

## Sources
chimera#76; `docs/superpowers/specs/2026-12-17-prism-design.md`; ADR 0198, 0274, 0341.
