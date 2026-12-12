<!-- Copyright (C) 2026 Joe Giralt -->
<!-- SPDX-License-Identifier: GPL-3.0-or-later -->

# 0402. Ask before a slot load drops a kit out of play

- **Status:** Proposed (2026-12-12)
- **Deciders:** firmware
- **Applies to:** `chimera-engine/src/project/kit_library/kern.rs` (`SHIPPED_DEFAULTS`, `kit_risk`), `guard.rs` (`SlotKit`), `mod.rs` (`replace_part`, `replace_kit`, `save_part_to`), `marks.rs` (`apply_part_action`); `chimera-core/src/ui/settings/replace.rs`, `part_actions.rs`; any change of `Kit::DEFAULT`
- **Would supersede in part:** [0391](0391-a-drum-slot-holds-its-kit.md) decision 7 (a kit out of play stays, unasked, through a slot load)

## Context
A project stores a kit on every Part. ADR 0391 decision 7 keeps an unsaved kit on a Part of another engine (a kit out of play) when a DRUM slot loads, and says nothing. On the unit (main d0a53cdc, chimera#107) a DRUM slot loaded onto an ALGO Part whose kit nobody had touched: its Sound landed and another kit played. Two causes:

- **An old default reads as an edit.** ADR 0387 changed `Kit::DEFAULT`. A project from 0.4.0 holds that release's default on each Part, which `KitDoor::seen` read as `Unsaved`. The same misreading marked an untouched DRUM Part Edited, asked SAVE PART FIRST and KIT NOT IN LIBRARY over it, and made a program change drop the slot's kit (each reproduced by a test on 0.4.0's own file).
- **Keeping an edited kit silently is wrong.** The user chose a drum Sound and hears another.

UPDATE, offered to the other Parts on a slot a Part saved over, lost a kit the same silent way (chimera#111): a DRUM Part's own kit edit, or a kit out of play on a Part whose ALGO slot a program change's recall let another Part save a DRUM Sound over.

## Decision
1. **A kit equal to any default a project may hold untouched MUST read `KitSeen::Default`.** `SHIPPED_DEFAULTS` lists their CRCs: 0.4.0's, which main's builds kept until ADR 0387, and today's, last. A change of `Kit::DEFAULT` MUST add its CRC and MUST NOT drop or change a shipped one. 0.3.0 and before had no kits.
2. **A slot load that would replace an unsaved kit out of play MUST ask KIT NOT IN LIBRARY first** (`KitRisk::OutOfPlay`), as a library load does (ADR 0305 decisions 12 and 14): REPLACE lands the slot's kit, CANCEL loads nothing, and it opens on CANCEL. The Sound's question, if any, comes first. It is never SAVE PART FIRST: that Part's slot can't hold a kit, so it would ask for ever. `replace_part` can't lose the kit: it returns the question (`ReplaceError::Kit`), and only its confirmation, `Confirmed<SlotKit>`, makes `replace_kit` load. An edit of the Part while the question is open refuses the load.
3. **A DRUM Part's unsaved kit still asks SAVE PART FIRST**, which keeps it in the slot (ADR 0391 decision 6).
4. **A program change still never asks and keeps an unsaved kit**, in play or not; over one with nothing to lose it lands the slot's (`program_landing`).
5. **UPDATE MUST NOT replace a Part's own unsaved kit**, in play or not. `save_part_to` leaves such a Part out of those UPDATE is offered to (`SavedOver::own`), so with none left no prompt opens; the Part stays as it was and its own load of the slot asks, by point 2 or 3. It is weighed before the store: a kit that was the slot's reads `Unsaved` after it, and that one UPDATE does replace. `apply_part_action` refuses a revert over a kit out of play, and any action whose Part's kit changed since it was offered. RELOAD stays offered: it goes through the guard.

## Check
`kit_library_test/shipped.rs` loads a project each release wrote (`fixtures/new_0.4.0.prj`, from tag `preenfm3-v0.4.0`'s code, and `new_0.4.1.prj`) and expects no mark, no question and the slot's kit. `kern.rs`'s `todays_default_is_the_last_shipped` fails when `Kit::DEFAULT` moves and the list doesn't; replacing an entry fails the fixtures. `kit_library_test/slot.rs`: `a_slot_load_asks_about_a_kit_out_of_play`, `a_sound_edited_under_the_kits_question_refuses_the_load`, `a_slot_with_no_kit_asks_nothing_about_one_out_of_play`. `library_ui_test/kit.rs`: `a_slot_load_over_a_kit_out_of_play_asks_about_it`, `a_slot_load_asks_about_the_sound_then_the_kit`. `kit_library_test/update.rs` holds point 5, and `library_ui_test/kit.rs`'s `update_leaves_out_a_part_with_its_own_kit_edit` and `update_does_not_open_with_no_part_to_update` its prompt. `midi_program_test.rs`: `a_program_change_keeps_a_kit_out_of_play`.

## Alternatives considered
- **Compare with `Kit::tone`, the old default's name today:** it isn't what 0.4.0 stored: TOM's NOISE moved from 20 to 10 after it (62700a1c).
- **Migrate an old default to today's at the load:** a DRUM Part playing it would change its sound.
- **Keep the kit and say so in a toast:** the load still isn't what was asked for.
- **One question for the Sound and the kit:** REPLACE would have to name two losses in one line; a library load already asks twice.
- **Weigh only `KitRisk::OutOfPlay` when UPDATE is applied:** a DRUM Part's own edit would still be lost, and the prompt would name a Part it then refuses.
- **Stop offering the revert:** RELOAD is the same offer, and it is the way to the question.

## Consequences
- A user who plays an old default on a DRUM Part and loads over it isn't asked, as with today's default.
- ORBIT, against d0a53cdc: bank 1 910,112 B (−4; point 5 is +96 of it), bank 2 751,968 B (−32). `load_part` now fails with its own `LoadError`, so an `expect` on it no longer links the formatter of every `ReplaceError`, which would have cost 2.5 KB. Voices and RAM: none.
- A Part left out of UPDATE isn't named in the prompt: its mark (`*` or `◦`) is what says it differs from the slot.

## Sources
chimera#107, chimera#111; ADR 0305, 0387, 0391; commit f00c6f97.
