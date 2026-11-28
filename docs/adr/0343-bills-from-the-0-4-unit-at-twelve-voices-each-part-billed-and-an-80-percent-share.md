# 0343. Bill from the 0.4 unit at twelve voices, bill each sounding Part, and give audio 80 %

- **Status:** Proposed (2026-11-25), accepted at merge
- **Deciders:** owner (the 80 % share and its UI cost, the re-bills, RES kept at its 0.4 bill: 12-voices plan, phase 2), firmware (bench, bills)

## Context
Phase 1 (ADR 0341) made the pool twelve. Which Sounds reach twelve is the bill's, and the unit showed three things (12-voices plan, phase 1 bench, rev V at 480 MHz):
- Admission books bills at the 75 % share; a 1 OP Sound caps at 11, the INIT ALGO at 8.
- Each sounding Part's fixed overhead (about 230 a sample, ADR 0262) was unbilled: it ran in the UI's share. Billed at 80 % without it, six Parts' worst block would reach the load net (ADR 0262: 95.4 %).
- Bills disagreed with the 0.4 readings both ways: RES, BOWED, SYMP and VA over, the heavy ALGO rows, SVF FB and TAP FREQ under (by 4 to 24 %).

The bench could not read ALGO past nine voices (private #1154: note 36 + 12v passed 127); its rows now play twelve distinct notes. Every ALGO, VA, ROUTING and STRESS row was then read at 0 to 12 voices on origin/0.4 (`096d58f2`, 2026-11-25), worst block per count, each effect at its worst and every send at ½. Bills follow ADR 0262's method: each term at or over the worst marginal slope (W) of the rows that hold it, and ALGO's and VA's at their top voice (the 8th voice's increment, note 120) where that is costlier.

The shipping build had no performance gate (chimera-releases#41, item 10). `tools/accept_scene.py` (`just accept-scene`) is one: on the firmware the unit runs, six Parts on their own channels (Part 6 the MPE upper zone's master, four note channels bending and pressing), NEW's Sounds by program change, ORBIT playing, 24 keys held past the pool and re-struck, the built-in CCs in 20 ms bursts, the sends woken from 0 near the voice limit, the Part EQ, SMART EQ and the compressor's key turned on mid-scene, the USB audio recorded. It starts from the loaded project as saved. Every second it reads `stats`; it fails on no reading, a console ERR, ORBIT not playing, an overrun, a shed, a desync, a dropped MIDI event, a stream underrun or a block past 90 % of the deadline. `--heavy` makes Parts 1 to 3 RES48, SYM+ and A16+17.

## Decision
1. **Each sounding Part is billed (R4).** `PART_FIRST` is 280: the costliest row's first voice over its worst slope (W1 − W0 − W: CLEAN MOVE and LADDER SWEEP 277; the knob-move rows of ADR 0262 point 4 excluded). `PART_REST` 274, with the Part's knobs (`Knobs::COST`, 6), its EQ (ADR 0296) and MODAL's bank's cold first voice (`BANK_FIRST` 95: RES48's first voice reads 371, 91 over `PART_FIRST`), are the Part's terms: `reserved()`'s once for each Part with a booked voice or one still heard on its bus (a stolen voice fading), and the shed loop's, never a voice's slot (0.4 put the knobs on the first voice's slot; private #1157's review). A Part's first note is picked with its terms in `reserved` and its voice booked without them. A voice stolen from another Part is judged billed the costlier of the note and its fade, as `fade_from` books it (0.4's pick credited the victim whole, which held only while nothing else was added), and a voice waiting out its fade bills no held extra of the new Part's (its old engine, read against the new Part's params, billed RES's whole bank over ALGO).
   - A voice stolen from a Part that sounds on frees only its own bill.
   - A Part's first note that one steal would admit but for `PART_REST`, two with it, takes exactly rule 3's two oldest it may steal (never MONO), or none (`AdmitDoor::make_room`, `instrument::room`, bank 2's S4 groups): the second fades out (a shed), the first is the note's, which waits out its fade billed the costlier of the two (ADR 0091), so nothing new sounds till both have faded. It sheds nothing for a note it then refuses. Everywhere else rule 4 is 0.4's (one victim).
2. **Audio's share is 80 %** (`AUDIO_BUDGET_PERCENT`; ADR 0124's 75 %). Rev V books 8,000 a sample, rev Y 6,666.
   - ADR 0124 read the UI loop about 1.5 times slower at 80 % than at 70 % under a full load (1.2 times at 75 %). MIDI timing is unchanged: the DIN interrupt fills a queue the audio block drains.
   - The formant gate keeps the share it was worked out of (`GATE_SHARE` 7,500, ADR 0262), so every patch that loaded still loads.
3. **Re-bills from the 0.4 rows at 12 voices** (cycles a sample):

   | Term | Was | Now | Rows that set it |
   |---|---|---|---|
   | ALGO `COST_BASE` / `COST_OP` / `COST_LINK` / `COST_FEEDBACK` | 370 / 60 / 8 / 1 | 352 / 78 / 11 / 2 | 6 OP top 891, CHAIN W 928, WC top 988, A16+17 W 987 over 1 OP 509: WC's 1.30 times 0.4's table terms; BASE + OP stays 430 |
   | ALGO `COST_NOIS` / linked | 95 / 125 | 109 / 134 | NOIS top 539 beside a table operator at 78 |
   | ALGO `COST_FRMT_ONE` / `COST_FRMT` | 220 / 230 | 230 / 240 | a FRMT bills at least the gate's frozen charge over the table operator it replaces |
   | MODAL `COST_STRING` / `BODY` | 330 / 80 | 305 / 70 | MDL STR0 415, STR 479, STR+ 650 (their slack) |
   | MODAL `COST_BOWED` | 640 | 550 | MDL BOW 639, BOW+ 681 (BOW+'s slack, 90) |
   | MODAL `COST_SYMPATHETIC` | 740 | 685 | MDL SYM0 689, SYM 751, SYM+ 1,027 (SYM+'s slack, 55) |
   | MODAL `COST_BANK` / `COST_MODE` | 400 / 45 | 400 / 45, kept | MDL RES 989 and RES48 1,284 read far under, but its strikes don't: the heavy scene read 97 % with RES at 270 / 19 (owner, 2026-11-26: kept; strike billing is phase 3); the first voice's extra is `BANK_FIRST`'s |
   | VA `COST_MIX` | 530 | 510 | VA OFF top 670, the costliest MIX row |
   | VA `COST_FM` | 580 | 590 | FM top 745 and 751 against 741 |
   | VA `COST_WAVE_MOVE` (a route on WAVE) | 50 | 80 | VA WAVE top 748 over MIX's 671 |
   | `ModRouting::DEST` | 5 | 7 | (VEL 7R − VEL 1R) / 6, 6.2 |
   | `CLEAN_OPEN_COST` (new: CLEAN's open top under taps or FB, ADR 0338) | 0 | 185 | TAP FREQ top 901 and SVF FB W 846, both billed 718 |
   | `FxBus::COST_NO_TAPE` | 1,190 | 1,255 | BUS+V 1,251 (the whole bus with six voices' cache traffic); DLY+REV awake 1,203 |

   Whole voices, before → after: 1 OP 513 → 513; ALT 633 → 669; 6 OP 813 → 903; CHAIN 853 → 958; WC 883 → 1,003; A16+17 915 → 1,047; INIT MODAL (STRING with BODY) 523 → 488; STRING bare 443 → 418; BOWED 753 → 663; SYMP 956 → 891, bare 876 → 821; RES and RES48 as 0.4 bills them (1,953, 2,673), and 95 on a RES Part's first voice; VA MIX 691 → 671; VA FM 741 → 751; TAP FREQ and SVF FB 718 → 903. The re-read bench (the new bills, 2026-11-25) holds every ALGO and VA row at or over its reading.
4. **The guard is re-based** on these rows: `sound_bill_test` models every factory Sound from the 0.4 readings (ALGO's scale 1.30, FRMT's 0.87, NOIS's 0.86, the filter, route and FX terms read again). NOIS bills at or over its reading (ADR 0262 left it 2 and 9 short). Each factory Sound's first voice bills at or over its model's costliest first-voice reading. The routing rows still under their reading are pinned (3 LFO 25, VEL 4R and 7R 15). `KNOWN_UNDER`: VOWEL BUZZ and THROAT SING −4 (a 2040 tap, read from CLEAN's row less CLEAN's open top) and NYLON −1.

## Alternatives considered
- **The plan's targets for BOWED (627), SYMP (756) and STRING (its plain reading).** Their worst-case rows (BOW+, SYM+, STR0 and STR+) read over those: the bill would sit under its own worst block. Each model's cut is the least slack among the rows that hold its term.
- **A Part's terms on its first voice's slot**, as `Knobs::COST` was in 0.4. A steal of that slot "frees" terms its Part still owes, and the next recost sheds the newest note instead (Part 2's first note into Part 1's full chord sounded and was dropped a block later), and the terms can land on a dying slot the shed check doesn't count.
- **`PART_FIRST` at RES's 371.** It would bill every Part for one model's cold code; RES's first voice carries its own `BANK_FIRST`.
- **Raising `FB_COST` and `TAP_SHAPE_COST` for CLEAN's open top.** No factory Sound uses FB, and the two tapped ones play the 2040, which has no open top: they would have lost a voice for a path they don't run.
- **85 %.** Six Parts would overrun the deadline (ADR 0262).
- **Billing the FX bus by what is awake (ADR 0261) in this change.** See Consequences.

## Consequences
- **Sound:** every render is bit for bit where admission does not bind. The ORBIT fixture, dense and midi_clock songs are admission-bound: their audio hashes are re-pinned, and `orbit_with_no_budget_plays_as_0_4_did` holds all four, with no budget in the way, at origin/0.4's hashes. The AUDIO page draws its share line at 80 %.
- **The acceptance scene on the unit** (60 s, rev V; worst block in percent of the 640,000-cycle deadline): 0.4.0 at 75 % reads **94 %** (fails the 90 % gate, one point under the load net), this change at 75 % **83 %**, at 80 % **84 %**. No overrun, shed, desync, MIDI drop or stream underrun in any; the UI loop's peak 26.5 ms on 0.4.0, 14.6 and 14.7 ms here. About six to seven voices sound across the six Parts where 0.4.0 sounded seven to eight.
- **The heavy set** (2026-11-26, 8c8930d2): with RES re-billed to its rows (270 + 19 a mode) the worst block read **97 %**, two load sheds, at re-strikes while the booked share was 78 to 83 %: RES's strikes, six voices of it admitted. With RES at 0.4's bill, as decided, it reads **92 %** and sheds nothing (0.4.0: 89 %): the 80 % share near full booking with the block floor and the heavy Sounds' onsets unbilled, under the 95 % net, over the scene's 90 % gate. The owner accepted the revert at 92 % (2026-11-26), under the 95 % net, with RES's strikes billed in phase 3: `accept_scene.py --heavy` gates at 92 %, the default set at 90 %.
- **Voices on the unit, one Part, 14 keys held** (0.4.0 at 75 %, pool 8 → this change at 80 %, pool 12): INIT ALGO 7 → 7; ALGO 1 OP (INIT ALGO, five operators at 0) 8 → 11; VA MIX 7 → 8; MODAL STRING 8 → 12; TX BASS and TX EPIANO 8 → 8; MORPH PAD and MORPH KEYS 6 → 6; SAW LEAD 8 → 10. TAPE by its bill (no console path sets a source): ONESHOT 12, LOOP 9, streamed notes at most 8 (ADR 0341). The median factory Sound bills 909 (879): 7 voices either way.
- **Owner decisions:** the multi-Part trade-off below is accepted, and so is a BANK chord limiter ceiling of 8.0 dB (`BANK_CHORD_LIMITED_DB`; 2026-11-25). RES's re-bill is reverted to 0.4's 400 + 45 a mode, and billing its strikes is phase 3 (2026-11-26).
- **Multi-Part:** each sounding Part takes 274 of the room, so three or more Parts have less room than 0.4 left them unbilled: that unbilled room is what took the scene to 94 %. ORBIT's five Parts are the case to watch.
- **Where light Sounds' picks differ from 0.4** (the allocator itself matches 0.4's pick for pick: `voice_alloc_differential_test`, `voice_alloc_baseline_test`, at real budgets; there is no 0.4 Instrument to diff against): a Part's first note needs room for its terms beside its voice (refused, or `make_room`, where 0.4 admitted it with one steal or a free voice); every sounding Part's terms shrink the room (Multi-Part, below); a stolen voice's fade is billed the costlier of the two at the pick, so a first note no longer books its terms over the budget; and a voice waiting out a fade from another engine no longer bills that engine's held extra twice, so a steal 0.4's bills would shed a block later now stands.
- **A Part's first note under a full budget** takes two voices where 0.4 took one, and waits out both fades. With heavy voices of two new Parts entering one full budget at once, the second may be refused.
- **MODAL RES:** keeps 0.4's bill, so its voice count and the limiter rule stand as in 0.4 (the 8.0 dB ceiling holds what a re-bill would need). Its strikes cost more than its rows' worst slope, which a phase 3 bill must cover before RES can be billed nearer its steady reading.
- **Known under the readings, small:** routing rows read up to 6 % over their bills by the worst slope (3 LFO 25, VEL 4R and 7R 15, pinned in `sound_bill_test`; SOFT RT, SEM STAB, SOFT, A LEVEL and LP24 HOT 7 to 15). They run in the 20 % share beside the block floor (about 160, unbilled, ADR 0262). SEM SWEEP (−32) and LADDER SWEEP (−26) step CUTOFF every block with no route: knob moves, which ADR 0262 point 4 leaves unbilled in the UI-move headroom (ADR 0061); a knob glide's bill (ADR 0117, 5) covers a part of it. Phase 3.
- **The formant floor** (three voices with a FRMT, 2026-10-12) holds on the shipping bus for the synthetic worst FRMT patch beside a Part's overhead; beside the master tape's bus it gets two. The gate stays 0.3's (ADR 0262).
- **The awake bus** (ADR 0261) waits: it needs a dynamic bus term in bank 1, which this change spent on `part_terms`, and the WAKE NOTE and WAKE SEND rows under ORBIT on the shipping build. The re-read table (no voice: asleep 520, chorus 630, delay 805, reverb 907; all 1,251, delay and reverb 1,204) is its input. Phase 3.
- **Flash:** bank 1 under its shipping lines (default 897,216, ORBIT 912,024); the fault-inject and filter-probes sets' lines rise 72 B (`part_terms` and the door call). Bank 2's lines rise +288 (default, bank2-gate) and +448 (ORBIT) for `make_room` and the bills. S0-S3 has 704 B left on ORBIT.

## Sources
- `12-voices-plan.md`, `12-voices-phase0.md`, `12-voices-phase1-bench.md` (chimera-tester-designs); the phase 2 bench screens and scene logs in (private notes) (`base-bench-*.txt`, `v2-bench-*.txt`, `scene-*.txt`, `voices-*.txt`).
- private #1036, private #1154, private #883, private #448, private #329, private #504; joegiralt/chimera-releases#41 (items 8 and 10).
- ADR 0026, 0124, 0218, 0261, 0262, 0272, 0273, 0275, 0338, 0341.
