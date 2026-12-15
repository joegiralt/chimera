<!-- Copyright (C) 2026 Joe Giralt -->
<!-- SPDX-License-Identifier: GPL-3.0-or-later -->

# 0407. Keep a synth note waiting past the cap

- **Status:** Proposed (2026-12-15)
- **Deciders:** owner (the wait against the overrun: owed), firmware
- **Applies to:** `chimera-engine/src/instrument/onsets.rs` (`onset_in`, `WAIT_CAP`), `chimera-core/tests/strike_burst_test/main.rs`
- **Would supersede in part:** [0366](0366-a-blocks-live-note-ons-start-as-its-room-allows.md) decision 2 (a note-on plays anyway once note-ons have waited `WAIT_CAP` blocks) and [0383](0383-bill-drum-hits-starts-and-the-bus-tails-from-the-0-4-1-unit.md) decision 7 (a synth note past the cap still starts)

## Context
ADR 0366 paces a burst of live note-ons by the block's room and caps the wait: after four blocks of waiting, the fifth takes every synth note whatever its load. It called that the owner's trade: the block may shed or overrun, but no key starts more than about 5 ms late. Its table gave the block as modelled only (103 % to 191 %); nothing was read on the unit.

chimera#117 asked whether that block is real. Read on the unit (rev V, shipping ORBIT image of main `68bcd556`, INIT Sounds, sends 0, USB MIDI, 2026-12-15; each case twice or more, the same each time):

| Burst | Shipping: peak, overruns, sheds | This decision (a test image of it) |
|---|---|---|
| 14 keys struck again over their own ringing pool, MODAL | 108 %, 1, 1 | 89 %, 0, 0 |
| the same, ALGO | 118 %, 1, 1 | 85 %, 0, 0 |
| the same, VA | 103 %, 1, 1 | 77 %, 0, 0 |
| 12 keys struck again, MODAL / ALGO | 100 % / 109 %, 1, 1 each | 89 % / 85 %, 0, 0 |
| 10 keys struck again, ALGO | 102 %, 1, 1 | 85 %, 0, 0 |
| 14 keys on six layered Parts, VA / ALGO / MODAL | 104 % / 112 % / 111 %, 1, 1 each | 81 % / 79 % / 85 %, 0, 0 |
| 14 keys on three layered Parts, VA / ALGO | 103 % / 119 %, 1, 1 each | 85 % / 79 %, 0, 0 |
| 14 keys on two layered Parts, MODAL | 102 %, 1, 1 | 69 %, 0, 0 |

Every burst that reaches the cap's block overruns once and sheds a voice; none of 8 keys or fewer does. With this decision the same bursts stay under 90 % with no overrun and no shed.

The model does not read that block. It bills a key that steals or is refused as one more start (1.75 % of a block for ALGO), and models the block the cap lets go at 97 % for ALGO struck again, where the unit reads 118 %. Paced a key or two a block, the same keys read 85 %. So the model gives no limit to hold the cap's block to: what the unit is known to carry is what the pacing already starts.

## Decision
1. A synth note-on that does not fit its block MUST wait, however many blocks note-ons have waited: `onset_in` MUST NOT start it for `WAIT_CAP`. A block's first heard note-on still starts (ADR 0366), so a queue always empties, a key a block at least.
2. `WAIT_CAP` MUST govern DRUM hits only: past it a hit with no room is dropped, as ADR 0383 decision 7 has it. A note a synth Part hears MUST NOT be dropped, a kit hearing it too or not.
3. Nothing else of ADR 0366 changes: the limit (`ONSET_PERCENT`), the order, the program change's tail, ORBIT unpaced.

## Check
`strike_burst_test`: `a_note_past_the_cap_waits_on_under_the_net` (fourteen keys struck again, and on two, three and six layered Parts, each engine on rev V and rev Y: every key starts, no block that starts two keys models past 95 %, and no re-struck block does), `a_layered_key_starts_whole` (chimera#117's case, every block, under `master-tape` too), `no_burst_reaches_the_load_net` and `a_mono_burst_ends_on_its_last_key` (every block, where they stopped at the cap). All four fail on main's pacing. `drum_parts_burst_test` holds point 2 unchanged.

## Alternatives considered
- **Keep the cap (0366).** It overruns and sheds on the unit in every burst that reaches it: a click and a lost voice, which the owner's rule for 0.4.1 (no known bug at release) does not pass.
- **A higher limit for the cap's block.** The unit has room for one stealing key a block, which the first-note rule already gives.
- **Drop the synth notes with no room, as hits are.** It keeps 5 ms and the budget, and leaves keys of a chord silent.
- **Make a steal or a refusal cheaper.** That is where the cost is, and it is the allocator's and bank 1's: not a change for a release's last week. Not filed.

## Consequences
- **Waits** (the model; the last of fourteen keys, which was 5.3 ms wherever it is more now):

  | Case | Rev V | Rev Y |
  |---|---|---|
  | From silence, ALGO / MODAL / VA | 5.3 / 2.7 / 1.3 ms (as before) | 9.3 / 6.7 / 1.3 ms (ALGO and MODAL were 5.3) |
  | Struck again over a ringing pool, MODAL / ALGO / VA | 14.7 / 8 / 1.3 ms | 16 / 17.3 / 1.3 ms |
  | On two layered Parts, MODAL / ALGO / VA | 13.3 / 9.3 / 4 ms | 16 / 16 / 6.7 ms |
  | On three or six layered Parts | 13.3 to 17.3 ms | 16 to 17.3 ms |

  At worst a key a block: the fourteenth 17.3 ms after the first. Bursts of 8 keys or fewer never reached the cap and keep their times.
- **Sound:** which notes sound and what each renders are unchanged; only start times move, and the shed voice stays.
- **Bank 1:** unchanged (`onset_in` is bank 2's; `check-bank1` and `check-bank2` hold their lines).
- **Known limits that stay:** one key layered on six Parts is six starts in its block, which pacing cannot split (models 103.5 % MODAL, 88 % ALGO, 79 % VA on rev V; the unit reads 86 %, 72 % and 67 %, no overrun). Two layered VA Parts under fourteen keys read 98 % and shed once with no overrun, on main and with this decision (no cap's block in it): `VA_START` reads under the unit (0366's test says so); not filed.
- **Owed:** the owner's word on the trade (a chord of ten keys and more smeared over up to 17 ms, against a click and a lost voice). Rev Y is modelled, not read.

## Sources
ADR 0273, 0366, 0383. chimera#117. `chimera-core/tests/strike_burst_test/main.rs`.
