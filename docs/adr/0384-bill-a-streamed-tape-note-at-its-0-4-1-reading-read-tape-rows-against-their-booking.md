<!-- Copyright (C) 2026 Joe Giralt -->
<!-- SPDX-License-Identifier: GPL-3.0-or-later -->

# 0384. Bill a streamed TAPE note at its 0.4.1 reading; read the TAPE rows against what admission books

- **Status:** Proposed (2026-12-09)
- **Deciders:** firmware (the figures, the bench); owner to accept
- **Applies to:** `chimera-engine/src/dsp/tape_engine/mod.rs` (`COST_STREAM`), `chimera-stm32/src/bench/{tape,stream}.rs`
- **Would supersede in part:** [0183](0183-tape-streams-billed-by-the-reach-in-use.md) its `COST_STREAM` 90

## Context
`chimera#71`: bench-tape on the 0.4.1 unit (rev V at 480 MHz, main `0bb80398`, 2026-12-09, booted on REVERB GATE) printed LOOP 64 636/596, REV 64 623/596, LOOP 40 621/596, TRON 779/596, STREAM LOOP 5063/4249 and STREAM HIT 4765/4009.

- **The TAPE COLD rows are worst-block, marginal readings.** Each is the worst block of four runs with the D-cache cleaned before every timed block, eight voices less none, over 8. That is ADR 0262's figure, taken cold as a block after the UI's would run: the right one to bill.
- **Their printed `B` was not the bill.** It was the chain's 36 and `EngineSlot::cost`: the model's floor, without the loop band admission books at note-on (ADR 0211, `heads::loop_extra`) or the rest of the voice. Booked as the bench sets them up, every loop row is over its reading: LOOP 64 838, REV 64 838, PING 64 718, LOOP 256 738, REV 256 838, PING 256 628, TRON 1,028, LOOP 40 858. No other TAPE COLD row read over even the floor.
- **The STREAM line is not read/bill.** `5063/4249` is eight voices streamed against the same eight on RAM, cycles a sample. The term is the `+` figure: LOOP +101, HIT +94, against `COST_STREAM` 90. ADR 0183 set 90 by arithmetic, pending this re-measure.

## Decision
1. **The rule** is ADR 0383's: a bill MUST be at or over its unit reading, rounded up to 5, against what admission books.
2. `COST_STREAM` MUST be 105 (LOOP's +101).
3. The loop bands, the model floors and STRETCH, WAVE, SCRUB and ONESHOT's bills stay: each books at or over its 0.4.1 reading.
4. bench-tape MUST print, after each TAPE COLD reading, what admission booked a voice (`Allocator::sounding_cost` over its eight). TAPE STREAM MUST print its `+` figure over `COST_STREAM`, then the streamed and RAM totals as `S-R`.

## Check
`tape_loop_bill_test::the_0_4_1_rows_book_over_their_readings` books each loop row as bench-tape sets it and holds it at or over its reading. `cost_test::tape::a_streamed_note_bills_its_reading` pins `COST_STREAM` and a streamed note's voice counts. Point 4 is read on the unit.

## Alternatives considered
- **Raise the model floors to the printed rows** (`COST_LOOP` +40, TRON +185): bills a band twice; a long LOOP, which reads 555, would lose voices for nothing.
- **Lower the loop bands to the 0.4.1 readings** (LOOP 64 books 202 over its reading): it gives back voices only on sources shorter than a loop's floor. Not #71's question; the owner's call, as ADR 0218 lowered them.
- **`COST_STREAM` 100** (rounded to 10, ADR 0218): 5 more than the rule asks.

## Consequences
- **Voices**, a streamed note at its loop's floor, beside the reserve (rev V / rev Y / rev V with ORBIT / with the master tape), capped at the eight rings:
  - LOOP and TRON, TAPE and AGE off: 7 / 6 / 7 / 7 (was 8 / 6 / 7 / 7); both at ½: 7 / 5 / 7 / 7, as before.
  - ONESHOT off: 8 / 7 / 8 / 8 (was 8 / 8 / 8 / 8); both at ½: 8 / 7 / 8 / 8, as before.
  - A LOOP's band adds 10 or more on any real source, so at 90 it already held 7 on rev V.
  - RAM sources, and every factory Sound, keep their counts: no RAM bill moves.
- **Sound:** none. Every golden holds.
- **Bank 1:** a constant; bench-tape's set only moves with its bench lines.
- **bench-tape reads `FULL` when the booted project holds sources.** Eight LOOP sources take 144 KB of the 160 KB arena (`ARENA_BYTES`); TAPE GATE's leave too little. It is the bench's precondition (boot NEW), not a defect in the firmware; freeing the project's sources would break the project the bench boots into.
- **Revisit** at the next unit session: the bench's `B` column then reads the booking directly.

## Sources
ADR 0183, 0211, 0218, 0262, 0367, 0383. `chimera#71`. The 0.4.1 unit session (2026-12-09, main `0bb80398`), bench-tape on REVERB GATE.
