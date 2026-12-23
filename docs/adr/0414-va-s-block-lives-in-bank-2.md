<!-- Copyright (C) 2026 Joe Giralt -->
<!-- SPDX-License-Identifier: GPL-3.0-or-later -->

# 0414. Move VA's block to bank 2

- **Status:** Proposed (2026-12-23)
- **Deciders:** owner (a bank-1 pass of moves only, before PRISM goes on, 2026-12-23), firmware
- **Applies to:** `chimera-engine/src/dsp/va/render.rs` (`VaEngine::render`, `kern`), `chimera-engine/src/dsp/va/osc/door.rs` (`VaDoor::render`), `chimera-stm32/build.rs` (`va_block`), the Justfile's `check-door-placed`, `tools/bank1-budget.txt`
- **Would supersede in part:** [0163](0163-the-va-mod-oscillators-live-in-bank-2.md) decision 2 (closed, the other MODEs play on), [0197](0197-va-noise-is-its-own-source.md) decision 9 (closed, the oscillators play on under NOISE's norm), [0283](0283-va-s-saw-plays-alone-on-its-anchor-behind-its-own-table.md) decisions 1 and 2 (closed, the pairs' runs play and are pinned), [0321](0321-am-corrects-its-products-steps-and-kinks.md) (closed, AM plays the uncorrected product)

## Context
PRISM (chimera#76) grew bank 1. With it, the default set's bank 1 measured 904,472 B against its line of 892,928 (ADR 0198 freezes it), and the `orbit` and `orbit,usb-config-writer` sets stopped linking: FLASH overflowed by 5,184 and 64 B. The owner allows only moves out of bank 1 and asked for at least 12 KB.

VA's per-block path sat in bank 1: `VaEngine::render` (4,392 B) and the ten MODE renders only it calls (MIX, SYNC, SOFT SYNC, RING, XOR, BITS, AM, MAX, FM, PHASE: 13,148 B). No ADR keeps VA in bank 1; 0163 already moved its MOD paths out.

## Decision
1. **VA's block is bank 2's**, behind `VaDoor::render` (`Bank2Door::va`). `VaEngine::render` is bank 1's side. An idle voice still fills zeros without crossing. An active voice makes one indirect call a block to `va::render::kern::render`, which is `VaEngine::block` inlined: the lanes, the MODE's render, NOISE and the duck, exactly as `render` ran them.
2. **What `bank2.x` places:** `*2va6render4kern*` and the ten `VaEngine::render_<mode>` symbols, text and rodata, as the S6 group `va_block` after PRISM's. S0–S3 stays for the low groups (0272) and S4–S5 has 5,888 B. `check-door-placed` checks `va::render::kern::` and the ten renders.
3. **Bank 1 keeps** the engine's state, its constructor, `note_on`, glide, `cost`, the params, and the oscillators: `VarOsc`'s runs, `block`, `begin` and the other shared helpers. The solos (S4) and the MOD renders (S0–S3) already call these from bank 2. Bank 2 calls them in place, so no bank-1 code calls into bank 2 (`door-check`).
4. **Closed, VA is silent and its voices end**, as ALGO's are (0212): the block fills zeros and clears `active`. Edits, loads and saves still work. The header and MODE's labels stay as they are, so no screen golden changes. ABOUT's `NEEDS UPDATE` is the warning (0141).
5. **Without `bank2`** (the tests, the desktop) `render` calls `kern::render` in place, as LOOPFM's render already does.
6. **Sound identical.** Open, and with no door, every VA print is bit for bit what 0378d5c3 played.

## Check
- `chimera-engine/tests/va_door_test.rs`: 32 cases (every MODE plain and with every knob off its default, and MIX turned into each other MODE mid-note through the duck), Part 1's bus hashed over a chord, a re-strike and a release. The hashes were taken at 0378d5c3 with no door and with the host's door open, and both matched. After the move they still match. Closed, every case is silent and has no voices after one block.
- Four tests asserted the old closed rule and now assert this one: `va_proxy_test` (closed, every MODE silent, the voice ends), `va_solo_door_test` (closed, nothing plays; `AM_CLOSED` gone), `va_solo_fuzz_test` (with `bank2` the door is held open and the scenes are pinned to the no-door digests; the door-toggled table is gone), and `chimera-core`'s `stereo_door_test` (it centred a closed VA note; no engine OUT PAN places sounds closed now, so its closed half asserts silence).
- `just check-door-placed`, `door-check`, and `check-bank1` on every set.

## Alternatives considered
- **DRUM's kernel and `resolve_reads`:** about 8.6 KB, under the 12 KB goal.
- **The filters (`Clean::process` 9,688 B) or `Envelope::run_block`:** every engine calls them; a door per call site, and a closed door would silence every engine.
- **The oscillators' runs too (about 24 KB more):** more than the pass needs, and shared with code in two other regions. Left for a later pass.
- **Keep a bank-1 VA for a closed door:** that keeps the code in bank 1, which defeats the move.

## Consequences
- **Bank 1**, release builds of 0378d5c3 and after (`rust-objcopy -R .bank2`, unstamped): `default` 904,472 → 887,000 (−17,472); `bank2-gate` 908,872 → 891,408 (−17,464); `orbit` now links at 905,208 (12,296 B under 917,504), `orbit,usb-config-writer` at 900,080. Each line in `tools/bank1-budget.txt` comes down to `just bank-measure`'s (stamped) size: `default` 886,976, `orbit` 905,184, `bank2-gate` 891,376, `orbit,usb-config-writer` 900,056, and every bench set. The lines drop by only 5.8 to 8.8 KB because PRISM's growth was never budgeted.
- **Bank 2**, default: 740,608 → 758,144 B used (+17,536), all in S6–S7 (227,200 → 209,664 free). S0–S3 and S4–S5 are unchanged (72,768 and 5,888 free). On `orbit`, S6–S7 has 209,664 free, S4–S5 672 and S0–S3 43,840. Bank 2's lines in `tools/bank2-budget.txt` are over (default +37,408). The owner settles them.
- **Cycles:** one door call a voice a block: the cell's load, a branch, the table's load and an indirect call, about 10 cycles or 0.16 a sample (0212, 0215). Bank 2 runs at bank 1's wait states (0142, 0174). Not measured on the unit; VA's `cost` stands until the bench reads it.
- A closed bank 2 now silences every engine but DRUM's bank-1 machines. A VA Part's header doesn't say so (unfiled). The closed fallbacks inside the moved block (`render_am`'s uncorrected product, the MOD MODEs' closed fills) are dead code in bank 2 (unfiled).
- PRISM's `tanf` glob breaks the `bench-algo,master-tape` split: bank 1 holds a relocation into bank 2. That predates this move (unfiled).

## Sources
- ADR 0141 (closed labels), 0142 and 0174 (bank 2's cost), 0163, 0197, 0283, 0321 (VA's earlier doors), 0198 (the freeze), 0212 and 0215 (the pattern), 0272 (bank 2's regions).
- chimera#76 (PRISM).
- `chimera-engine/src/dsp/va/render.rs`, `chimera-stm32/build.rs`, `chimera-engine/tests/va_door_test.rs`.
