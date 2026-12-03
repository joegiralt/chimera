<!-- Copyright (C) 2026 Joe Giralt -->
<!-- SPDX-License-Identifier: GPL-3.0-or-later -->

# 0366. A block's live note-ons start as its room allows

- **Status:** Accepted (2026-12-02)
- **Deciders:** owner (the bank 1 growth, accepted 2026-12-02; the delay a chord may take), firmware
- **Applies to:** `chimera-engine/src/instrument/onsets.rs`, `note_queue.rs` (`Turn`, the drains), `midi_in/program.rs` (the hold's sort), the shells' drains (`chimera-stm32/src/audio/engine.rs`, `chimera-desktop/src/audio.rs`)

## Context
On the unit (rev V, 0.4.1 candidate, one INIT Part, effects off), N note-ons in one USB MIDI burst read their worst block at: ALGO 8 keys 93 %, 10 97 %, 12 98–101 %, 14 104 %; MODAL STRING 8 91 %, 10 107–109 %, 12 122 %, 14 124 %; VA 8 82 %, 14 90 %. The 12 and 14 key bursts overran. The same 14 keys 20 ms apart read 68–71 %. 0.4.0 (pool 8) read MODAL 14 keys 96 %, ALGO 12 101–102 %.

The worst block is the block that starts the notes. Admission bills the voices' steady cost. A start also costs work that no bill covers: ALGO works out every operator's envelope, mip, formant and ramps. STRING clears its line, fills one period of noise and shapes it in its first block, which is longer the lower the note. Each block also has a first start's cold code and `recost`. With the pool at twelve (ADR 0341), up to twelve starts land in one block where 0.4.0 allowed eight. That is the MODAL regression. ALGO fits only seven or eight voices either way, so its overrun is old.

The steady bills are not what's short. The unit's bench (2026-12-01) reads INIT ALGO 6 OP W839 against a bill of 903, MODAL STRING 457 against 488 and VA 613 against 671. The rows that read over their bills (ENV TOP, SWITCH, the filter sweeps) are not in these Sounds.

`Instrument::BURST` (ADR 0091) reserves five starts only while ORBIT plays. The program-change hold (ADR 0224) and the load hold (ADR 0099) delay notes but never pace them. The load net (ADR 0273) acts after an overrun.

A first cut (a 94 % threshold, the bookings re-read at every note-on) read on the unit (2026-12-02, same script) with no overrun and no shed: ALGO 8 to 14 keys 85–86 %, MODAL 87 %. VA, which that model never paced, went up: 8 keys 84 % (82), 10 87–88 % (85), 12 88–91 % (82–87), 14 90–94 % (90). The rise grows with the keys, about 0.3 % of the deadline (some 1,900 cycles) a note-on. That cut's check re-summed the twelve slots (`sounding_cost`, a dozen outlined calls) and walked the voices twice (`reserved_parts`, `part_terms`) at every note-on, crossing between bank 2 and bank 1's outlined code. The count is several hundred instructions a note, before the I-cache traffic it causes against the voices' render.

## Decision
1. The shells' drain MUST ask `Instrument::onset` before it plays a live event. A note-on that does not fit (`Turn::Later`) stays at the head of its source's queue with every later event of that source, in order. Note-offs, the pedal, bends and clock behind it wait behind it, so no off ever overtakes its on. Other sources drain on. A note-on left in a Ready ring is pushed back at that ring's head (`Ready::unpop`), and the hold's next sort takes only the room left (`Ready::room`).
2. `onset_in` (bank 2, behind `AdmitDoor::onset`) models the block: the voices booked and the reserve, read once at the block's first note-on and kept running in `Onsets`, plus the note's bills on every Part that hears it when they fit the budget (a steal or a refusal adds none), the overhead (`BLOCK_OVERHEAD`), a first start (`FIRST_START` 550), and each start so far and this one: 175 a voice, VA 70, STRING and SYMP 165 + 0.76 a sample of line, and the check's own 5 a note-on (`CHECK`). A note-on that takes this past `ONSET_PERCENT` (91 % of the deadline) waits. That is four points under the net, the most the model read under the unit. 0.4.0's 8 ALGO keys shed, so 8 ALGO keys from silence now start 7 then 1. The block's first start always plays, so a queue always empties. A note no Part hears never waits.
3. ORBIT's notes are not paced: ADR 0091's reserve covers them.

## Check
`chimera-core/tests/strike_burst_test.rs`. `the_model_reads_the_units_bursts` holds the model within −3.5 to +6 points of the unit's 15 readings. `no_burst_reaches_the_load_net` covers 1 to 14 keys, ALGO, MODAL and VA, rev V and rev Y, from silence and re-struck over a full pool, all under 95 %; taken whole, the same bursts reach over 120 %. `a_burst_that_fits_starts_in_one_block` holds that every burst modelled under 91 % starts as it did (24 of the 42 on rev V: up to 7 ALGO or MODAL keys, 10 VA). The order, pedal, mono, layering and DRUM tests are in the same file. `program_hold_test::a_paced_drain_loses_nothing_under_the_hold` covers the hold.

## Alternatives considered
- **A bare count, K starts a block.** It is wrong both ways: VA starts 14 at 92 %, while eight low STRING notes over a full pool would not fit.
- **Cheaper starts.** STRING clears only its dirty line already (ADR 0311); the noise fill and the shaping are the pluck itself. A lazy clear would move the cost, not remove it.
- **Bill a start, or keep `BURST` always reserved.** That costs every Part about one voice in steady play to cover a moment.
- **Lean on the load net.** It sheds after an overrun and click; this prevents them.

## Consequences
- **Timing (rev V, the model):** ALGO 8 to 14 keys start 7 in the first block and the rest over the next two (14 keys: 7, 6, 1, the last 2.7 ms late). MODAL 14 start 7, 5, 2. VA 12 and 14 start 11, then the rest 1.33 ms later. Rev Y spreads 14 ALGO keys over five blocks (5.3 ms) and 14 MODAL keys over six (6.7 ms). Sound is unchanged: the host renders call `handle` directly and their goldens are bit for bit. Only start times move, and only for bursts.
- **Read on the unit** (rev V, 2026-12-02, the build of this decision, one INIT Part, effects off, the same bursts; worst block in % of the deadline; no overrun and no shed in any):

  | Keys at once | ALGO before → after | MODAL before → after | VA before → after |
  |---|---|---|---|
  | 4 | 55 → 53–54 | 59 → 58–60 | 49 → 47–50 |
  | 8 | 93 → 84 | 91 → 77 | 82 → 83 |
  | 10 | 97 (shed) → 84–85 | 107–109 (overrun) → 77–78 | 85 → 74–86 |
  | 12 | 98–101 (overrun) → 84 | 122 (overrun) → 81–82 | 82–87 → 89 |
  | 14 | 104 (overrun) → 84 | 124 (overrun) → 78–82 | 90 → 89 |

  The same 14 keys 20 ms apart read 68–72 %, as before. The model's peaks (ALGO 90 %, MODAL 88 %, VA 91 %) sit 0 to 10 points over these readings. VA at 12 and 14 keys is 6 points under the net.
- **Bank 1** grows by the drain's push-back and the door call. Measured with `CHIMERA_STAMP_CLEAN=1` against main's lines at `b30c7aca`: ORBIT +264 B, default +152 B, ORBIT with the USB config writer +256 B. bank2-gate and the bench and probe sets stay within their lines. That is over the frozen line's 64 B. The owner accepted it as an ADR 0198 exception (2026-12-02), and `tools/bank1-budget.txt` raises those three lines to the measurements, naming this ADR. Bank 2: ORBIT +1,216 B, default +1,248 B, bank2-gate +1,216 B (`tools/bank2-budget.txt`).
- Not paced: the bench's strike rows (they call `handle` directly), ORBIT, and live notes the load gate holds.
- **Unit reads owed:** the start costs are fitted to one Part on rev V. Rev Y and multi-Part bursts are modelled, not read. Still owed: `accept_scene.py` and bench-stress's WAKE rows on this build.

## Sources
ADR 0026, 0091, 0099, 0224, 0262, 0273, 0311, 0341, 0343. Unit logs 2026-12-01/02 (`08-over-041`, `10-over-040`, `15-bench-algo`, `17-bench-routing`, `24-over-strikes`, `27-over-strikes2`).
