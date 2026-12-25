<!-- Copyright (C) 2026 Joe Giralt -->
<!-- SPDX-License-Identifier: GPL-3.0-or-later -->

# 0419. Make FAMILY WAVE's first cell, its OFF the tone's ON

- **Status:** Proposed (2026-12-25)
- **Deciders:** owner, firmware
- **Applies to:** `chimera-core/src/ui/prism/family.rs`, `chimera-core/src/ui/block_registry/prism.rs` (`PRISM_WAVE`), `chimera-core/src/console/ed/describe.rs`, `docs/guide/PRISM.md`

## Context
PRISM's WAVE page opened on ON, a bare switch, then WAVE: one knob over 26 waves in disk-code order, so neighbours on the knob had nothing in common. The glyph design groups the waves by sound into families. The owner chose (glyph decisions, 2026-12-24): WAVE's first cell is FAMILY, its OFF turns the tone off, and it replaces ON. The owner's choice; the grouping's reason is the design's.

## Decision
1. WAVE's first cell MUST be FAMILY (`PrismCell::Family` in `PRISM_WAVE`); there is no ON cell on the page.
2. FAMILY MUST step `OFF`, then `family::FAMILIES` in order: BASIC, ALGO, VOX, BELL, KEYS, PLUCK, HIT, NOISE. The waves in each are `family::ORDER`: BASIC TRI SAW SQR P25 P12; ALGO W1–W8 TSAW RSQR SSAW; VOX AH OO; BELL RING RINGHI GLASS; KEYS KEYS TINE; PLUCK WOOD; HIT CHIFF; NOISE NOISE.
3. `OFF` MUST turn the tone off and keep its wave (`family::step_family` returns the same `Wave`).
4. Up from `OFF` the tone MUST come back on, on its own wave, not its family's first.
5. A change from one family to another MUST land on the new family's first wave in `ORDER`.
6. WAVE MUST walk `ORDER`, past a family's last wave into the next family.
7. On ALL both cells MUST read `--` and ignore turns (ADR 0417's choices).
8. `ed describe` MUST keep reporting the tone's ON and WAVE (`Axis::Tone`) for the editor: FAMILY and WAVE are a view over them.
9. MUST NOT change a disk code or an NRPN: ON and WAVE are stored and addressed as before; only the order a turn takes is new.

## Check
`chimera-core/tests/prism_family_test.rs` (the steps, OFF keeping the wave, the way back up, the first wave of a family, ALL's dash); `screen_golden_test`'s `prism_wave_*` cases; `nrpn_guide::chart_listing_is_current` for the NRPN chart.

## Alternatives considered
- **Keep ON and walk WAVE by disk code:** the owner chose FAMILY; neighbouring codes don't sound alike.
- **FAMILY and ON both on the page:** a sixth cell the page doesn't have; OFF in FAMILY does ON's job.
- **Up from OFF lands on the family's first wave:** loses the tone's wave on a mute and unmute.

## Consequences
- Bank 2 only: `family.rs` is in the S6 `prism_ui` group; its words sit in `hints`' static. Bank 1 is unchanged by this decision.
- Turning WAVE no longer runs in code order; a patch's stored code is unchanged.
- The editor still sees ON and WAVE; a FAMILY view there is its own decision.

## Sources
- Owner decisions: PRISM glyphs, 2026-12-24 (glyph design notes).
- Commit 1d7d8e65 (WAVE's first cell is FAMILY).
- [0417](0417-prism-all-edits-every-tone-keeping-their-differences.md) (ALL's choices read a dash).
