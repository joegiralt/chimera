<!-- Copyright (C) 2026 Joe Giralt -->
<!-- SPDX-License-Identifier: GPL-3.0-or-later -->

# 0372. Vary each DRUM hit, and RANDOMIZE a pad or the kit

- **Status:** Accepted (2026-12-02)
- **Deciders:** owner, firmware
- **Applies to:** `chimera-engine/src/dsp/drum/variety.rs`, `chimera-engine/src/randomize/kern.rs` (`roll_part`), `chimera-core/src/console/ed/{describe,since}.rs`, `chimera-engine/src/dsp/drum/types/variety.rs`, `chimera-engine/src/dsp/drum/{engine,laws,params,view}.rs`, `chimera-engine/src/instrument/{admission,start}.rs`, `chimera-engine/src/project/codec/kit.rs`, `chimera-engine/src/storage/record.rs`, `chimera-engine/src/randomize{.rs,/kern/drum.rs}`, `chimera-core/src/ui/{edits.rs,block_registry/drum.rs,settings/leaves.rs}`, `docs/guide/RANDOMIZE.md`
- **Supersedes in part:** [0232](0232-randomize-rolls-a-part-s-sound-from-a-seed.md), its rejection of a base copy (Alternatives), for kits only

## Context
chimera-releases#52 asks for 0.4.1's DRUM half of VARIETY (0.5 keeps the other engines') and for RANDOMIZE on one pad or the whole kit. Today RANDOMIZE on DRUM rolls the Part's filter, which the pads mask, and its shared MOD: it does almost nothing to a kit.

The owner's choices (2026-12-02, "yes to all" on the design's recommendations), no other reason given: the shared "player" draw; pad VARIETY 0–127 beside CHOKE and RETRIG (KEYS D), KIT VARIETY a 0–200 % scaler beside TONAL (KIT F); no pitch variety on TONAL notes; the seed runs freely; factory kits stay at 0; RANDOMIZE's undo is a base copy of the kit (~1 KB of D2); NRPN for KIT VARIETY is a later ticket; bank 1 may grow 150–300 B for this, an exception under [0251](0251-bank-2-full-features-may-go-to-bank-1-below-8-kb.md).

## Decision
1. A hit MUST draw once, at its strike (`Instrument::strike`, so a CUT re-hit, a STACK re-hit and a hit that waited out a fade each draw), and its kernel MUST take the drawn params for its life; nothing is drawn a sample.
2. The draw MUST act on each knob's value after its law and before its machine's resolve (`KnobReads`), so a derived cell (HAT's HIGH PASS, a tom's noise filter) moves with its knob. Each move is clamped to the knob's range; a count (CLAPS) never moves.
3. The draw MUST use the hit's `HitSeed` on a stream salted for VARIETY (`variety::Stream`); it never steps the Part's seed, so the seed sequence and every hit's noise are as before.
4. A hit's effective amount MUST be pad × KIT (`HitVariety::of`), published per pad in `KIT_VIEW`. At 0 (`HitVariety::is_none`), with the door closed, or on a build without TAPE, a hit MUST play as set, bit for bit.
5. The ranges table (`variety::ROWS`) MUST hold one row a machine (`row_of`); a machine without one draws nothing. Pitch MUST NOT move on a TONAL note. Level only falls: the set level is the loudest hit. MUST NOT vary: MACHINE, tuning, counts, PAN, CHOKE, RETRIG, the pad's FLT/AMP/MOD pages, COWBELL's BUMP and IMPULSE's SWEEP, SWEEP TIME and WIDTH; an IMPULSE hit whose drawn pitch would change its pulse pace keeps its knobs.
6. The draw MUST be the player's (`variety::draw`): one shared "how hard" draw moves the level and the F cells together (0.7 of each F cell's draw, the rest its own), every other cell draws on its own, each triangular over −1..1.
7. `KitVariety` (0x0026, not critical, 13 B) MUST follow a Part's `KitSound` records in project and library files, and MUST be written only when a kit varies, so a kit that doesn't writes 0.4.0's bytes. Absent, pads load at 0 and KIT at 100 %; a wrong length is `Bounds`, a second `Corrupt`, a value out of range held and lossy.
8. On DRUM, RANDOMIZE MUST roll pads, never the Part's Sound: TARGET (F) picks PAD or KIT, and turning it rolls nothing. Each pad's stream is (seed, dimension, pad). Windows are centred on the machine's voiced defaults: PURE ±16, RICH ±40, WILD ±64 steps; a hat's NOISE and HIGH PASS and a shaker's HARDNESS never past PURE, and a hat's LOW PASS never; the pad's CUTOFF only falls from open, at most two octaves. Kept: MACHINE, tuning, LEVEL, PAN, CHOKE, RETRIG, VARIETY, AMP MODE and VEL, TONAL, KIT VARIETY, and what bills.
9. Every DRUM roll MUST start from a base copy of the kit (`KitBase`), held while the kit is still its last roll (the project's revision then) and replaced after any other edit or on another Part. All four amounts at OFF restore the base.

## Check
- `drum_variety_test`, `factory_kits_variety_test`: bit-identical at 0 at any KIT on DRUM INIT and all eight factory kits, seed sequence unchanged; every strike draws again; the `drum_variety_kit` hash pins the table and the stream.
- `drum_variety_draw_test`: 10,000 hits a machine at pad 127 and KIT 200 % within bounds, triangular, no pace change, level only down, pitch fixed on TONAL notes.
- `drum_variety_codec_test`; `drum_variety_roll_test`; `drum_variety_door_test` (`just test-bank2`); `golden_test`, `memory_budget_test`, the `ed` schema fixtures, `just check`'s bank budgets.

## Alternatives considered
- **On the knob before its law:** one step of the kick's PITCH is 19 cents, SINE's 57.
- **On the params after resolve:** derived cells drift from their knob.
- **Every cell drawn on its own (independent):** rendered beside the player on the A/B sets; the owner took the player on the recommendation, as a drummer's harder hit is louder, brighter and longer-swept at once.
- **KIT VARIETY additive:** a pad at 0 would vary; the owner wants the kick to stay solid.
- **No base copy, a SAVE FIRST hint:** a kit roll couldn't be undone, as RELOAD doesn't restore a kit ([0305](0305-a-drum-parts-kit-travels-with-its-library-sound.md)).
- **WILD over the knob's whole travel:** a hat's NOISE at the top was +17 dB over the voiced hat and a shaker's HARDNESS at the bottom −28 dB, past `randomize_test`'s −24..+12 dB.

## Consequences
- Measured on `CHIMERA_STAMP_CLEAN=1` release builds over 7cb95453: bank 1 −4 B (default), −20 (orbit), +60 (bank2-gate, its line raised by that under [0251](0251-bank-2-full-features-may-go-to-bank-1-below-8-kb.md); the owner allowed up to 300); bank 2 +5,728 B (default), +5,792 (orbit), +5,696 (bank2-gate), almost all in S4-S5 (16,480 B left on default, 11,968 on orbit). RAM: ITCM +200 B (the view's 24 B a Part, 13 `ed` slots), D2 +968 B (the base kit in `UiState`, inside 0341's 3,024 B). `Pad` and `Kit` keep their size: VARIETY sits in their padding.
- Per hit, above 0: one draw of about ten triangular numbers, a shift a varied cell, an `exp2f` for each cents cell on a Hz knob and one for the level; the resolve it replaces is the same as a plain hit's. Counted statically on the release ELF at about 1,300 instructions, under the design's 2,000-cycle gate; an IMPULSE hit whose pace check fails resolves twice. Nothing a sample; no bill moves. The unit's DWT reading is owed.
- The table's figures are starting values, to be set by ear on the A/B renders.
- RANDOMIZE's TARGET shows on every engine; off DRUM it does nothing.
- The KitVariety record is not behind `KitDoor`: a project's save and load are bank 1's, so a save with the door closed keeps a kit's VARIETY.
- Follow-ups not filed: KIT VARIETY's NRPN and map binding (a disk code for the KIT block); a REPEAT seed on transport start; voicing factory kits with VARIETY.
- `docs/guide/img/randomize.png` predates TARGET; the KIT and KEYS pages' guide screenshots (chimera-releases) predate the VARIETY cells.

## Sources
chimera-releases#52; design `2026-12-02-drum-variety-design.md`; ADR 0232, 0251, 0265, 0270, 0287, 0305, 0341; lowbias32 (C. Wellons, "Prospecting for Hash Functions", 2018).
