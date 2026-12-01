# 0360. Let BODY, COUPLE, HALO and DRAG move a held note

- **Status:** Proposed (2026-11-30)
- **Deciders:** owner (asked that these bugs be fixed in 0.4.1), firmware (which knobs)
- **Supersedes in part:** [0112](0112-every-parameter-declares-its-motion.md) point 7 (BODY, COUPLE, HALO and DRAG leave the note-on list)

## Context
ADR 0112 declared a set of MODAL and TAPE parameters note-on and left whether they should move a held note to its own issue (private #423). Each was judged by three things: whether the sounding note still has what the knob changes, whether a turn can be smooth every sample, and whether a render in which nothing turns stays bit-identical at next to no cost.

## Decision
1. **BODY, COUPLE and HALO** (MODAL) are `Smoothing::Own`: the model glides each setting, in its own 0..1 (`modal::live::Live`), by a one-pole of the knobs' 30 ms a block, each block's move ramped over its samples. A note's first block takes its settings whole. At rest the old loops run: a compare a block each, and a divide for BODY.
   - BODY is a wet gain on the output, outside the loop (`Body::glide`). At 0 its resonances stop and are cleared, so a later turn up starts from silence.
   - COUPLE is the main string's drive into the halo, HALO the halo's level out (`add_gliding`).
   - They stay without routes, as before.
2. **A dip never ends a held note.** Silence is judged on the output, 60 dB under the note's peak. HALO turned under the loudest the note has played hides a halo that still rings, so the halo is judged at that loudest (`peak_of`): on half its swing where a block holds half a cycle of the key, since its DC, which the voice's blocker takes from what is heard, rings on for seconds over a high key's; on its peak below. BODY turned at all may have moved the note 9.5 dB (its gain lies between 2 and 2/3), so its output is judged that much higher (`quiet_span`). COUPLE needs nothing: the main string is heard whatever it is. All three are off until a knob turns, so an unturned note ends where it did. A note let go, or left dipped, still ends. HALO turned lengthens it by no more than 5 % (measured 0 to 3.6 %: BODY's dry is not in the halo's judge). BODY turned lengthens its inaudible end by 9.5 dB of its slowest decay: most often 15 to 20 %, half as long again at the worst measured (key 28, DAMP 0.6, 1 to 0: 2,330 blocks of 1,557).
3. **The bill.** BODY's follows as before: the stored BODY at once, the played one until it lands. A note a knob was turned under bills 5 (STRING, `TURNED_STRING`) or 20 (SYMP, `TURNED_SYMPATHETIC`) more to its end, counted on the release ELF by ADR 0118 point 9: BODY gliding 47 instructions a sample against 45 at rest; COUPLE's drive 5.5 against 3.4, HALO's 5.5 against 4.5; `peak_of` 132 a block; 4.2 and 16.0 in all. The bill is a held one, a block late: at a full pool a turn sheds a voice if what is spare is under the turned notes' 5 or 20 each, and a note struck in a sweep with 5 spare is admitted and shed (seen at 7 of 4,000 budgets scanned).
4. **DRAG** (TAPE) is `Smoothing::Own`: FADE's release and SCRUB's pull follow it under a note (`follow_drag`: a compare a block, two `expf` where it moved). Both are one-pole times: they bend a path, never a value. A release already begun keeps its rate. HOLD stays latched at note-on.
5. **The rest stay note-on**, behaviour unchanged: MODAL's EXCITE, COLOR, BURST, MODES and the three ENS; TAPE's START, END and XFADE. END and XFADE already reach a held LOOP at its next pass.

## Alternatives considered
- **EXCITE, COLOR, BURST live.** They shape the strike, which is over.
- **MODES live.** A size the note is billed at; taking modes away cuts them off.
- **ENS MIX and DEPTH live.** Possible without a click, but only with a ramp in the string's inner loop (a cost on every STRING sample, or a second instance of the render); ENS RATE changes the swing its Doppler needs, so it wants DEPTH's ramp too.
- **The Part's knobs (`Smoothing::KNOB`).** Three more knobs cost bank 1 about 350 bytes, and bank 1 is frozen.
- **Gliding the gains.** A land threshold in gain units is 1 % of COUPLE's 0.1: each CC step landed in a block.
- **START live.** LOOP could take it at its next pass as it takes END, but a streamed source is filled from START, and a move under it cuts the note.

## Consequences
- Sound: a render in which none of the four is turned under a note is bit-identical.
- A released tail under a newly loaded Sound takes that Sound's BODY, COUPLE and HALO, gliding, as it takes its other knobs (ADR 0316); where they stayed the old note's. A Sound on another engine brings its stored MODAL defaults. A re-strike or a glide steal follows them too.
- HALO at 0 from the note's start hides nothing: turned up after the main string is gone, it finds the note over.
- RAM: TAPE's deck grows 4 bytes; MODAL's none.
- Flash: bank 1 is 64 bytes smaller in every set, no line raised: the strike no longer works out BODY's mix, COUPLE's and HALO's gains (the first block does, in bank 2), less 16 of init. Bank 2 grows 2.5 KB: the gliding paths and the halo's drive in the S4 groups (`check-door-placed`), 0.5 KB in S0-S3 (ORBIT keeps 1,792 bytes free of 2,336).

## Sources
- private #423, private #419; ADR 0112, 0115, 0118, 0316.
