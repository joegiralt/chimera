<!-- Copyright (C) 2026 Joe Giralt -->
<!-- SPDX-License-Identifier: GPL-3.0-or-later -->

# 0391. A DRUM slot holds its kit

- **Status:** Proposed (2026-12-11)
- **Deciders:** owner (bank 1 growth, below), firmware
- **Applies to:** `chimera-engine/src/project/pool.rs`, `pool/index.rs`, `mod.rs` (`save_part_to`, `load_part`, `program_load`), `marks.rs`, `guard.rs`, `codec/check.rs` (a `Slot`'s records), `kit_library.rs` and `kit_library/kern.rs` (`KitDoor`); `chimera-core/src/ui/midi/program.rs`
- **Would supersede in part:** [0305](0305-a-drum-parts-kit-travels-with-its-library-sound.md) decisions 11 and 17 (a slot load and the Part's mark weigh the Sound alone) and its rejected alternative "the kit inside the pool's slots".

## Context
A pool slot holds a Sound's records and, while the Sound has no map, the Part's kept map record (private #815, #862). It holds no kit, so on a DRUM Part (private #1050):
- SAVE TO PROJ saves the Sound; loaded into another Part, it plays that Part's kit.
- RELOAD and a program change bring back the slot's Sound, never a kit.
- Since ADR 0305 a kit edit makes the Part Edited, and a slot save can't clear it: SAVE PART FIRST on a kit-only edit saves a slot and asks again. It reads as a save that failed.
- A project load marks no kit as kept, so a kit edited before the save reads Clean after the load.

ADR 0305 put the kit in the library file (905 B: a `Kit` of 157 B and 12 `KitSound`s of 58 B, with heads) and rejected the slot for its bank 1 cost. Every place a slot's bytes are written, read, hashed or compared is bank 1's: the entry's writer, `EncodedSound`'s `crc`, `matches`, check and decode, `load_part`, `save_part_to`, a project file's `Slot` context and its pass-1 costs, and the program change's recall.

## Decision
1. **A DRUM Sound's entry ends with its Part's kit**, after the kept map record: the records `KitDoor::put` writes into a library file, unchanged. Another engine's entry holds no kit. Bank 2 closed: no kit is written; the entry is the Sound's alone, as today.
2. **The Sound's readers MUST pass kit records over.** `EncodedSound::each` hands `Kit`, `KitSound` and `KitVariety` to no Sound check (`SoundCheck` still refuses them, ADR 0305 decision 19). Only `KitDoor` reads them.
3. **The kit is part of the slot's identity, weighed in bank 2.** `EncodedSound::crc` (a Part's Origin) hashes the kit records with the door open and skips them closed, as it skips a map record (private #862). `matches` compares the Sound's records only, up to the kit's (`EncodedSound::kit_at`). The kit is weighed by `KitDoor::seen`: a new `KitSeen::InSlot(crc)` when the Part's kit's CRC is that of its slot's kit records, so `sound_status`' signature and its callers stay as they are.
4. **A slot's kit lands where its Sound does.** A slot load, RELOAD and a program change of a DRUM entry with a kit land that kit on the Part, through a new `KitDoor` entry that checks the records whole before anything lands (a malformed kit is `ReplaceError::Unreadable`, the Sound not loaded). An entry with no kit (a 0.4 project's, or one saved with the door closed) leaves the Part's kit: a 0.4 project's Part holds its real kit there, and RELOAD must not wipe it. Another engine's entry leaves the kit, as an engine switch does (ADR 0265).
5. **A project file's `Slot` carries the kit.** The encoder already copies a slot's records whole, so it writes the kit unchanged. On read, the `Slot`'s kit records go to `KitDoor::scan` (`KitDoor::restart` at each `Slot`; pass 1 checks them, pass 2 builds them on the scratch kit, which `Kits` already has), pass 1's cost counts their bytes, and `store_scratch` writes the entry with them. Closed, they are passed over and the load is lossy (not Saved): a slot can't keep 905 B unread the way a Part keeps its map.
6. **The status and the guards weigh the kit against the slot.** `kit_state` reads `KitSeen::InSlot` as kept, so `part_status` is Clean only when the Sound and the kit match the slot. `PartSource`'s guard asks SAVE PART FIRST when the Sound is edited, or when the load lands a kit over an unsaved one (`KitDoor::lands_unsaved`), and its witness covers the kit's `KitSeen`; SAVE PART FIRST then saves both and clears it. The PART strip's mark reads `part_status` (ADR 0305 decision 17 kept it on the Sound until now).
7. **A program change lands a slot's kit only when the Part's kit has nothing to lose** (its kit matches its own slot, or is `Kit::DEFAULT`). Otherwise the kit stays and only the Sound moves into the recall copy, as today. No recall kit.
8. **The library load's kit guard (ADR 0305 decisions 12-16) and `KitMark` stay.** A kit is also safe when its Part is Clean against a slot (point 6).
9. **Bank 2 holds the kit's work behind `KitDoor`** (S4, 64 B of room, 32 B used): the new entries for the landing and the comparison. Bank 1 gains only the calls and the skips.

## Check
`chimera-core/tests/kit_library_test.rs` gains a slot round trip (SAVE TO PROJ, load into another Part, RELOAD, program change, project save and load) asserting the kit lands and the Part reads Clean. It fails today: the slot holds no kit. `just check-bank1` holds the raised lines. `midi_program_test.rs` asserts point 7.

## Alternatives considered
- **ADR 0305's status quo:** the four symptoms above stay.
- **A recall kit for program changes:** the Part's kit kept beside its recall Sound. 964 B a Part, 5,784 B more D2 for six, which D2 doesn't have to spare.
- **A slot with no kit resets the Part's kit to the default:** RELOAD would wipe every 0.4 project's kits.
- **The kit kept unread when the door is closed:** 905 B a DRUM slot of RAM outside the arena.
- **`KitMark` removed:** a library save puts the kit in no slot, so it is still the only record that the library holds it.

## Consequences
- A DRUM slot costs 905 B more of the 160 KiB arena; the meter shows it. A 0.4 build reading a project saved by this one finds kit records in a `Slot` and refuses it as `Corrupt`; no user has one yet.
- **Bank 1 grows by 1,320 B on `orbit`, an ADR 0198 exception the owner has not yet approved:** 909,864 B against main's 908,544 B (30061a9a, stamped clean). It was measured on a compile-only spike of decisions 1–7 (`kit-slot-spike`, kept as a patch beside the review, not on any branch): the pool's writer and readers, `load_part`'s landing, the `Slot` context, the guard's call and witness, and the PART strip's mark. The other sets are not measured yet.
- **Bank 2 grows by 544 B on `orbit`** (744,992 → 745,536 B, all in S4): S4–S5 is left with 7,456 B, under ADR 0251's 8 KB warning. The kit's next code goes to another region's groups.
- **RAM:** `ProjectCheck` +8 B (a 6-B `KitScan` and a `u16`, measured on the host). `Kits` and the recall copies are unchanged. Each DRUM slot takes about 905 B more of the 160 KiB arena (ADR 0305's file figure, not measured in the pool).
- No cycles a voice: everything here runs on the UI thread.
- Not in the spike, and owed: a closed-door load marked lossy, decision 7's question asked before the load moves the Origin, the tests in Check, and the other sets' bank-1 lines.
- Open: factory DRUM Sounds (`template.rs`'s compile-time entries) carry no kit until the factory blob is rebuilt with them.

## Sources
- private #1050; private #815, #862 (the map record in a slot).
- ADR 0043, 0087 (the pool), 0198 and 0251 (bank 1 frozen), 0224 (program changes), 0253 (KEEP MAP), 0265 (the kit on the Part), 0305 (the kit in the library).
