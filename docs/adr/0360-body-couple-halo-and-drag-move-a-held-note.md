# 0360. Let BODY, COUPLE, HALO and DRAG move a held note

- **Status:** Proposed (2026-11-30)
- **Deciders:** owner (asked that these bugs be fixed in 0.4.1), firmware (which knobs)
- **Supersedes in part:** [0112](0112-every-parameter-declares-its-motion.md) point 7 (BODY, COUPLE, HALO and DRAG leave the note-on list)

## Context
ADR 0112 declared a set of MODAL and TAPE parameters note-on and left whether they should move a held note to its own issue (private #423). Each was judged by three things: whether the sounding note still has what the knob changes, whether a turn can be smooth every sample, and whether a render in which nothing turns stays bit-identical at next to no cost.

## Decision
1. **BODY, COUPLE and HALO** (MODAL) are `Smoothing::Own`: the model glides each by a one-pole of the knobs' 30 ms a block (`glide_live`), each block's move ramped over its samples, in bank 2. At rest the old loops run: one compare a block (two on SYMP, and a divide for BODY).
   - BODY is a wet gain on the output, outside the loop (`Body::process_ramp`). At 0 its resonances stop and are cleared, so a later turn up starts from silence. The bill follows as before: the stored BODY at once, the played one until it lands.
   - COUPLE is the main string's drive into the halo, HALO the halo's level out (`sympathetic::glided`).
   - They stay without routes, as before.
2. **DRAG** (TAPE) is `Smoothing::Own`: FADE's release and SCRUB's pull follow it under a note (`follow_drag`: a compare a block, an `expf` or two where it moved). Both are one-pole times: they bend a path, never a value. A release already begun keeps its rate. HOLD stays latched at note-on.
3. **The rest stay note-on**, behaviour unchanged: MODAL's EXCITE, COLOR, BURST, MODES and the three ENS; TAPE's START, END and XFADE. END and XFADE already reach a held LOOP at its next pass.

## Alternatives considered
- **EXCITE, COLOR, BURST live.** They shape the strike, which is over.
- **MODES live.** A size the note is billed at; taking modes away cuts them off.
- **ENS MIX and DEPTH live.** Possible without a click, but only with a ramp in the string's inner loop (a cost on every STRING sample, or a second instance of the render); ENS RATE changes the swing its Doppler needs, so it wants DEPTH's ramp too.
- **The Part's knobs (`Smoothing::KNOB`).** Three more knobs cost bank 1 about 350 bytes, and bank 1 is frozen.
- **START live.** LOOP could take it at its next pass as it takes END, but a streamed source is filled from START, and a move under it cuts the note.

## Consequences
- RAM: TAPE's deck grows 4 bytes.
- Flash: bank 1 +32 bytes (default) and +40 (ORBIT, bank2-gate), an exception to ADR 0198 for a bug fix; bank 2 +992 bytes in each set. The gliding paths are out of line, MODAL's in the S4 groups.
- S0-S3 takes about 0.5 KB of the 2,336 bytes ORBIT has free there.
- Sound: a render in which none of the four is turned under a note is bit-identical.

## Sources
- private #423, private #419; ADR 0112, 0115.
