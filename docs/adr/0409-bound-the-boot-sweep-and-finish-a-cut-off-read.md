<!-- Copyright (C) 2026 Joe Giralt -->
<!-- SPDX-License-Identifier: GPL-3.0-or-later -->

# 0409. Bound the boot's sweep, and finish a cut-off read

- **Status:** Accepted (2026-12-15)
- **Deciders:** owner (the 11 s limit); firmware (the rest)
- **Applies to:** `chimera-fat/src/{sweep,mark,store,sd}.rs`, `chimera-engine/src/storage/sweep.rs`, `chimera-board/src/sd.rs`
- **Supersedes in part:** [0094](0094-a-boot-sweep-frees-lost-clusters.md): rule 6 (`MAX_DEPTH` 8, `MAX_DIRS` 256); that `TooDeep` and `NoRoom` count toward the halt; that a missing mark is never made after a doubt; that a sweep runs under `SD_OP_CAP_MS`

## Context
A tester's 0.4.0 showed no card at 12 of 12 boots of 15 to 20 s (his estimate). With the stock `/pfm3/DX7` library deleted (17,345 files, 510 directories, depth 9, about 96 MB), 5 of 5 boots were fast and loaded his project.

A host model of the unit reproduces it (`full_card_test`: that tree on 8, 16 and 32 GB cards of 32 KB clusters, embedded-sdmmc over a byte-level SD card, 0.42 ms a block as ADR 0094 measured):

- Chimera's first save on a stock card leaves the mark `Missing`, which owes a sweep. The sweep reads every block of every directory, 64 each, and either passes a limit (`TooDeep`) or meets the 10 s cap (`Timeout`).
- A doubt made no missing mark, so nothing counted it: every boot swept again.
- The cap ends the operation inside a block. A card that finishes its block before it takes a command answers CMD0 with the block's bytes. The driver gives up after about 70 bytes, so the mark's write and the project's mount read `NoCard`: NO CARD over a good card. A card that takes the command loads the project, late.

## Decision
1. A sweep MUST stop between two blocks, at `Trigger::patience`: 11 s for a boot's own, 60 s for an asked one. The doubt is `TooLong`. The operation's cap is the patience plus `FREE_MS` (10 s), so freeing starts with its own time.
2. `TooLong`, `TooDeep` and `NoRoom` say the card is big, not damaged (`Doubt::is_size`). The first of them MUST set the mark `Unfinished`, making it if it is missing: no later boot sweeps, and no toast shows. Saves leave it as it is. A mark that didn't read MUST NOT be given up: it may be clean.
3. An asked sweep (`sweep`) MUST run over `Unfinished`, and one that settles makes the mark clean.
4. `MAX_DEPTH` is 16. There is no limit on directories: a loop is a cross-link, and the patience bounds the time.
5. A re-init of a mounted card MUST first let it finish (`sd::drain`): clocks with CS low until a block's start token, 100 ms at most, then the block. An empty slot is asked as before.
6. The splash MUST say CHECKING CARD while a sweep runs.
7. Nothing else of ADR 0094 moves: `max_lost` holds for an asked sweep too, and any doubt, these three too, still ends the sweep before it frees anything.

## Check
`full_card_test` (time, reads, NO CARD, what an asked sweep frees, a read cut off at each of 100 times on cards of 0.24 to 90 ms access), `mark_test` (`a_card_too_big_to_walk_is_given_up_at_once`, `a_cut_giving_up_never_reads_clean`, `one_failed_read_never_gives_a_card_up`, `a_boot_says_when_it_sweeps`), `sweep_aborts_on_doubt`, `sweep_matches_fsck`.

## Alternatives considered
- **6 s for a boot's own sweep.** A 32 GB card never finished one, library or not.
- **Time for the stock library at boot.** 17 to 24 s, for at most two files' space.
- **Skip a directory's blocks after its end mark.** Most of the time goes there, but a live entry past it is how a damaged directory shows.
- **Three tries, then the halt's toast.** The card's size doesn't change between boots, and the card is good.
- **A larger `max_lost` for an asked sweep.** A directory entry lost to damage leaves a whole tree unreached; only the bound keeps its files from being freed.
- **More CMD0 tries instead of the drain.** A byte 0x01 in the block reads as the card's idle answer.

## Consequences
Seconds of card time in a boot, modelled (read on no unit):

| Card | Own sweep, no library | Own sweep, stock library | Every later boot | Asked sweep, stock library |
|---|---|---|---|---|
| 8 GB | 2.6 | 11.2, unfinished | 0.13 | 16.7 |
| 16 GB | 4.9 | 11.2, unfinished | 0.13 | 19.1 |
| 32 GB | 9.6 | 11.2, unfinished | 0.13 | 23.8 |

- Before, every boot with the library on 16 GB took 10.0 s and read NO CARD. Freeing five clusters adds 0.7 to 3.1 s.
- 32 GB leaves room for about 50 directories of 32 KB (27 ms each) before a boot gives up.
- A cut on an `Unfinished` card strands its clusters until a sweep is asked for. Past `max_lost` (258 clusters of 32 KB, 8 MB) that one ends `TooMany` too, and only a computer's check gets them back.
- A card 0.4.0 left at `Doubted(3)` keeps its toast, CARD NEEDS A CHECK: SWEEP OFF, till a sweep is asked for: one that settles makes the mark clean, one that gives up `Unfinished`.
- A card pulled out of a running unit costs the next operation 0.1 s more, once.
- A card with real damage and no mark still sweeps at every boot, as ADR 0094 has it, now 11 s at most. So does one whose mark never reads.
- Bank 1 shrinks 160 B (default and orbit, over main at 00d167b0): the mark's blocks are worked out from `CLEAN`, which pays for the drain and the splash's line. Bank 2 is unchanged.
- Not proven: that the tester's card finishes its block, and which limit his tree met first; its size is unknown. `status` on his unit would say.

## Sources
- chimera-releases#16; ADR 0048, 0094, 0277.
- SD Physical Layer Simplified Specification, § 7.2 (SPI mode).
- embedded-sdmmc 0.10 `sdcard/spi.rs` (`acquire`'s flush, after SdFat's `SdSpiCard.cpp`).
