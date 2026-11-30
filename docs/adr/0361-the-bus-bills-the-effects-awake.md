# 0361. Bill the bus by the effects awake; hold a resting effect's send until its room is made

- **Status:** Proposed (2026-11-30)
- **Deciders:** firmware, for the owner's review (private #504, private #1036's first lever); supersedes ADR 0261's decision 1, completes its decision 3

## Context
ADR 0214 skips an effect nothing feeds, bit for bit, but the voice budget reserved the whole bus (1,255 cycles a sample) whether or not an effect ran. ADR 0261 tried billing what is awake and stopped: voices billed under what they ran, so the slack of an asleep bus was covering them. ADR 0262 and 0343 since bill every voice at its worst marginal block and each sounding Part its overhead, so that slack covers nothing billed.

The 0.4 unit's readings of each set of awake effects (bench-stress, BUS AWAKE and BUS+V, rev V at 480 MHz, six A16+17 voices rendered between the blocks; the costliest of its four runs, 2026-11-25) don't add up per effect, so a bill is a table of the eight sets:

| Awake | none | CHO | DLY | REV | CHO+DLY | CHO+REV | DLY+REV | all |
|---|---|---|---|---|---|---|---|---|
| Read | 521 | 633 | 806 | 907 | 920 | 1,020 | 1,204 | 1,255 |
| Billed | 560 | 675 | 845 | 925 | 960 | 1,040 | 1,225 | 1,255 |

## Decision
1. **What counts as awake** (`fx_bus::awake`). An effect is billed while any Part's send to it is above 0, whether or not that Part sounds, or while it isn't at rest; and the reverb while the delay is awake with REV SEND up. So a note never wakes an effect the bus doesn't bill, and an effect is "off" when no Part sends to it and its tail has ended. MIX 0 and TYPE OFF don't count: such an effect runs on (ADR 0061).
2. **At rest** (`JunoChorus::rests`, `TapeDelay::rests`, `Reverb::rests`) means the last block took the whole idle skip of ADR 0214: the chorus's lines and the delay's all zero on a +0 send; QUAD's ring, decimator and return quiet, no TYPE switch, DUCK idle. GRAIN and the other reverb TYPEs run on with nothing sent, so they are billed always, as before. Each bill adds the TYPE's, GRAIN's, SMART EQ's and KEY's extras as before.
3. **A setting turned on a resting effect doesn't wake it.** The idle skips now hold while MIX, DEPTH, RATE, FDBK, SAT, TONE, MECHANICS, TIME (its crossfade and SYNC's glide) and QUAD's SIZE (its crossfade) move: each state moves as the full block moves it, and the return is the same +0s (`settle`, `Ring::process`, `chorus::kern`). Without this a wandering MIDI clock would wake a synced delay nobody hears and shed a voice for it. TYPE changes do wake it, billed the block after.
4. **A wake never runs beside the voices it sheds** (`Wake`). A send that opens on a resting effect is billed in the block it opens, so `recost` sheds in that block by ADR 0027's rule (the oldest tail, else the newest held note, faded over two blocks). While what sounds, the fading voices among it, doesn't fit beside the new bill, the effect hears nothing (`FxBus::hold`) and stays at rest. The first block everything fits it hears its sends, which start again from 0 and ease in (ADR 0123; REV SEND with the reverb's). Where it fits already, nothing is held and every block is bit for bit as before.
5. **The block's start is bank 2's** (`AdmitDoor::open_block`, `instrument::bus`, an S4 group): the new Sounds' fades (`fade_replaced_in`), the bus's bill with the extras' sum that bank 1's `render` had, `recost`, then the wakes, so a wake is judged on the block's own bills. The door closed, the bus bills whole.
6. **`master-tape`** bills its bus whole: no row reads it asleep.

Each bill is its reading and 14 to 41 more: a set with the reverb asleep adds 39 or more, past what a reverb at rest after a tail may still run (on the unit's flush-to-zero the tail gate's low-pass can hold a floor, so its loop and the interpolators' bounds run: 18 and about 4 instructions a ring sample on the thumb build, about 19 cycles a sample by ADR 0056's method); the BUS ASLEEP row never played a tail. `BUS ASLEEP … TAIL` reads that.

## Why no block can overrun for it
- **Steady:** a bus billed at or over its reading takes no more beside full voices than the whole bus did beside the whole bus's voices. The acceptance scene's accepted worst block (84 %, heavy 92 %, ADR 0343) is with every effect awake, which bills and runs as it did.
- **A wake by a send:** nothing runs unbilled, and the wake waits for the fades (decision 4).
- **What isn't held:** a setting that brings a reverb nobody sends to awake by REV SEND, or a TYPE change. The bill rises in the same block (or the next, for a TYPE), the fade runs two blocks beside it: at most 7 % of a block over the booked share, as a patch edit or a TYPE switch already could, short of the net.

## Alternatives considered
- **An ON/OFF per effect in the project** (private #504's sketch). The sends already say it; a switch would add state, a page and a tail rule, and would cut what ADR 0061 keeps running.
- **The delay, reverb and chorus as Part terms** (`entry_terms`): a silent Part's first note would pay for its effect, and refuse with a full pool. The bill of the project's sends is steadier: a voice count that follows settings, never notes.
- **No hold** (the bill rises, voices fade, the effect runs at once): two blocks at up to 7.3 % over the share. The heavy scene's 92 % leaves no room for it.
- **The sum of each effect's row:** wrong by up to 170 (ADR 0261).
- **The bill at the readings exactly:** the tail's floor isn't in them.

## Consequences
- **Voices** (one Part, rev V, QUAD, no ORBIT): of 103 factory Sounds, 46 gain a voice with only their own sends up and 58 with no effect on. None loses one. The median stays 7. The PR has the table by type.
- **A send opened with the pool full may fade a voice**, and the effect waits up to a few blocks (about 3 to 10 ms) for it. Loading a Sound with sends into a project with the pool full does the same.
- **Sound:** bit for bit where admission doesn't bind. The ORBIT fixture, dense and midi_clock songs are admission-bound: their audio hashes are re-pinned, and `orbit_with_no_budget_plays_as_0_4_did` holds all four at 0.4's. No golden moved.
- **RAM:** four bytes an `Instrument`; none in FxBus (padding).
- **An asleep reverb is QUAD's.** ROOM, HALL, BLOOM, GATE and REVERSE have no whole idle skip (ADR 0214's follow-up), so turning those off frees nothing: the owner's next lever here.

## Hardware checks owed (before it gives voices on a release)
- bench-stress, BUS AWAKE: each row at or under its bill above; `BUS ASLEEP … TAIL` at or under 560 (expected 525 to 550). It sets the table's first row and, with it, the 39.
- bench-stress, WAKE (it now starts asleep, the keys held to the budget): STILL, WAKE NOTE and WAKE SEND under 512,000 with the floor's and the knobs' usual excess, 80 to 84 % of the deadline expected, and WAKE NOTE and WAKE SEND no more than 1 % over STILL. ADR 0261's gate.
- `just accept-scene` (default and `--heavy`), which wakes the sends near the voice limit: 90 % and 92 %.

## Sources
private #504, private #1036; ADR 0026, 0027, 0056, 0061, 0123, 0214, 0218, 0261, 0262, 0272, 0341, 0343. `chimera-core/tests/bus_awake_test.rs`, `idle_skip_test.rs`.
