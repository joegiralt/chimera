<!-- Copyright (C) 2026 Joe Giralt -->
<!-- SPDX-License-Identifier: GPL-3.0-or-later -->

# 0372. Vary each DRUM hit, and RANDOMIZE a pad or the kit

- **Status:** Accepted (2026-12-02; decision 5's level re-accepted by the owner 2026-12-03)
- **Deciders:** owner, firmware
- **Applies to:** `chimera-engine/src/dsp/drum/{variety,view,engine}.rs`, `chimera-engine/src/dsp/drum/laws/reads.rs`, `chimera-engine/src/dsp/drum/types.rs`, `chimera-engine/src/project/{codec/kit.rs,kit_library.rs}`, `chimera-engine/src/randomize{.rs,/kern.rs,/kern/drum.rs}`, `chimera-core/src/ui/{edits.rs,view/*.rs}`, `docs/guide/RANDOMIZE.md`
- **Supersedes in part:** [0232](0232-randomize-rolls-a-part-s-sound-from-a-seed.md), its rejection of a base copy, for kits only

## Context
chimera-releases#52 asks for DRUM VARIETY in 0.4.1 (other engines' stays 0.5) and RANDOMIZE on one pad or the kit; today RANDOMIZE on DRUM barely touches a kit. The owner took the design's recommendations ("yes to all", 2026-12-02): the shared "player" draw, pad VARIETY 0–127 in KEYS D, KIT VARIETY 0–200 % scaling the pads in KIT F, no pitch on TONAL notes, a free-running seed, factory kits at 0, a base copy for RANDOMIZE's undo, and bank 1 allowed 150–300 B under [0251](0251-bank-2-full-features-may-go-to-bank-1-below-8-kb.md). No other reason given.

## Decision
1. A hit MUST draw once at its strike (`Instrument::strike`: CUT and STACK re-hits and a hit that waited out a fade each draw) and keep it while it rings; nothing a sample.
2. The draw MUST move each knob after its law, before its machine's resolve (`KnobReads`), clamped to the knob's range; a count never moves.
3. It MUST use the hit's `HitSeed` on a stream salted for VARIETY: the Part's seeds and every hit's noise stay as they were.
4. A hit's amount is pad × KIT, published per pad in `KIT_VIEW`. At 0, with the door closed or without TAPE, a hit MUST play as set, bit for bit; closed, both cells read NEEDS UPDATE.
5. `variety::ROWS` holds one row a machine; without one, no draw. Pitch MUST NOT move on a TONAL note. The level gain only falls, but a harder hit is louder (owner, 2026-12-03: "harder is louder"): its F cells (CLICK, DRIVE, NOISE, SNAP, HARDNESS) rise with it. Over 48 hits at pad 127 the loudest varied KICK peaks +1.27 dB over the hit as set at KIT 100 % and +1.85 dB at 200 %; every other machine's loudest stays within 0.5 dB. Never varied: MACHINE, tuning, counts, PAN, CHOKE, RETRIG, the pad pages, COWBELL's BUMP, IMPULSE's SWEEP, SWEEP TIME and WIDTH; an IMPULSE hit whose pitch would change its pulse pace keeps its knobs.
6. The draw is the player's: one shared "how hard" draw moves the level and the F cells (0.7 of each F cell's draw), every other cell draws alone, each triangular.
7. `KitVariety` (0x0026, not critical, 13 B) MUST follow a Part's `KitSound`s, in project and library files, only when the kit varies. Absent: pads 0, KIT 100 %. Wrong length `Bounds`; a second, or one before its `Kit` or in another engine's file, `Corrupt`; out of range held and lossy.
8. On DRUM, RANDOMIZE MUST roll pads, never the Sound: TARGET (F) picks PAD or KIT, rolls nothing itself, and is dimmed off DRUM. Each pad's stream is (seed, dimension, pad). Windows centre on the machine's defaults: PURE ±16, RICH ±40, WILD ±64 steps; a hat's NOISE and HIGH PASS and a shaker's HARDNESS never past PURE, a hat's LOW PASS never; the pad CUTOFF only falls, at most two octaves. Kept: MACHINE, tuning, LEVEL, PAN, CHOKE, RETRIG, VARIETY, AMP MODE and VEL, TONAL, KIT VARIETY, and what bills.
9. Every DRUM roll MUST start from a base copy of the kit (`KitBase`), held while the kit's records still match its last roll (their CRC) and replaced when the kit is edited or another Part rolls. All four amounts at OFF restore the selected pad, or with KIT every pad.

## Check
`drum_variety_test` (bit-identity at 0 at any KIT, the seed sequence, every strike drawing, the loudest-hit bound (KICK 2 dB, the rest 0.5), the view's TONAL flag), `drum_variety_draw_test`, `drum_variety_codec_test`, `drum_variety_roll_test`, `drum_variety_door_test`, `kit_library_test`, `factory_kits_variety_test` (the eight kits at 0; `drum_variety_kit` pins the stream), `drum_nav_test`, the screen goldens, `just check`'s bank budgets.

## Alternatives considered
- **Before the law:** a kick's PITCH step is 19 cents. **After resolve:** derived cells drift from their knob.
- **Independent draws:** rendered beside the player; the owner took the player.
- **Additive KIT VARIETY:** a pad at 0 would vary.
- **No base copy:** RELOAD doesn't restore a kit ([0305](0305-a-drum-parts-kit-travels-with-its-library-sound.md)).
- **WILD over a knob's whole travel:** a hat's NOISE drowned the kit (+17 dB), a shaker's HARDNESS silenced it (−28 dB).
- **A hard hit giving its F cells' lift back (KICK 2.5 dB):** the loudest kick at the set level; the owner chose harder is louder.
- **Base keyed on the project's revision:** any edit, a CC on another Part, dropped it.

## Consequences
- Over ef538be1, `CHIMERA_STAMP_CLEAN=1` release builds: bank 1 +108 B (default), +100 (orbit), +76 (bank2-gate), inside the owner's 300; bank 2 +5,824, +5,920, +5,856 B, in S4-S5. ITCM +312 B, D2 +984 B (the base kit, inside [0341](0341-the-pool-is-twelve-voices-and-d2-gives-it-room.md)'s 3,024 B). The project's `KitVariety` codec is bank 2's, behind `KitDoor`: with the door closed a load keeps the record's 13 bytes unread on the kit (`Kit::kept_variety`, 16 B a kit of ITCM) and a save writes them back, as MIDI maps' are kept, so a closed door never drops VARIETY.
- Per varied hit about 1,300 instructions (static count on the release ELF), under the 2,000-cycle gate; DWT reading on the unit owed. Nothing a sample; no bill moves.
- A varied DRUM start adds about 20 cycles a sample (+12 %) over [0366](0366-a-blocks-live-note-ons-start-as-its-room-allows.md)'s fitted START (175), which onset pacing doesn't model; owed in the unit DWT reading: a varied start well over 175 gets START a DRUM-varied term.
- The table's figures are starting values, set by ear.
- Follow-ups: KIT VARIETY's NRPN and MIDI MAP (chimera#49), a REPEAT seed on transport start (chimera#50), voicing factory kits (chimera#51).

## Sources
chimera-releases#52; ADR 0232, 0251, 0265, 0270, 0287, 0305, 0341; lowbias32 (C. Wellons, "Prospecting for Hash Functions", 2018).
