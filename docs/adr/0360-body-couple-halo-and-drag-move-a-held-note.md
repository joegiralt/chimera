# 0360. Let BODY, COUPLE, HALO and DRAG move a held note

- **Status:** Accepted (2026-12-01)
- **Deciders:** owner (asked that these bugs be fixed in 0.4.1; accepted which knobs move and which stay), firmware (which knobs)
- **Supersedes in part:** [0112](0112-every-parameter-declares-its-motion.md) point 7 (BODY, COUPLE, HALO and DRAG leave the note-on list)

## Context
ADR 0112 declared a set of MODAL and TAPE parameters note-on and left whether they should move a held note to its own issue (private #423). Each was judged by three things: whether the sounding note still has what the knob changes, whether a turn can be smooth every sample, and whether a render in which nothing turns stays bit-identical at next to no cost.

## Decision
1. **BODY, COUPLE and HALO** (MODAL) are `Smoothing::Own`: the model glides each setting, in its own 0..1 (`modal::live::Live`), by a one-pole of the knobs' 30 ms a block, each block's move ramped over its samples. A note's first block takes its settings whole. At rest the old loops run: a compare a block each, and a divide for BODY.
   - BODY is a wet gain on the output, outside the loop (`Body::glide`). At 0 its resonances stop and are cleared, so a later turn up starts from silence.
   - COUPLE is the main string's drive into the halo, HALO the halo's level out (`add_gliding`).
   - They stay without routes, as before.
2. **A dip ends no audible note.** Silence is judged on the output, 60 dB under the note's peak. HALO turned under the loudest the note has played (by more than 0.6 %) hides a halo that still rings, so the halo is judged at that loudest, about a carried mean (`peak_of`): its DC, which the voice's blocker takes from what is heard, rings on in the loops for seconds over some notes. BODY turned at all may have moved the note 9.5 dB (its gain lies between 2 and 2/3), so its output is judged that much higher (`quiet_span`). COUPLE needs nothing: the main string is heard whatever it is. All three are off until a knob turns, so an unturned note ends where it did.
   - A dip may still end a note there. In the review's sweep (DAMP 0.2 to 0.6 by BRIGHT, STRUCTURE, BODY and 33 keys) one or two dips of HALO ended 2 of 2,376 notes before the turn back, where the untouched note was 58.7 dB (key 30) and 60.1 dB (key 78) under its peak.
   - A note let go, or left turned, still ends. HALO nudged by 1 % ends it usually within 7 % of where it would have: in the same sweep 21 of 2,376 notes went past that, 16 % at the worst on keys 36 to 84 (key 78, DAMP 0.6) and 38 % on one under 0.4 s (key 99, DAMP 0.2). BODY's dry is not in the halo's judge. BODY turned lengthens the inaudible end by 9.5 dB of its slowest decay.
3. **The bill.** BODY's follows as before: the stored BODY at once, the played one until it lands; BODY turned on from 0 bills its 70, and sheds if they have no room, as before. A note a knob was turned under bills 5 (STRING, `TURNED_STRING`) or 17 (SYMP, `TURNED_SYMPATHETIC`) more to its end, counted on the release ELF by ADR 0118 point 9: BODY gliding 47 instructions a sample against 45 at rest; COUPLE's drive 5.5 against 3.4, HALO's 5.5 against 4.5; `peak_of` 155 a block; 4.2 and 16.6 in all. It is a held bill, a block late: a turn sheds a voice (the oldest released tail, else the newest held note) where the turned notes' 5 or 17 each have no room (`a_turn_sheds_only_where_its_bill_has_no_room`), and so is a note struck mid-sweep into less than its own.
4. **DRAG** (TAPE) is `Smoothing::Own`: FADE's release and SCRUB's pull follow it under a note (`follow_drag`: a compare a block, two `expf` where it moved). Both are one-pole times: they bend a path, never a value. A release already begun keeps its rate. HOLD stays latched at note-on.
5. **The rest stay note-on**, behaviour unchanged: MODAL's EXCITE, COLOR, BURST, MODES and the three ENS; TAPE's START, END and XFADE. END and XFADE already reach a held LOOP at its next pass.

## Alternatives considered
- **EXCITE, COLOR, BURST live.** They shape the strike, which is over.
- **MODES live.** A size the note is billed at; taking modes away cuts them off.
- **ENS MIX and DEPTH live.** Possible without a click, but only with a ramp in the string's inner loop (a cost on every STRING sample, or a second instance of the render); ENS RATE changes the swing its Doppler needs, so it wants DEPTH's ramp too.
- **The Part's knobs (`Smoothing::KNOB`).** Three more knobs cost bank 1 about 350 bytes, and bank 1 is frozen.
- **Gliding the gains.** A land threshold in gain units is 1 % of COUPLE's 0.1: each CC step landed in a block.
- **The turned bill in admission only** (ADR 0117's `recost_with_glide`, so a turn never sheds). ADR 0117 covers a glide that lands in a quarter of a second; this lasts to the note's end. Twelve STRING voices turned would run 60 cycles a sample over the booked share (0.6 % of the deadline), SYMP's worst, four halos and three bare voices, 79 (0.8 %). The load net holds (the heavy scene's 92 % to 92.8, under 95), but that scene reads its own 92 % bound already, so it would be over it.
- **START live.** LOOP could take it at its next pass as it takes END, but a streamed source is filled from START, and a move under it cuts the note.

## Consequences
- Sound: a render in which none of the four is turned under a note is bit-identical.
- A released tail under a newly loaded Sound takes that Sound's BODY, COUPLE and HALO, gliding, as it takes its other knobs (ADR 0316); where they stayed the old note's. A Sound on another engine brings its stored MODAL defaults. A re-strike or a glide steal follows them too.
- HALO at 0 from the note's start hides nothing: turned up after the main string is gone, it finds the note over.
- RAM: TAPE's deck grows 4 bytes; MODAL's none.
- Flash: bank 1 is 160 bytes smaller (ORBIT 144, bank2-gate 168), no line raised: the strike no longer works out BODY's mix or COUPLE's and HALO's gains (the first block does, in bank 2). Bank 2 grows 2.2 KB: the gliding paths and the halo's drive in the S4 groups (`check-door-placed`), 0.5 KB in S0-S3.

## Sources
- private #423, private #419; ADR 0112, 0115, 0118, 0316.
