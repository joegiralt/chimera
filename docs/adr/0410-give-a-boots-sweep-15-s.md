<!-- Copyright (C) 2026 Joe Giralt -->
<!-- SPDX-License-Identifier: GPL-3.0-or-later -->

# 0410. Give a boot's sweep 15 s

- **Status:** Accepted (2026-12-16)
- **Deciders:** owner (the 15 s limit); firmware (the fit)
- **Applies to:** `chimera-hal/src/store.rs` (`BOOT_PATIENCE`), `chimera-fat/tests/full_card_test/**`
- **Supersedes in part:** [0409](0409-bound-the-boot-sweep-and-finish-a-cut-off-read.md) decision 1 (11 s for a boot's own sweep)

## Context
ADR 0409 chose 11 s so that a 32 GB card with no stock library finishes its own sweep, modelled at 9.6 s. The model read a block in 0.42 ms, ADR 0094's reading of the owner's unit.

The same unit and 16 GB card (32 KB clusters) on 0.4.1 (016e2e9d, rev V, 2026-12-16), from `status` after three asked sweeps:

| Phase | Blocks | Read | ADR 0094's |
|---|---|---|---|
| Compare | 7,594 | 3.84 to 3.94 s | 3.2 s |
| Mark | the card's own files | 0.38 to 0.39 s | |
| Count | 3,797 | 1.84 to 1.85 s | 1.6 s |

About 0.5 ms a block. Why it is slower than ADR 0094's isn't known. At that speed the model's 32 GB card needs 11.5 s and gave up at 11 s at every size of tree: it would be `Unfinished` after its first save, and no boot would free what a cut left.

## Decision
1. `BOOT_PATIENCE` MUST be 15 s. ADR 0409's other decisions stand, the 60 s of an asked sweep too.
2. `full_card_test`'s card MUST read at the speed above (`ACCESS`).

## Check
`an_ordinary_card_is_swept_at_the_boot_after_a_cut` (fails at 11 s), `a_block_takes_what_the_unit_measured`, `a_full_stock_card_boots`.

## Alternatives considered
- **Keep 11 s.** No 32 GB card as fast as the owner's would finish.
- **12 or 13 s.** Passes on the owner's card, with no room for a slower one or for more directories.
- **Count during the compare, a third fewer reads.** The count needs the mark first, which needs the compare's verdict.

## Consequences
Seconds of card time in a boot, modelled at that speed:

| Card | Own sweep, no library | Own sweep, stock library | Every later boot | Asked sweep, stock library |
|---|---|---|---|---|
| 8 GB | 3.1 | 15.2, unfinished | 0.15 | 20.1 |
| 16 GB | 5.9 | 15.2, unfinished | 0.15 | 22.9 |
| 32 GB | 11.5 | 15.2, unfinished | 0.15 | 28.5 |

- A boot over the full stock library now takes up to 15 s once, where 0409 had 11 s.
- 32 GB has about 3 s of room: a card a quarter slower, or some 100 directories of 32 KB.
- The watchdog isn't involved: a boot's sweep ends before `watchdog::start`, and every card read beats the UI's heartbeat.
- 32 GB itself hasn't been read on a unit.

## Sources
ADR 0094, 0353, 0409; chimera-releases#16.
