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
| Over | 39 | 42 | 39 | 18 | 40 | 20 | 21 | 0 |

The whole bus was read twice for ADR 0343: 1,251 on the base build, whose rounding set `COST_NO_TAPE` at 1,255, and 1,255 on the re-billed one. The table takes the costlier.

## Decision
1. **What counts as awake** (`fx_bus::awake`, `instrument::bus`). An effect is billed while it is fed or isn't at rest. Fed: any Part's send to it is above 0, whether or not that Part sounds, or still easing to 0 on a Part that can sound this block (a silent one's eases land unheard, so a Sound swapped on it bills the new sends alone); the reverb while the delay is fed or runs and REV SEND is up or still easing; the delay under TYPE GRAIN; the reverb under any TYPE but QUAD, or with DUCK up, which all run unfed. So a note never wakes an effect the bus doesn't bill, and an effect is "off" when no Part sends to it and its tail has ended. MIX 0 and TYPE OFF don't count: such an effect runs on (ADR 0061).
2. **At rest** (`Rest`) means the last block took the whole idle skip of ADR 0214: the chorus's lines and the delay's all zero on a +0 send; QUAD's ring, decimator and return quiet, no TYPE switch, DUCK idle. Each bill adds the TYPE's, GRAIN's, SMART EQ's and KEY's extras as before.
3. **A setting turned on a resting effect doesn't wake it.** The idle skips now hold while MIX, DEPTH, RATE, FDBK, SAT, TONE, MECHANICS, TIME (its crossfade and SYNC's glide) and QUAD's SIZE (its crossfade) and DAMP move: each state moves as the full block moves it, and the return is the same +0s (`settle`, `Ring::process`, `chorus::kern`). Without this a wandering MIDI clock would wake a synced delay nobody hears and shed a voice for it.
4. **QUAD rests at any DAMP.** ADR 0214 left a ring whose DAMP state holds ±1 LSB (DAMP above about 0.72) on its full path. With every line zero and the state within an LSB, that path writes nothing at gains under 1, whatever DAMP does, so the skip steps the state alone (`idle_damp`), bit for bit. Nothing is flushed. (In 360 host tails at DAMP 0.75 to 1 none held the LSB; the ring's own test starts there.)
5. **A wake never runs beside the voices it sheds** (`Wake`). An effect at rest that comes to be fed is billed in the block it does, so `recost` sheds in that block by ADR 0027's rule (the oldest tail, else the newest held note, faded over two blocks). While what sounds, the fading voices among it, doesn't fit beside the new bill, the effect is `Held`: its block is silence, nothing in it moves, and its sends stay at 0. The first block everything fits it is let go and hears its sends, which ease in from there (ADR 0123; REV SEND with the reverb's). A send closed meanwhile leaves it at rest. GRAIN started on a resting delay and REV SEND raised under a delay that sounds are held the same way. "Fits" is judged on what shedding can bring down: knob glides and DRUM's follow aren't in it (ADR 0117: they never shed), so a hold ends once the fades do. Where it fits already, nothing is held and every block is bit for bit as before.
6. **A note beside a wake is judged on it** (`before_notes_in`): the bus's bill rises to the block's settings before the block's first note, so the note finds room on the risen bus, steals or is refused. One corner is billed later: a silent Part that swaps its sends and starts a note in the same block eases its old send out under that note, so the block's start bills the old effect too and may shed for it; the old effect counts as newly fed and is held with the new one. A bill that rises after a note's `recost` sheds in its own block (`costed` is dropped).
7. **The block's start is bank 2's** (`AdmitDoor::open_block`, an S4 group): the new Sounds' fades (`fade_replaced_in`), the bus's bill with the extras' sum that bank 1's `render` had, `recost`, then the wakes, so a wake is judged on the block's own bills. The door closed, the bus is billed `FxBus::COST`, the TYPE's and GRAIN's extras out of it: none of its effects runs, and a hold left on stays till the door opens.
8. **`master-tape`** bills its bus whole: no row reads it asleep.

Each bill is its reading and 0 to 42 more. The sets with the reverb asleep have 39 or more, past what a reverb at rest after a tail may still run (on the unit's flush-to-zero the tail gate's low-pass can hold a floor, so its loop and the interpolators' bounds run: 18 and about 4 instructions a ring sample on the thumb build, about 19 cycles a sample by ADR 0056's method); the BUS ASLEEP row never played a tail. DAMP turning on a held LSB steps four states a ring sample more (about 12 cycles by the same method); the TAIL rows read the tail's floor with DAMP still, so that is by count alone, inside the 39.

## Why a wake doesn't overrun
- **Steady:** a bus billed at or over its reading takes no more beside full voices than the whole bus did beside the whole bus's voices. The acceptance scene's accepted worst block (84 %, heavy 92 %, ADR 0343) is with every effect awake, which bills and runs as it did.
- **A wake** (a send opened, a Sound with sends loaded, REV SEND raised, GRAIN or DUCK set at rest): billed before it runs, and it doesn't run until the fades are over. `no_block_runs_an_effect_unbilled` holds both over 48,000 random blocks, sends closed inside holds and TYPEs among them.
- **What rises beside what already runs, unheld as before this change:** GRAIN set on a delay that isn't at rest (+320 for the two blocks of the shed's fade, 3.2 % of the deadline), a patch edit, and a reverb TYPE's extra, whose engine starts 19 blocks after its set. From the accepted heavy worst block (92 %) the first can reach 95.2 %, past the 95 % net, which then sheds one voice (ADR 0273); it did on 0.4 too. It is not an overrun. WAKE GRAIN reads the held case.

## Alternatives considered
- **An ON/OFF per effect in the project** (private #504's sketch). The sends already say it; a switch would add state, a page and a tail rule, and would cut what ADR 0061 keeps running.
- **The delay, reverb and chorus as Part terms** (`entry_terms`): a silent Part's first note would pay for its effect, and refuse with a full pool. The bill of the project's sends is steadier: a voice count that follows settings, never notes.
- **No hold** (the bill rises, voices fade, the effect runs at once): two blocks at up to 7 % of the deadline over the share. The heavy scene's 92 % leaves no room for it.
- **Holding by the bills with the glides in:** a steady CUTOFF stream then keeps a send shut as long as it lasts.
- **The sum of each effect's row:** wrong by up to 170 (ADR 0261).
- **The bill at the readings exactly:** the tail's floor isn't in them.

## Consequences
- **Voices** (one Part, rev V, QUAD, no ORBIT): of 103 factory Sounds, 46 gain a voice with only their own sends up and 58 with no effect on. None loses one. The median stays 7. The PR has the table by type.
- **A send opened with the pool full may fade a voice**, and the effect waits for that fade (two blocks, about 3 ms, and as long again for each it overlaps). Loading a Sound with sends into a project with the pool full does the same.
- **A reverb TYPE set at rest and held** starts its switch when it is let go, while `RevBill` counts from the set: a hold of more than two blocks leaves FADE IN's last blocks without `SWITCH_COST` (62), under 1 % of the deadline, on a switch from a reverb nobody hears.
- **Sound:** bit for bit where admission doesn't bind. The ORBIT fixture, dense and midi_clock songs are admission-bound: their audio hashes are re-pinned, and `orbit_with_no_budget_plays_as_0_4_did` holds all four at 0.4's. No golden moved.
- **RAM:** eight bytes an `Instrument`; none in FxBus (padding).
- **An asleep reverb is QUAD's.** ROOM, HALL, BLOOM, GATE and REVERSE have no whole idle skip (ADR 0214's follow-up), so turning those off frees nothing: the owner's next lever here.
- ADR 0214's note that QUAD never idles at high DAMP no longer holds.

## Hardware checks owed (before it gives voices on a release)
- bench-stress, BUS AWAKE: each row at or under its bill above. `TAIL D0`, `D38` (DAMP's default, 0.3) and `D122` (0.95): each at or under 560 (expected 525 to 550). They set the table's first row and, with it, the 39.
- bench-stress, WAKE (it now starts asleep, the keys held to the budget): STILL, WAKE NOTE, WAKE SEND, WAKE REVS (REV SEND raised 600 blocks in, past the delay's first repeat, so under a sounding one) and WAKE GRAIN under 512,000 with the floor's and the knobs' usual excess, 80 to 84 % of the deadline expected, and each wake no more than 1 % over STILL. ADR 0261's gate.
- `just accept-scene` (default and `--heavy`), which wakes the sends near the voice limit: 90 % and 92 %.

## Sources
private #504, private #1036; ADR 0026, 0027, 0056, 0061, 0123, 0214, 0218, 0261, 0262, 0272, 0341, 0343. Unit runs of 2026-11-24 and -25 (phase 0, the pool's, ADR 0343's base and re-billed). `chimera-core/tests/bus_awake_test.rs`, `idle_skip_test.rs`; `dsp::ring`'s tests.
