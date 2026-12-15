<!-- Copyright (C) 2026 Joe Giralt -->
<!-- SPDX-License-Identifier: GPL-3.0-or-later -->

# 0406. `rm` takes an imported TAPE source off the card

- **Status:** Accepted (2026-12-15)
- **Deciders:** owner (bank 1 growth, below), firmware
- **Applies to:** `chimera-core/src/console/source_rm.rs`, `sound_file.rs` (`RmArg`, `RmFile`), `answer.rs` (`Unit::rm_source`); `chimera-hal/src/store.rs` (`DeleteSource`); `chimera-fat/src/fs.rs` (`Sealed`), `store.rs`; `chimera-board/src/bank2.rs` (`BoardDoor::rm_source`), `sd.rs`; `chimera-core/src/ui/midi/program.rs` (`recalls_source`); `chimera-stm32/build.rs`; `tools/bank1-budget.txt`

## Context
The browser editor imports TAPE sources onto the card (`put /CHIMERA/TAPES/<CRC>.SRC`), and nothing takes one off again. The card is inside the case (no reader), so a user's only way to free that room is the console. A written source is sealed: FAT read-only, so `put` can never write over it (`source_target`), and `Store::delete` refuses it.

The parse and the console's answer are bank 1's (ADR 0198). The owner approved 232 B of bank 1 growth for it on 2026-12-15. Any byte past that, on any shipping build, needs the owner again.

## Decision
1. `rm /CHIMERA/TAPES/<CRC>.SRC` MUST parse into `RmArg::Source(Stem)` through `put`'s own source-path parser. Every other `rm` target is `RmArg::File`. A path that isn't eight hex digits and `.SRC` is `ERR rm takes …`.
2. `source_rm::rm_source` MUST refuse a source the open project uses, with `ERR rm: the open project uses it`. "Uses" means any of: the pool holds it (an absent entry too), a Part's Sound plays it, a pool slot's Sound plays it (`source_used`), or a Part's program-change recall copy (ADR 0224) plays it and can still come back (`UiState::recalls_source`). PURGE does not count recall copies: it frees memory only, and the card still has the file. Another project's or a library Sound's source is not checked: such a Sound loads it absent (`SOURCE MISSING`), as it would if the card had lost it.
3. A sealed source is deleted only through `DeleteSource::delete_source`. It refuses any file outside TAPES, and `FatStore` takes it with `Sealed::Taken`. `Store::delete` MUST keep refusing sealed files (`Sealed::Kept`). `DeleteSource` stays off `Store`, so `dyn Store` gains no vtable slot in bank 1.
4. The check and the delete are bank 2's: `BoardDoor::rm_source`, with `bank2.x`'s `console9source_rm` glob. Bank 1 keeps the parse, the arm in `answer`, and `ERR rm is not in this build` when the door is closed.
5. The editor offers DELETE only on a source that is not in the kit's `factory-tapes.txt` (chimera-releases), which ends in its count: an empty or cut list offers no DELETE. The firmware does not know which sources are factory ones.
6. A `put` or `rm` that changes TAPES, or an `rm` that breaks off and may have, MUST count itself (`storage::source_changed`), and SOURCE, open on a list made at another count, MUST list the card again in the same loop's card pass (`SourceCell::relist`, bank 2's, through `UiDoor::tuning`'s entry). It never queues that work: BUSY would refuse the host's next `ls`. SOURCE stays on its row by its CRC; its row's file gone, it goes back to what the Part plays, never to a neighbour. A list that fails is made again at the next turn, and never reads as an empty card. That turn, and one with no card, still walks the pool's sources, and says why the card's are missing once it moves nothing.

## Check
- `chimera-core/tests/console_rm_source_test.rs`:
  - an unused sealed source goes;
  - a source a Part plays stays, and so does one the pool holds, one a pool Sound plays, and one a recall copy plays, until another load drops the copy;
  - another source goes while one plays;
  - only a source path parses as `RmArg::Source`;
  - a store refuses a non-TAPES file.
- `chimera-core/tests/tape_source_cell_test/changed.rs`: the SOURCE page's list after an `rm` and a `put`: the row deleted above, below and under the cursor, the last one, a turn or a load before the list is made again, a list that fails or no card with sources in the pool, a refused `rm` and one that breaks off, and the per-source memory.
- `chimera-core/tests/midi_program_test.rs` `a_dropped_recall_copy_never_comes_back`: decision 2's "can still come back".
- `chimera-fat/tests/source_card_test.rs` `only_a_sources_rm_deletes_it_sealed`: a sealed source refuses `delete`; `delete_source` frees its clusters and leaves the FAT clean.
- `just check-bank1` holds the lines.

## Alternatives considered
- **Unseal, then `delete`:** two store calls and a window in which `put` could write over the open file. The seal is what makes a source's CRC trustworthy.
- **Through `ed`:** `ed` has no store, and it would make `rm` mean two verbs.
- **The whole check in bank 1:** about 300 B more; the check needs only the project, which bank 2 already reaches.
- **Refuse any source a library Sound names:** it needs a scan of the whole library on every `rm`. A missing source already loads safely.

## Consequences
- **Bank 1**, measured by `just check-firmware`'s own release builds (CHIMERA_STAMP_CLEAN) on main 68bcd556, against that main's lines (`BANK1_RAISE`):
  - `default`: 893,376 → 893,584 B (+208).
  - `orbit`: 911,720 → 911,952 B (+232).
  - `bank2-gate`: +232 B; `orbit,usb-config-writer`: +224 B.
  - Decision 6 then took an empty list's 516 B constant out of bank 1: `default` builds 893,064 B, `orbit` 911,440 B, under main's own lines. `tools/bank1-budget.txt` holds each line at its build plus 24 B, so no raise stands.
  - Bench sets build without `card-put` and are unchanged.
  - Rough breakdown:
    - `answer`'s new arm: about 84 B.
    - The `rm` parse inlined into the board's console: about 120 B.
    - `put`'s source parser, now out of line: 72 B.
    - The usage string: 32 B.
    - The FAT delete path: −26 B.
- **Bank 2**, on the same builds (`BANK2_RAISE`): +1,344 B on `default` (719,392 → 720,736 B), +1,344 B on `orbit` (753,376 → 754,720 B), +1,280 B on `bank2-gate`. Decision 6 is 800, 832 and 800 B of that.
  - The `rm` lands in S4-S5, which on `orbit` keeps 1,152 B free after chimera#115. SOURCE's list lands in S6-S7.
  - The next code in that region goes to another region's groups.
- 4 B of RAM, no cycles a voice: the `rm` runs on the USB task, the list in the UI loop, one directory read as a page's first turn makes.
- Any other client (`chimera-usb.py`, a terminal) can delete a factory source: only the editor knows the factory set. `just put-factory-tapes` puts it back.
- Open: the editor's annotated screenshot of TAPE IMPORT.

## Sources
- ADR 0198 and 0251 (bank 1 frozen), 0272 (bank 2 regions).
- chimera#115 (the 12-voice work, bank 2 S4-S5).
