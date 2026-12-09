<!-- Copyright (C) 2026 Joe Giralt -->
<!-- SPDX-License-Identifier: GPL-3.0-or-later -->

# 0385. Decide a hit with no room before reading its pad; bill the pads read for hits that don't start

- **Status:** Proposed (2026-12-09)
- **Deciders:** firmware
- **Applies to:** `chimera-engine/src/instrument/onsets.rs` (`PAD_READ`, `Onsets::unstarted_reads`, `onset_in`, `only_kits_hear`), `chimera-core/tests/drum_parts_burst_test.rs`

## Context
On rev V at 480 MHz (main 0bb80398, 2026-12-09), slams of four and five INIT kits overran once a burst at 101–113 %, with ORBIT playing or stopped and every send at 0 (chimera#70). ADR 0383's model put every block under 88.8 %.

`onset_in` reads a DRUM Part's pad for every note-on it asks: `KIT_VIEW.hit` decodes the pad, then the hit is billed (`DrumHit::bill`) and the Part's fading voices are scanned. The model billed each ask at `CHECK`, 5 cycles a sample. The cap's block asks every hit still queued and drops those with no room (ADR 0383 point 7), so it reads 31 to 42 pads it never plays.

Read on the unit (ORBIT stopped, sends 0; INIT 12x2 plus k more note-ons in one write, worst block, 6 bursts each):

| k more | INIT hits on Parts 3–5 (dropped) | notes no Part hears | NONE pads on Parts 3–5 |
|---|---|---|---|
| 0 | 92–93 % | | 92–93 % |
| 8 | 94 % | 92–93 % | |
| 16 | 100–101 %, 6 overruns | 92–93 % | 99–100 %, 5 overruns |
| 24 | 106–107 %, 6 overruns | 93 % | |
| 32 | 113 %, 6 overruns | 95–96 % | 112–113 %, 6 overruns |

Each dropped hit's check costs 0.81 % of the block, 81 cycles a sample over `CHECK`; a NONE pad's note 77 (its pad read in `onset_in` and again in `drum_on`); a note no Part hears about 6, `CHECK`'s figure. NIMBLE's 48-pad slam read clean (89 %) only because its sounding hits cost less than their bills.

The hits that sounded in blocks 5–6 were struck by block 4: a hit that takes a voice from a choke or a steal starts when the old note's fade ends (ADR 0091), one or two blocks on. With ORBIT stopped the model starts the unit's 17 hits of INIT 12x4 and drops its 31.

## Decision
1. Once a block has started a note, a note-on heard only by DRUM Parts, with no program change waiting, MUST be decided before any pad is read when the block has no room for the cheapest hit (`CHECK` + `DRUM_START` over what it holds): it waits, or past `WAIT_CAP` drops. For a hit it is the turn the full check gives. A NONE pad's note is decided the same way, before its pad shows it is NONE: it waits or drops like a hit.
2. `PAD_READ` MUST be 85 (81 rounded up to 5, ADR 0383 point 1): what a check that reads a pad costs when no hit starts from it. The block MUST bill it for each pad read that starts no hit (`Onsets::unstarted_reads`): a hit's that waits or drops, and a NONE pad's. A NONE pad's note MUST stay a note that starts nothing: its read is billed but it is not a start, so the block's first real hit still starts whatever its room, and the NONE note never waits or drops on the full check. A started hit's read stays inside `DRUM_START`.
3. A note-on that waits or drops, by the full check or by point 1, MUST bill its `CHECK` to the block, as a started one does.

## Check
`drum_parts_burst_test::the_cap_block_reads_no_pad_for_a_hit_it_drops`: INIT 12x4 and 56 of 12x5 on rev V and Y, ORBIT playing and stopped, with the model billing `PAD_READ` for each pad read for a hit that does not start: the cap's block reads at most one pad and every block stays under 95 %. Without point 1 it reads 34 pads and models 117.7 %. It pins the note-ons started and the hits dropped in each of blocks 0–5, and which hits start, for each case. `a_none_note_leaves_the_first_hit_its_start` holds point 2's NONE note against this ADR's first draft, where its read billed as a start made a CYMBAL with no room wait a block; main never had that. `a_multi_part_burst_holds_its_budget_through_the_cap` keeps ADR 0383's drops and starts.

## Alternatives considered
- **Bill each read and leave the drop as it is:** the cap's block must still read every queued hit; billing can't make the reads cheaper.
- **Defer the drops over later blocks:** hits past the cap would start up to 8 ms late, against ADR 0366's cap.
- **Make the pad decode cheaper:** the started hits still pay it once in `onset_in` and again in `drum_on`; worth doing for voices, but a cap's block would still read every hit.
- **Check the pad's machine byte for NONE before deciding:** a NONE pad's note plays nothing, so waiting or dropping it in a full block costs nothing heard.

## Consequences
- **Unit (rev V, this change's ORBIT build, 2026-12-09):** INIT 12x2, 12x4 and 12x5, 6 bursts each with ORBIT playing and stopped, peak at 67–92 % with no overrun or shed (101–113 % and one overrun a burst before). The table's rows read flat at 92–93 %: a dropped hit, a NONE pad's note and an unheard note now cost the block alike.
- **Sound:** none on the pinned bursts. Against main: on every pinned burst (`drum_parts_burst_test`, `strike_burst_test`) the same notes start in the same blocks and the same hits drop. Elsewhere the billing is only more conservative, so a note can wait a block where main started it: (a) after a start in a full block a NONE pad's note waits, setting `waits` and holding the rest of its source's queue for a block, or past the cap drops; (b) a later note in the same block, a synth note on another source or a cheaper pad after a costlier one's wait or drop, waits where it fit on main by less than the `CHECK` or `PAD_READ` now billed. It is not strictly never the reverse: a NONE note's wait counts toward `WAIT_CAP`, so a long burst can reach its cap one block early, where hits with no room drop and synth notes start whatever their room, a synth note one block sooner than on main. A NONE note plays nothing either way, and ORBIT doesn't capture a dropped note.
- **Model:** a waiting hit's read is billed now: plain INIT 12's worst block 83.7 → 84.2 % (`a_varied_kit_bills_its_starts`).
- **Flash:** bank 1 −8 B on every set (`Onsets` keeps the count); bank 2 +576 B on default, ORBIT and bank2-gate (`onset_in`, in S4), their lines raised under this ADR.
- **Open:** the pad is still decoded twice for each started hit.

## Sources
ADR 0091, 0366, 0379, 0383. chimera#70. The 2026-12-09 unit sessions (main 0bb80398).
