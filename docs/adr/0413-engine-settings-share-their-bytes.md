<!-- Copyright (C) 2026 Joe Giralt -->
<!-- SPDX-License-Identifier: GPL-3.0-or-later -->

# 0413. Engine settings share their bytes

- **Status:** Accepted (2026-12-22)
- **Deciders:** owner (one engine's settings per Sound); firmware (neutral reads, refused writes, the legacy operator records)
- **Applies to:** `chimera-engine/src/params.rs` (`EngineParams`, `ParamSnapshot`), the engine params (`AlgoParams`, `ModalParams`, `TapeEngineParams`, `VaParams`), `chimera-engine/src/dsp/knobs.rs`, `chimera-engine/src/storage/sound.rs`

## Context
`ParamSnapshot` held every engine's settings side by side: ALGO 125 B, MODAL 64, TAPE 72, VA 44, 688 B in all, at the guard in `block_test.rs` (`snapshot_is_small`). About 20 copies live in RAM: 12 voices' `played`, 6 Parts, the presets and the UI's. PRISM's four tones need about 190 B more in each copy, some 3.8 KB, against about 3 KB free in D2 and 2.4 KB in AXI (chimera#133). A Sound plays one engine, so the other engines' settings in it are never heard.

## Decision
1. `ParamSnapshot` MUST hold one engine's settings, as `EngineParams` (`Algo`, `Modal`, `Tape`, `Va`, `Drum`); `engine()` derives from the variant and only `for_engine` sets it.
2. A read of another engine's settings (`algo()`, `modal()`, `tape()`, `va()`) MUST give that engine's `DEFAULT`, a `const` beside each params type.
3. A write to another engine's settings MUST be refused: `algo_mut()` and the others return `None`, `block`/`block_mut` return `None` for another engine's blocks, so a decode skips them (not lossy).
4. A knob's read plan MUST read an engine field at its offset in that engine's settings (the Sound's, or the neutral `DEFAULT` on another engine), never at an offset into `ParamSnapshot`.
5. Every engine's Sound but ALGO's MUST keep writing the ALGO operator records it always wrote (an RR each: INIT's 5 against the neutral's 8, ADR 0063): `legacy_rr` marks them, all six from `for_engine`, none from the neutral, and those a decode reads, so saved files, the factory blob and the pool's CRCs re-encode byte for byte. A new engine MUST NOT write them.

## Check
`chimera-core/tests/engine_params_test.rs`; `block_test.rs` `snapshot_is_small` (≤ 512 B); `factory_test.rs` `blob_matches_authored`; `codec_compat_test.rs`; `sound_codec_test.rs` (`neutral_is_a_contract`, `empty_map_writes_no_record`, `sparse_bound`); `knobs::tests::the_read_plan_reads_what_get_does`; the exhaustive `match` in `legacy_rr_record`.

## Alternatives considered
- A per-Part side table for PRISM's settings: PRISM alone pays, but voices and presets need the copy too, and every other engine keeps paying for all four.
- Fewer PRISM settings: the owner wants the four tones whole.
- Dropping the legacy operator records: every saved MODAL, TAPE, VA and DRUM Sound would read as edited after the update and the factory blob would no longer match.

## Consequences
- `ParamSnapshot` shrinks from 688 B to the largest engine's settings plus the shared blocks; PRISM's settings fit inside the shared bytes.
- A file of another engine whose legacy records held an RR other than INIT's 5 (only a hand-made one, or one saved before an engine switch kept ALGO's settings) re-encodes with 5: it loads and sounds the same. `MAX_SOUND_COST` falls from 3 008 to 2 736 B (ALGO's worst Sound).
- Writes that once landed in another engine's settings are dropped: TAPE's START, END, ROOT and PERIOD from SOURCE on a non-TAPE Sound (unreachable: SOURCE is TAPE's page) and the neutral's RR 8 on non-ALGO Sounds.
- PRISM (chimera#76) adds its variant here and answers point 5's `match`.

## Sources
chimera#133, chimera#76; ADR 0063, 0087, 0112; `docs/superpowers/plans/2026-12-22-prism-firmware.md` Task 4b.
