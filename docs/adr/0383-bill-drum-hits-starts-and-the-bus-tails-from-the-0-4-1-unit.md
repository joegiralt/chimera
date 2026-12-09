<!-- Copyright (C) 2026 Joe Giralt -->
<!-- SPDX-License-Identifier: GPL-3.0-or-later -->

# 0383. Bill DRUM hits, their starts and the bus tails from the 0.4.1 unit; drop hits past the cap; gate a wake at 10 %

- **Status:** Accepted (2026-12-09)
- **Deciders:** owner (2026-12-09: re-bill DRUM, `DRUM_START` to its reading, a VARIETY start term, TAIL CHO and DLY to their readings, the WAKE gate loosened to what was measured, hits past the cap dropped and the bank 1 drain change for it; firmware's margin, figures and first start accepted), firmware (the figures, which hits drop)
- **Applies to:** `chimera-engine/src/dsp/drum/types/machine.rs` (`Machine::cost`, `RESONATOR_BILL`, `SNARE_BILL`, `HAT_BILL`, `CLAP_BILL`), `chimera-engine/src/instrument/onsets.rs` (`DRUM_START`, `VARIED_START`, `drum_start`, `Started`, `onset_in`), `chimera-engine/src/note_queue.rs` (`Turn::Dropped`), the shells' drains (`chimera-stm32/src/audio/engine.rs`, `chimera-desktop/src/audio.rs`), `chimera-engine/src/dsp/fx_bus/awake.rs` (`bus_cost`), `chimera-stm32/src/bench/{routing,tape}.rs`
- **Supersedes in part:** [0274](0274-drum-hits-billed-by-machine.md) "The constants" (× 1.1 of an averaged reading); [0275](0275-bills-from-the-2026-11-16-unit-readings.md) PLAIN IMPULSE's and TONE COWBELL's machine bills; [0379](0379-bill-a-drum-hit-at-its-own-machine-in-the-onset-model.md) decision 4 (`DRUM_START` 175); [0381](0381-nimble-a-cheap-drum-line-in-bank-2-with-live-knobs.md) decision 8 (NIMBLE's counted bills); [0366](0366-a-blocks-live-note-ons-start-as-its-room-allows.md) decision 2's `FIRST_START` on every block and its cap playing every note-on (for DRUM hits); [0367](0367-bill-the-sets-with-the-reverb-asleep-its-tails-floor.md) decision 1's CHO 680 and DLY 850, and its Check's 1 % WAKE gate, with [0361](0361-the-bus-bills-the-effects-awake.md)'s Check's 1 % WAKE gate

## Context
The 0.4.1 unit session (rev V at 480 MHz, main `ea6460f6`, 2026-12-08; logs in the session's `log/08-bills*.log`, `09-starts.log`, `10-burst-*.log`, `20-bench-stress.log`) read what ADR 0379 and 0381 owed:

- **Whole hits** (one Part, pads 1–8 one machine, DECAY and AMP at 127, VARIETY 0; the slope of the worst block 0.25–0.6 s after 0–8 pads struck, ADR 0262's method, about ±15): every one of today's machines read 35–50 % under `Machine::cost` + 83 (TONE KICK 480 against 880). NIMBLE's, knobs turned (a publish and a glide every block), read 348–380 against 320–406: BD, TOM, RIM and CLAP over by 11–31. A whole hit can't be split into kernel and rest.
- **Starts:** k pads in one block from silence, the start window's worst block over the sounding one: about 550–600 cycles a sample a hit (METAL HAT alone 600; fits over 1–6 or 8 pads: KICK 592, NIMBLE BD 551, PLAIN SINE 539), against `DRUM_START` 175. No intercept for a block's first start appears. VARIETY 127 at KIT 200 % adds up to 77 a hit over 2–8 pads (83 and 100 at one pad, ±100).
- **Bursts:** 24 and 48 pads across two and four kits overran (103 %, 159 %; INIT kits 119–204 %); every musical burst (one kit's 12, 3 × 4 kits, 6 × 2, NIMBLE 12 with a chord) stayed at or under 91 %.
- **Bus:** `TAIL CHO` 681 against 680, `TAIL DLY` 855 against 850; `TAIL CD` 964 under 965. WAKE NOTE read 7.6 % and WAKE REVS 9.8 % over STILL (SEND 2.2 %, GRAIN under), each far under 512,000.

## Decision
1. **The rule.** Each bill MUST be at or over its unit reading, rounded up to 5 (ADR 0262's rule, as ADR 0367 rounded the tail): a worst-block reading takes no 10 %. ADR 0274's × 1.1 was for averaged `load_pct` readings, and ADR 0275 took no margin over a worst reading.
2. **Today's machines:** `Machine::cost` MUST be the machine's whole hit, rounded up to 5, less the 83 of INIT DRUM's rest: KICK and SNARE 397, TOM 312, CLAP 337, COWBELL 417, CYMBAL 887, HAT 817, JINGLE 1017, SHAKER 387, SINE 207, NOISE 217, IMPULSE 297. `Ticking`'s bills stay (unread).
3. **NIMBLE:** each kernel's bill MUST cover its machines' costliest whole hit with the knobs turned, by the same rule: `RESONATOR_BILL` 272, `SNARE_BILL` 297, `HAT_BILL` 267, `CLAP_BILL` 272.
4. **Starts:** `DRUM_START` MUST be 600 (the costliest per-hit reading without a choke's fade in its block) and `VARIED_START` 80 more for a hit whose VARIETY draws (`drum_start`). A block of DRUM hits alone MUST NOT bill `FIRST_START`; the first synth note in it does (`Started`).
5. **Bus:** `bus_cost` MUST bill CHO 685 and DLY 855.
6. **WAKE gate:** each WAKE row MUST read no more than 10 % over STILL, one gate for every row (REVS's 9.8 % rounded up), and under 512,000 as before.
7. **Hits past the cap:** once note-ons have waited `WAIT_CAP` blocks, a DRUM hit that does not fit the block MUST be dropped (`Turn::Dropped`): taken from its queue, never played, so the cap's block holds its budget. Hits are asked in the drain's order, so the older take the room first and the newest drop; a later hit that still fits plays. A synth note past the cap MUST still start, as ADR 0366 had it. Note-offs, resets, pedals, modes and real-time messages MUST NOT be dropped or wait: `onset` asks only note-ons.
8. **Bench:** bench-routing MUST read `INIT ALGO`, `6 READ`, `5 HELD`, `LP4 10K` and `INIT MDL`, bench-tape `TAPE 1SHOT`, for ADR 0373–0375's bills.

## Check
`drum_bill_test::a_read_machine_bills_its_reading` holds point 2 and 3 to the readings; `every_pad_books_its_reading` and `init_drum_roll_stays_in_budget` book every INIT hit at or over its reading. `drum_parts_burst_test::a_varied_hit_starts_at_its_measured_cost` and `a_varied_kit_bills_its_starts` hold `VARIED_START`; `drum_parts_burst_test` and `strike_burst_test` hold point 4's model and point 7, the newest hits the ones dropped: 24 and 48 pads on rev V and Y keep every block, the cap's included, under the net, with the hits dropped pinned, and the musical bursts drop none; `note_queue_test::a_dropped_event_leaves_its_queue` holds the drain. Points 5, 6 and 8 are read on the unit: no code checks the WAKE gate or the bench rows.

## Alternatives considered
- **Keep × 1.1:** KICK 445, HAT 907; a margin no other worst-block bill carries.
- **`DRUM_START` from the slopes alone (KICK's 592):** under METAL HAT's single read.
- **NIMBLE from its still hits (231–300):** a turned knob's glide in the kernel outlasts the follow's bill.
- **Hits past the cap wait on** (no cap for DRUM): none lost, but at one start a block the 24th of 24 pads starts about 15 ms late, the 48th past 39 ms.
- **The cap's block takes what is left** (ADR 0366's trade): 24 and 48 pads read 110–361 % in that block.
- **Drop the quietest first:** needs the block's hits sorted by velocity before any plays; the drain asks one event at a time.
- **A gate per WAKE row** (NOTE 8 %, REVS 10 %, SEND 3 %): four figures for one question.

## Consequences
- **Hits on rev V** (7,121 of room beside one Part, ADR 0381): INIT's 12 pads need 6,685 (were 11,550), so all 12 fit; a kit of KICKs fills the 12-voice pool (8 before), of HATs 7 (4), of JINGLEs 6 (4). A Part's voice count still reads its kit's costliest bill, unchanged for INIT (IMPULSE floored and swept).
- **Bursts (model):** every block stays under the net, the cap's too (at most 89.7 %). 24 and 48 pads drop 5 and 29 NIMBLE hits on rev V (10 and 34 on rev Y), 10 and 34 INIT hits (14 and 38). On rev Y one kit's 12 pads can drop too: the no-chokes kit 1, NIMBLE beside a triad 2. The unit's musical bursts on rev V drop none. NIMBLE's start up to two blocks (2.7 ms) later than main's model had them (accepted for now; the next unit session re-reads them); INIT's no later.
- **Sound where admission binds:** hits the old bills refused or stole now ring. PATCH PERC's QA groove (PLAIN SINE and NOISE, rev V) took 1.65 dB of limiting against the 1 dB gate (`factory_kits_test`); its `trim` comes down by ADR 0382's rule, −12.2 to −13.4 (0.96 dB), approved by the owner in round 8 (2026-12-09). Every golden and ORBIT song hash holds.
- **ORBIT capture:** a dropped hit never reaches capture (`OrbitRunner::live`, after `onset`), while its note-off does; capture ignores a note-off whose key it does not hold (`live_in`), so the take is unchanged.
- **Bus:** five more cycles on two sets; no factory Sound's voice count moves (`sound_bill_test`).
- **Bank 1:** constants in place and the drains' third turn (+120 B default and bank2-gate, −72 ORBIT, −80 ORBIT with usb-config-writer); the bench sets' lines move with their rows. Bank 2: the start's term, `Started` and the drop.
- **Owed on the unit:** the bursts at these bills, the new bench rows, and the rest of a NIMBLE hit (a NONE-like pad). Settles ADR 0372's owed varied start.

## Sources
ADR 0262, 0274, 0275, 0361, 0366, 0367, 0372, 0373–0375, 0379, 0381. The 0.4.1 unit session (2026-12-08, main `ea6460f6`).
