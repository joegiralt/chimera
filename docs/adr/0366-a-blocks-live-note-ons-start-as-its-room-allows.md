<!-- Copyright (C) 2026 Joe Giralt -->
<!-- SPDX-License-Identifier: GPL-3.0-or-later -->

# 0366. A block's live note-ons start as its room allows

- **Status:** Accepted (2026-12-03)
- **Deciders:** owner (accepted 2026-12-03: the bank 1 growth, the rules as reviewed, and a wait capped at four blocks, `WAIT_CAP`), firmware
- **Applies to:** `chimera-engine/src/instrument/onsets.rs`, `note_queue.rs` (`Turn`, the drains), `midi_in.rs` (`Counted::push`), `midi_in/program.rs` (the hold), the shells' drains (`chimera-stm32/src/audio/engine.rs`, `chimera-desktop/src/audio.rs`)

## Context
N note-ons that land in one block start N voices in it, and a start costs much more than a sounding block. ALGO works out every operator's envelope, mip and ramps. STRING clears its line, then fills and shapes a period of noise, which is longer the lower the note. Admission bills the sounding cost only.

With the pool at twelve (ADR 0341), up to twelve starts land in one block. On the rev V unit, 12 and 14 keys at once overran: ALGO up to 104 %, MODAL STRING up to 124 %. The same keys 20 ms apart read 68–71 %. The steady bills are not short: the unit's bench reads the INIT Sounds under their bills.

`Instrument::BURST` covers ORBIT only (ADR 0091). The program-change hold (ADR 0224) delays notes without pacing them. The load net (ADR 0273) acts after an overrun.

## Decision
1. The shells' drain MUST ask `Instrument::onset` before it plays a live event. A note-on that does not fit (`Turn::Later`) MUST stay at the head of its source, with every later event of that source behind it in order, so no note-off overtakes its note-on. Other sources drain on. Real-time messages MUST NOT wait behind it: MIDI lets them sit anywhere, so the next one moves ahead of it (`note_queue::realtime_ahead`, bank 2's).
2. `onset_in` (bank 2, behind `AdmitDoor::onset`) MUST model the block: the bookings, read once a block; each hearing Part's bill where it fits the budget; `BLOCK_OVERHEAD`; and the start costs fitted to the unit (`FIRST_START`, `START`, `VA_START`, `PLUCK_START` + `PLUCK_LINE` a sample of line, `CHECK`). A note-on that takes the model past `ONSET_PERCENT` (91 %, four under the net) MUST wait. It MUST play anyway when it is the block's first heard note-on (so a queue always empties), when a program change on its channel waits, or once note-ons have waited `WAIT_CAP` blocks in a row: four (the owner), so no key starts more than about 5 ms late.
3. A note-off, pedal-up or channel mode MUST NOT be refused for owed expression (`Counted::push`): a waiting chord can hold its queue past `EXPR_RESERVE` for blocks. A Reset All Controllers taken MUST drop its channel's owed expression, so no stale value lands after it.
4. A program change MUST queue its mark (`ChannelMode::Program`). The hold MUST hold only what follows the mark, so a chord's tail still waiting plays on the Sound its head did. The mark MUST let go of no key: USB's held keys stand for a suspend after it.
5. ORBIT's notes MUST NOT be paced: ADR 0091's reserve covers them.

## Check
`chimera-core/tests/strike_burst_test.rs` (18 tests) and `note_queue_test::a_waiting_event_lets_real_time_ahead`. Together they cover: the model against the unit's readings, taken from `onsets.rs`; no burst past 95 % on rev V or rev Y; order, the pedal, MPE releases under pressure, a program change behind a chord, clock behind a chord, the push-back on `drain_held`, and the bounds below. `program_hold_test` covers the hold.

## Alternatives considered
- **K starts a block.** It is wrong both ways: VA starts 14 at 92 %, while a few low STRING notes over a full pool don't fit.
- **Bill a start, or reserve `BURST` always.** That costs every Part about a voice to cover a moment.
- **Lean on the load net.** It sheds after the overrun and the click.

## Consequences
- **On the unit** (rev V, one INIT Part; build `a369abe5`, this decision's pacing at 91 % before the review's real-time, program-change and note-off rules): 8 to 14 keys at once read at most ALGO 85 %, MODAL 82 %, VA 89 %, with no overrun or shed (was up to 104 %, 124 %, 90 %). Sound is unchanged: renders are bit for bit, only start times move.
- **Waits** (the model; the last key's delay, and the block the cap lets go):

  | Case | Rev V | Rev Y |
  |---|---|---|
  | 14 keys from silence, ALGO / MODAL | 2.7 / 2.7 ms | 5.3 / 5.3 ms |
  | 14 MODAL keys struck again over a ringing pool | 5.3 ms, its block 103 % | 5.3 ms, 118 % |
  | 14 ALGO keys struck again over a ringing pool | 2.7 ms (no cap) | 5.3 ms, 99 % |
  | 14 keys on six Parts layered on one channel (ALGO) | 5.3 ms, 191 % | — |

  Uncapped, these waited up to 14.7, 16 and 17.3 ms. MODAL rings on after its note-off, so its long case is the common one. The cap is the owner's trade: the block it lets go may pass the net and shed or overrun, as before this decision, but four blocks later at most.
- **Known limit:** one key layered on six MODAL Parts is six starts that pacing can't split: 122 % on rev V, 128 % on rev Y. The load net is its backstop.
- **Bank 1** grows by the drain's push-back and door calls: over main's lines at `b30c7aca`: ORBIT and ORBIT with the USB config writer +416 B, bank2-gate +160 B, default +32 B, the bench sets −136 to +168 B. The owner accepted the growth as an ADR 0198 exception (2026-12-02). Both budget files hold every set's line at its measurement. Bank 2: ORBIT and bank2-gate +2,112 B, default +2,144 B.
- Not paced: the bench's strike rows (they call `handle` directly), ORBIT, and notes the load gate holds.
- **Owed on the unit:** `accept_scene.py`, and bench-stress's WAKE rows. Rev Y and multi-Part bursts are modelled, not read.

## Sources
ADR 0091, 0198, 0224, 0273, 0341. `chimera-core/tests/strike_burst_test.rs`.
