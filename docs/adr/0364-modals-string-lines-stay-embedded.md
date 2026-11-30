# 0364. MODAL's string lines stay embedded in the voice

- **Status:** Proposed (2026-11-30)
- **Deciders:** firmware, for the owner's review (private #1089)

## Context
private #1089 would lease MODAL's string lines from a pool, so a voice's slot shrinks from MODAL's size to ALGO's. ADR 0341 rejected it at twelve voices for costing about 12 KB more than embedding. Checked again at today's sizes (target: `Voice` 6,696 B and its slot 4,224 B, bench-memory on the 0.4 unit; host: `ModalEngine` 4,248, `AlgoEngine` 2,580, `StringVoice` 4,152, `BowedString` 4,072, `SympatheticVoice` 4,160, `SymPool` 112,584, `memory_budget_test`). A line is 981 floats and its fields, about 3,960 B; a slot sized to ALGO about 2,592.

| | Bytes of D2 | Against embedded |
|---|---|---|
| Embedded, 12 voices (now) | 80,352 | |
| Leased, 12 slim voices (60,768) and 4 lines | 76,608 | −3,744 |
| and 5 lines | 80,568 | +216 |
| and 8 lines | 92,448 | **+12,096** |
| and 12 lines | 108,288 | **+27,936** |

Free today, ORBIT: D2 3,024 B above its floor, AXI 2,400 and ITCM 2,048 above their margins.

## Decision
**Not built.** A lease saves RAM only with four lines or fewer, and MODAL plays twelve STRING voices on the unit now (ADR 0343): four would be a polyphony cut of eight. At the eight lines private #1089 starts from it needs 9 KB that no region has. And RAM limits no factory Sound: the lightest gets 11 voices with the bus asleep (ADR 0361). Bare Sounds do reach the pool (by bill, the bus asleep: INIT MODAL's STRING 14, ALGO 1 OP 13, TAPE ONESHOT 16), but a bigger pool needs `Voice`s beside the lines, and neither has the bytes.

## Alternatives considered
- **Leasing SYMP's halo lines** (28 lines, 112 KB, idle unless SYMP plays): the one way a lease frees real RAM (about 19.5 KB). Twelve STRING notes would leave SYMP two of its four sets, so a SYMP chord beside a STRING part would play bare where it rings now: a sound change, and no voice for it.
- **Lines sized by the note** (4 long, 8 short): 27.6 KB against the 31.7 KB of eight long; 12 voices then cost about 8 KB over embedding, with a bend past a short line's reach to refuse or clamp.
- **i16 lines:** half the size, another sound.
- **Moving the slim voices' freed bytes to a bigger pool** (16): only bare Sounds bill under it, no factory Sound.

## Consequences
- `Voice` stays 6,696 B. Re-open if MODAL's line or ALGO's engine changes size such that 8 × line < 12 × (slot − ALGO's), today 31,680 against 19,584, or if a feature needs D2 and the owner would give up SYMP's sets beside STRING.

## Sources
private #1089, private #1036; ADR 0013, 0014, 0040, 0054, 0341, 0343.
