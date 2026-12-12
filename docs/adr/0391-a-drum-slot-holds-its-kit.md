<!-- Copyright (C) 2026 Joe Giralt -->
<!-- SPDX-License-Identifier: GPL-3.0-or-later -->

# 0391. A DRUM slot holds its kit

- **Status:** Proposed (2026-12-11)
- **Deciders:** owner (bank 1 growth, below), firmware
- **Applies to:** `chimera-engine/src/project/pool.rs`, `pool/index.rs`, `mod.rs` (`save_part_to`, `load_part`, `program_load`, `program_load_clean`), `marks.rs`, `guard.rs`, `codec/check.rs` (a `Slot`'s records), `kit_library.rs` and `kit_library/kern.rs` (`KitDoor`); `chimera-core/src/ui/midi/program.rs`
- **Would supersede in part:** [0305](0305-a-drum-parts-kit-travels-with-its-library-sound.md) decisions 11 and 17 (a slot load and the Part's mark weigh the Sound alone) and its rejected alternative "the kit inside the pool's slots".

## Context
A pool slot holds a Sound's records and, while the Sound has no map, the Part's kept map record (private #815, #862). It holds no kit, so on a DRUM Part (private #1050):
- SAVE TO PROJ saves the Sound; loaded into another Part, it plays that Part's kit.
- RELOAD and a program change bring back the slot's Sound, never a kit.
- Since ADR 0305 a kit edit makes the Part Edited, and a slot save can't clear it: SAVE PART FIRST on a kit-only edit saves a slot and asks again. It reads as a save that failed.
- A project load marks no kit as kept, so a kit edited before the save reads Clean after the load.

ADR 0305 put the kit in the library file (905 B: a `Kit` of 157 B and 12 `KitSound`s of 58 B, with heads) and rejected the slot for its bank 1 cost. Every place a slot's bytes are written, read, hashed or compared is bank 1's: the entry's writer, `EncodedSound`'s `crc`, `matches`, check and decode, `load_part`, `save_part_to`, a project file's `Slot` context and its pass-1 costs, and the program change's recall.

## Decision
1. **A DRUM Sound's entry ends with its Part's kit**, after the kept map record: the records `KitDoor::put` writes into a library file, unchanged. Another engine's entry holds no kit. Bank 2 closed: no kit is written; the entry is the Sound's alone, as today. A library load's slot holds the file's kit too, its pads with no `KitSound` filled from the Sound (ADR 0269); `Project::needs` counts it, and dedupe takes a slot only when its Sound and its kit both match (`KitDoor::same_kit`). A slot that fits only without its kit MUST keep the Sound and drop the kit, and the load reads lossy (`Pool::store_scratch`, ADR 0312).
2. **The Sound's readers MUST pass kit records over.** `EncodedSound::each` hands `Kit`, `KitSound` and `KitVariety` to no Sound check (`SoundCheck` still refuses them, ADR 0305 decision 19). Only `KitDoor` reads them.
3. **The kit is part of the slot's identity, weighed in bank 2.** `EncodedSound::crc` (a Part's Origin) MUST hash the Sound's records only, never the kit's, so a Part on a DRUM slot another Part saved over reads Stale. `matches` compares the Sound's records only too; `EncodedSound::split_kit` splits an entry at its first kit record (`RecordTag::is_kit_code`). The kit is weighed by `KitDoor::seen`: a new `KitSeen::InSlot(crc)` when the Part's kit's CRC is that of its slot's kit records, so `sound_status`' signature and its callers stay as they are.
4. **A slot's kit lands where its Sound does.** A slot load, RELOAD and a program change of a DRUM entry with a kit land that kit on the Part, through a new `KitDoor` entry that checks the records whole before anything lands: a malformed kit lands nothing. The pool holds only kits `KitDoor::put` wrote or a project's pass 1 checked, so none is expected. An entry with no kit (a 0.4 project's, or one saved with the door closed) leaves the Part's kit: a 0.4 project's Part holds its real kit there, and RELOAD must not wipe it. Another engine's entry leaves the kit, as an engine switch does (ADR 0265).
5. **A project file's `Slot` carries the kit.** The encoder already copies a slot's records whole, so it writes the kit unchanged. On read, the `Slot`'s kit records go to `KitDoor::scan` (`KitDoor::restart` at each `Slot`; each pass ends them in `KitDoor::kit_end`, bank 2's: a kit in part is refused in pass 1, before the load, and a value read as another makes the load lossy; pass 2 builds them on the scratch kit, which `Kits` already has). Pass 1 counts a whole kit's length (`KitBytes`, every record at its full size), not the file's bytes, and `store_scratch` writes the entry with them. Closed, they are passed over and the load is lossy (not Saved): a slot can't keep 905 B unread the way a Part keeps its map.
6. **The status and the guards weigh the kit against the slot.** `kit_state` reads `KitSeen::InSlot` as kept, so `part_status` is Clean only when the Sound and the kit match the slot. `PartSource`'s guard asks SAVE PART FIRST when the Sound is edited, or when the load lands a kit over an unsaved one (`KitDoor::lands_unsaved`), and its witness covers the kit's `KitSeen`; SAVE PART FIRST then saves both and clears it. The PART strip's mark reads `part_status` (ADR 0305 decision 17 kept it on the Sound until now).
7. **A program change lands a slot's kit only when the Part's kit has nothing to lose** (`kit_state` is not `Edited`: its kit matches its own slot, the library holds it, it is `Kit::DEFAULT`, or it is out of play on a Part of another engine), weighed before the load moves the Part's Origin (`KitLanding::Land` or `Keep`). `KitDoor::lands_unsaved` weighs only a DRUM Part's kit the same way, so a kit out of play never asks SAVE PART FIRST. Otherwise the kit stays, and the Sound moves as today. A program change never asks: a Clean Sound loads through `Project::program_load_clean` (bank 2's, as `program_load`), not the guard, so a kit edit drops no change. No recall kit.
8. **The library load's kit guard (ADR 0305 decisions 12-16) and `KitMark` stay.** A kit is also safe when its Part is Clean against a slot (point 6).
9. **Bank 2 holds the kit's work behind `KitDoor`** (S4, 64 B of room, 56 B used): the new entries for the landing, the comparison, a slot's kit end and dedupe's kit match. Bank 1 gains only the calls and the split.

## Check
`kit_library_test.rs`: `a_drum_slot_holds_its_kit` (SAVE TO PROJ, a load into another Part, RELOAD, a project's save and load: the kit lands, the Part reads Clean), `a_slot_with_no_kit_leaves_the_parts` (point 4, and no kit in another engine's entry) and `a_library_or_slot_save_holds_the_kit` (point 8; it asserted ADR 0305's old rule as `only_a_library_save_holds_the_kit`). `midi_program_test.rs`: `a_drum_slots_kit_lands_only_over_a_kit_with_nothing_to_lose` (point 7). `kit_library_closed_test.rs`: a closed-door project load is lossy (point 5). `kit_library_test/slot.rs`, from the review: `a_library_loads_slot_holds_the_files_kit`, `a_library_load_dedupes_on_the_sound_and_its_kit` (point 1), `a_save_over_a_drum_slot_stales_its_other_part` (point 3), `a_slots_kit_in_part_is_refused_before_the_load`, `a_slots_kit_read_as_another_is_lossy` (point 5), `a_kit_out_of_play_never_asks_before_a_slot_load` (point 7); `pool.rs`'s `a_scratch_that_fits_only_without_its_kit_drops_the_kit` and `kern.rs`'s `a_whole_kit_costs_whole_kit_bytes`. All but the no-kit test failed before the change. `just check-bank1` holds the raised lines.

## Alternatives considered
- **ADR 0305's status quo:** the four symptoms above stay.
- **A recall kit for program changes:** the Part's kit kept beside its recall Sound. 964 B a Part, 5,784 B more D2 for six, which D2 doesn't have to spare.
- **A slot with no kit resets the Part's kit to the default:** RELOAD would wipe every 0.4 project's kits.
- **The kit kept unread when the door is closed:** 905 B a DRUM slot of RAM outside the arena.
- **`KitMark` removed:** a library save puts the kit in no slot, so it is still the only record that the library holds it.

## Consequences
- A DRUM slot costs 905 B more of the 160 KiB arena; the meter shows it. A 0.4 build reading a project saved by this one finds kit records in a `Slot` and refuses it as `Corrupt`; no user has one yet.
- **Bank 1 grows by 1,336 B on `orbit`, an ADR 0198 exception; the owner approved 1,320 B on 2026-12-11 (the spike's measure), and the 16 B past it are the review's bug fixes, flagged to the owner** (907,796 → 909,132 B, on main 03b61fbc merged in, stamped clean). The other sets grow by 1,272 B (`bench-tape`) to 1,456 B (`bench-orbit`); every line in `tools/bank1-budget.txt` is raised by its own measure. A compile-only spike of decisions 1–7 measured 1,320 B on `orbit`.
- **Bank 2 grows by 928 B on `orbit`** (749,376 → 750,304 B), 928 B on `default` and 992 B on `bank2-gate`; `tools/bank2-budget.txt`'s lines are raised by each. The kit's next code goes to another region's groups.
- **RAM:** `ProjectCheck` +6 B (its `KitScan`, measured on the host before the review dropped a `u16`; not measured since). `Kits` and the recall copies are unchanged. Each DRUM slot takes about 905 B more of the 160 KiB arena (ADR 0305's file figure, not measured in the pool).
- No cycles a voice: everything here runs on the UI thread.
- Open: factory DRUM Sounds (`template.rs`'s compile-time entries) carry no kit until the factory blob is rebuilt with them.

## Sources
- private #1050; private #815, #862 (the map record in a slot).
- ADR 0043, 0087 (the pool), 0198 and 0251 (bank 1 frozen), 0224 (program changes), 0253 (KEEP MAP), 0265 (the kit on the Part), 0305 (the kit in the library).
