<!-- Copyright (C) 2026 Joe Giralt -->
<!-- SPDX-License-Identifier: GPL-3.0-or-later -->

# 0409. Bound the boot's sweep, and finish a cut-off read

- **Status:** Proposed (2026-12-15)
- **Deciders:** firmware (field report chimera-releases#16)
- **Applies to:** `chimera-fat/src/{sweep,mark,store,sd}.rs`, `chimera-engine/src/storage/sweep.rs`, `chimera-board/src/sd.rs`
- **Would supersede in part:** [0094](0094-a-boot-sweep-frees-lost-clusters.md): rule 6 (`MAX_DEPTH` 8, `MAX_DIRS` 256); that `TooDeep` and `NoRoom` count toward the halt; that a missing mark is never made after a doubt; that a sweep runs under `SD_OP_CAP_MS`

## Context
A tester's 0.4.0 showed no card at 12 of 12 boots of 15 to 20 s (his estimate). With the stock `/pfm3/DX7` library deleted (17,345 files, 510 directories, depth 9, about 96 MB), 5 of 5 boots were fast and loaded his project.

A host model of the unit reproduces it (`full_card_test`: that tree on 16 and 32 GB cards of 32 KB clusters, embedded-sdmmc over a byte-level SD card, 0.42 ms a block as ADR 0094 measured):

- Chimera's first save on a stock card leaves the mark `Missing`, which owes a sweep. The sweep reads every block of every directory, 64 each, and either passes a limit (`TooDeep`) or meets the 10 s cap (`Timeout`).
- A doubt made no missing mark, so nothing counted it: every boot swept again.
- The cap ends the operation inside a block. A card that finishes its block before it takes a command answers CMD0 with the block's bytes. The driver gives up after four tries, about 70 bytes in all with the presence check, so the mark's write and both tries of the project's mount read `NoCard`: NO CARD over a good card. embedded-sdmmc and SdFat flush a card for this reason. A card that takes the command loads the project, late.

A 32 GB card spends 9.4 s on its three FAT passes alone, so it can meet the cap with no library on it.

## Decision
1. A sweep MUST stop between two blocks, at `Trigger::patience`: 6 s for a boot's own, 60 s for an asked one. The doubt is `TooLong`. The operation's cap is the patience plus `FREE_MS` (10 s), so freeing starts with its own time.
2. `TooLong`, `TooDeep` and `NoRoom` say the card is big, not damaged (`Doubt::is_size`). The first of them MUST set the mark `Unfinished`, making it if it is missing: no later boot sweeps, and no toast shows. Saves leave it as it is.
3. An asked sweep (`sweep`) MUST run over `Unfinished`, and one that settles makes the mark clean.
4. `MAX_DEPTH` is 16. There is no limit on directories: a loop is a cross-link, and the patience bounds the time.
5. A re-init of a mounted card MUST first clock `DRAIN_BYTES` (565) with CS low (`SdBus::drain`). An empty slot is asked as before.
6. Nothing else of ADR 0094 moves: any doubt, these three too, still ends the sweep before it frees anything.

## Check
`full_card_test` (time, reads, NO CARD, what an asked sweep frees, a read cut off at each of 59 times), `mark_test` (`a_card_too_big_to_walk_is_given_up_at_once`, `a_cut_giving_up_never_reads_clean`), `sweep_aborts_on_doubt`, `sweep_matches_fsck`.

## Alternatives considered
- **A longer cap, the sweep finishing at boot.** 19 s on the modelled 16 GB card, for at most two files' space.
- **Skip a directory's blocks after its end mark.** Most of the time goes there, but a live entry past the mark is a doubt that keeps a damaged directory's files.
- **Three tries before giving up, and the halt's toast.** The card's size doesn't change between boots, and CARD NEEDS A CHECK is wrong for a good card.
- **More CMD0 tries instead of the drain.** A byte 0x01 in the block reads as the card's idle answer: the model then failed with a card error.

## Consequences
- On the modelled cards: one boot of 6.2 s (14,953 reads), then 0.13 s (264 reads). Before, every boot took 10.0 s (24,251 reads) and read NO CARD. An asked sweep takes 19 s on 16 GB and 24 s on 32 GB behind the splash.
- A 32 GB card of 32 KB clusters (modelled) never finishes a boot's own sweep, library or not: comparing its FATs alone takes 6.3 s. Its space after a cut comes back only by an asked one.
- A cut on a card marked `Unfinished` strands its clusters until a sweep is asked for.
- Bank 1 shrinks 400 B (default), 408 B (orbit): the mark's blocks are worked out from `CLEAN`.
- Not proven: that the tester's card finishes its block, and which limit his tree met first; its size is unknown. `status` on his unit would say. The times are modelled, not read on a unit.
- A card with real damage and no mark still sweeps at every boot, as ADR 0094 has it, now 6 s at most.

## Sources
- chimera-releases#16; ADR 0048, 0094, 0277.
- SD Physical Layer Simplified Specification, § 7.2 (SPI mode).
- embedded-sdmmc 0.10 `sdcard/spi.rs` (`acquire`'s flush, after SdFat's `SdSpiCard.cpp`).
