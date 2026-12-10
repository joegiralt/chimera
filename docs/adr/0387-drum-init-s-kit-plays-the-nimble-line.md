<!-- Copyright (C) 2026 Joe Giralt -->
<!-- SPDX-License-Identifier: GPL-3.0-or-later -->

# 0387. DRUM INIT's kit plays the NIMBLE line

- **Status:** Proposed (2026-12-09)
- **Deciders:** owner (2026-12-09: INIT's kit on the NIMBLE line, today's machines kept), firmware (the pad map, the cowbell's and shaker's stand-ins)
- **Applies to:** `chimera-engine/src/dsp/drum/types.rs` (`Kit::DEFAULT`, `INIT_ROWS`, `Kit::init_row`, `Kit::tone`, `Kit::nimble`); `chimera-desktop/src/factory_sounds/source/parse.rs` (the sources' base kit); `tools/factory-sounds/drum.toml`
- **Would supersede in part:** [0381](0381-nimble-a-cheap-drum-line-in-bank-2-with-live-knobs.md) decision 9's "INIT … unchanged".

## Context
INIT's kit was the Rytm's layout on slice 1's machines (TONE, METAL, BODY, PLAIN; 2026-11-10 ruling 9). ADR 0381 put six NIMBLE machines beside them and left INIT alone. The owner chose on 2026-12-09 to make NIMBLE INIT's line and keep today's machines; no reason given. The cost case: ADR 0381 counted INIT's 12 pads at 11,730 cycles a sample against rev V's 7,121 of room for hits, and its factory NIMBLE kit struck whole beside a triad at 79.0 % (rev V) against INIT's 99.5 %.

## Decision
1. `Kit::DEFAULT` (built by `Kit::init_pad`) MUST play, pads 1–12: NIMBLE BD, SD, RIM, CLAP; TOM at PITCH 30, 50, 70; HAT at DECAY 20 (closed) and 80 (open); a long HAT for the cymbal (PITCH 40, DECAY 105, TONE 80: the factory NIMBLE kit's pad 10); RIM at PITCH 44 (about 560 Hz), DECAY 88, SWEEP 0, CLICK 30 for the cowbell; HAT at DECAY 35, TONE 110, SPREAD 100, NOISE 127 for the shaker. Every other knob is its machine's default (the settings the owner heard for ADR 0381).
2. Chokes MUST be A 3+4, B 6+7, C 8–10, the rest OFF: eight voice groups, as before (ADR 0280), the cymbal choked with the hats as in the factory NIMBLE kit. Levels 127, pans centre, RETRIG CUT, pad sounds `PadSound::DEFAULT`, TONAL OFF, VARIETY 0, as before.
3. Today's INIT survives as `Kit::tone()`, host only: the base `tools/factory-sounds` builds every source's kit on, so every factory kit keeps its bytes and its `approved` stamp, and the heavy kit the bill and burst tests pin.
4. `Kit::nimble()` (the factory NIMBLE kit) MUST stay byte-equal to drum.toml's NIMBLE; it is INIT's with pad 11 a second, punchier BD and 12 a two-clap snap.
5. Old projects: a stored kit keeps its stored machines; a Part with no kit record, or a pad whose machine code is unknown, takes the new defaults.

## Check
- `drum_kit_codec_test::default_kit_is_the_rytm_layout` (the machines, chokes, knob order), `kit_record_is_frozen_and_not_critical`.
- `chimera-desktop` `factory_kits_test` (every factory kit's bytes and stamps), `factory_sounds_test`.
- `strike_burst_test::a_drum_burst_is_paced_by_its_hits` (the TONE and NIMBLE INIT kits struck whole); `just check-bank1`.

## Alternatives considered
- INIT equal to the factory NIMBLE kit (two BDs, two claps): it keeps no cowbell or shaker on the pads that had them.
- Waiting for NIMBLE COWBELL (in progress) for pad 11: it isn't on main; a driven RIM stands in until it is.
- The sources rewritten pad by pad on the new INIT: many lines for no sound change, and every stamp to re-approve.

## Consequences
- INIT DRUM sounds different: a new Part, NEW's DRUM INIT, a pad reset or RANDOMIZE's base kit, and any kit saved without a record. Saved kits are unchanged.
- With bank 2 closed (a stale or missing bank 2), INIT's pads load and show NIMBLE names but strike nothing (ADR 0381 decision 6) until the unit is updated.
- Cost: bank 1 +16 B on the default set (893,216 → 893,232, inside `check-bank1`'s 64 B): INIT's rows are a 120 B table worked out at compile time (`INIT_ROWS`), read by `Kit::default_pad`. Bank 2 and RAM unchanged. Voices: eight groups before and after, so at most 8 of the 12 pads ring at once. The model (`strike_burst_test`, all 12 pads in one block): the TONE kit peaks at 83.2 % (rev V) and 87.7 % (rev Y), its hits started over 3 and 5 blocks; NIMBLE INIT at 88.6 % and 83.0 %, over 2 and 3, as its cheaper hits start sooner. Not read on the unit.
- Owed: the owner's ear on the A/B (`chimera-desktop/tests/init_nimble_ab_test.rs`: a four-bar beat and each pad, before and after), most of all pads 11 and 12; pad 11 may move to NIMBLE COWBELL when that machine lands (a new ADR).
- `docs/guide` names no INIT pads; the `docs/superpowers` specs describe the old INIT as history and stay.

## Sources
ADR 0280, 0318, 0381, 0382, 0383; the drum engine design spec (2026-11-10, ruling 9).
