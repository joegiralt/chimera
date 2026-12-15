<!-- Copyright (C) 2026 Joe Giralt -->
<!-- SPDX-License-Identifier: GPL-3.0-or-later -->

# 0408. Fit VA_START to the 0.4.1 unit: 115

- **Status:** Proposed (2026-12-15)
- **Deciders:** firmware; owner (a later start of about a block accepted against a shed, as relayed with chimera#120)
- **Applies to:** `chimera-engine/src/instrument/onsets.rs` (`VA_START`), `chimera-core/tests/strike_burst_test/main.rs`
- **Would supersede in part:** [0366](0366-a-blocks-live-note-ons-start-as-its-room-allows.md) decision 2 (`VA_START` as fitted to the 2026-12-01 unit: 70)

## Context
The onset model (ADR 0366) bills a VA voice's start `VA_START`, 70 cycles a sample, fitted to the unit's bursts of 2026-12-01 over the bills of that day. ADR 0404 and 0405 brought the VA bill down since; `Voice::start_slack` books the difference back with a start whose voice fits the budget, and not with one that steals.

Read on the unit (rev V, shipping ORBIT image, INIT VA, sends 0, USB MIDI, 2026-12-15, each row four times), keys from silence on one Part, all in one block:

| Keys | 1 | 2 | 3 | 4 | 5 | 6 | 7 | 8 |
|---|---|---|---|---|---|---|---|---|
| Unit, % (highest read) | 25 | 35 | 44 | 52 | 60 | 69 | 77 | 86 |
| Model at 70 | 24.1 | 32.2 | 40.4 | 48.6 | 56.8 | 65.0 | 73.3 | 81.6 |
| Model at 115 | 24.5 | 33.1 | 41.8 | 50.4 | 59.0 | 67.7 | 76.4 | 85.2 |

At 70 the model reads up to 4.4 under the unit, about 0.45 % a key more each key. So blocks took more VA starts than the unit carries. Two layered VA Parts under fourteen keys showed it (chimera#120): the third block took four keys, eight starts over a sounding pool, and the unit read 97 to 98 % and shed a voice (93 % under twelve keys), on main and with ADR 0407.

## Decision
1. `VA_START` MUST be 115: the model then reads no more than 2.2 under the highest unit reading at any count of one to eight keys, and 0.8 under at eight.
2. The other start costs stand: none was read under the unit here (ALGO and MODAL read over it, ADR 0407).

## Check
`strike_burst_test`: `the_model_reads_the_units_bursts` holds the eight rows above within 3.5 under and 6 over; `the_paced_model_covers_the_units_bursts` holds the paced VA bursts within 3.5 under, where it allowed 6; `two_layered_va_parts_stay_under_the_net` holds chimera#120's case: no block past the first takes four keys, and the model reads the unit's peak. All three fail at 70.

## Alternatives considered
- **Book the slack with a stealing start too.** That is the gap's other half, and a stolen start costs what a new one does. But it also moves every ALGO burst (its slack is 155) and bills six layered Parts' refused notes still further over the unit. Not needed for the readings here.
- **+60 (130).** No reading asks for it: 115 already reads the unit, and each step starts fewer keys a block.
- **Lean on the load net.** It sheds a voice: the bug.

## Consequences
- **On the unit** (rev V, a test image of this decision over ADR 0407, 2026-12-15): two layered VA Parts under fourteen keys read 88 to 89 % with no shed and no overrun (four runs; 97 to 98 % and a shed before); under twelve 88 % (93 %). One Part: eight to fourteen keys 86 to 87 % (85 to 88 %). ADR 0407's table read again, none worse: struck again MODAL 89 %, ALGO 85 %, VA 75 to 76 %; fourteen keys on two, three and six layered Parts VA 88 / 82 / 74 %, ALGO 83 / 79 / 79 %, MODAL 69 / 69 / 85 %; no overrun, no shed.
- **Waits** (the model; VA only, the last key's block, 1.3 ms each):

  | Case | Rev V | Rev Y |
  |---|---|---|
  | 9 keys from silence | second block (was the first) | second (as before) |
  | 14 keys from silence | second (as before; 8 + 6, was 9 + 5) | third (was second) |
  | 14 keys on two layered Parts | sixth (was fourth) | tenth (was sixth) |
  | 14 keys on three / six layered Parts | 13th / 14th (was 11th) | 13th / 14th (as before) |
  | 14 keys struck again | second (as before) | third (was second) |

- **Sound:** unchanged; only start times move.
- **Bank 1 and bank 2:** no byte (a constant in bank 2).
- **Open:** a start that steals is still billed without the slack (the first alternative); ALGO's and MODAL's layered blocks model far over the unit. Rev Y is modelled, not read.

## Sources
ADR 0366, 0404, 0405, 0407. chimera#120. `chimera-core/tests/strike_burst_test/main.rs`.
