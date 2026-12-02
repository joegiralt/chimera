# Randomize

SETTINGS › PART › RANDOMIZE rolls a new Sound on the current Part. Each roll stays inside ranges that keep it musical:
- the note keeps its pitch;
- envelopes come from a family you pick;
- modulation is bounded;
- levels stay close to the engine's INIT.

A roll is never silent and never blasts. The same seed and amounts on the same Sound always roll the same result, so a Sound you like is easy to find again.

## The page

![RANDOMIZE, SEED turned to 42, annotated](img/randomize.png)

1. **Breadcrumb:** the Part being rolled.
2. **The focused cell's value.**
3. **The hint:** `TURN  ROLLS THE SOUND`. Every cell on this page rolls when you turn it.
4. **The amounts:**
   - **A OSC**: the oscillators or operators.
   - **B ENV**: the envelopes.
   - **C TONE**: brightness and depth.
   - **D MOD**: movement.

   `OFF` leaves that part of the Sound as it is.
5. **E SEED**, 0 to 255. Each detent rolls a new Sound. Turn back to a seed and its Sound comes back.
6. **The project reads `* MODIFIED`.** The Part's strip in SETTINGS › PART reads `* EDITED`.

## The amounts

| Cell | Values | What it rolls |
|---|---|---|
| OSC | `OFF` `PURE` `RICH` `WILD` | ALGO: the algorithm and each operator's ratio and wave. Carriers stay in octaves, so the note keeps its pitch. `WILD` can blend two algorithms with MORPH. VA: MODE, the waves and OSC 2's interval (octaves, then fifths and fourths), with detune, SUB, SHAPE and NOISE. MODAL: STRUCT and POS, and from `RICH` the MODEL. TAPE: nothing (the sample's pitch is its own) |
| ENV | `OFF` `PLUCK` `PAD` `ANY` | The amp envelope's family: `PLUCK` strikes and decays, `PAD` swells and holds, `ANY` can be either or between. ALGO: every operator's envelope. VA and TAPE: ENV 1. MODAL: DAMP, how long it rings |
| TONE | `OFF` `SOFT` `BRIGHT` `WILD` | The filter's CUTOFF and RESO (its TYPE and MODE stay). ALGO: the modulators' depth, FEEDBACK and VEL. MODAL: BRIGHT, BODY, COLOR and BURST |
| MOD | `OFF` `SUBTLE` `MOVING` `WILD` | LFO 2 and LFO 3's rate and shape, ENV 2, and how far ENV 2 and LFO 2 move CUTOFF and LFO 3 moves RESO. MODAL: the ensemble too |

Each amount draws on its own, so changing one leaves what the others rolled. On ALGO, an operator that OSC turns from a modulator into a carrier (or back) takes the envelope and depth of its new role.

A roll never touches:
- the Part's LEVEL, PITCH or sends;
- LFO 1 (the mod wheel's vibrato);
- a TAPE Sound's source, MODEL and place.

## On a DRUM Part

On DRUM the amounts roll pads, never the Part's Sound. **F TARGET** picks which:
- `PAD` rolls the selected pad;
- `KIT` rolls every pad but a NONE one.

Turning TARGET rolls nothing; the next turn of another cell does. A pad rolls the same alone or with its kit, at the same seed.

| Cell | What it rolls on a pad |
|---|---|
| OSC | The machine's structure knobs: SWEEP, SPREAD, SHAKE, JINGLES, GRAINS, RING, SHIMMER, TOP, HEAD, START, HARMONICS |
| ENV | The machine's times (DECAY, SWEEP TIME, SNAP DECAY, GRAIN LENGTH) and a shaped AMP's attack, hold and decay |
| TONE | TONE, CLICK, SNAP, NOISE, DRIVE, DAMP, HARDNESS, the machine's filters, and the pad filter's CUTOFF (down from open, at most two octaves) and RESO |
| MOD | The pad's mod envelope, its LFO's speed and depth, and its routes' amounts. A CUTOFF route only opens, and a VOLUME route never ducks past half |

Each window is centred on the machine's own setting: `PURE` ±16 steps, `RICH` ±40, `WILD` ±64. A hat's NOISE and HIGH PASS and a shaker's HARDNESS never go past `PURE`: further out they drown or silence the pad.

A roll never touches a pad's MACHINE, its tuning (PITCH, INTERVAL, TOP TUNE), LEVEL, PAN, CHOKE, RETRIG, VARIETY or AMP MODE and VEL, the kit's TONAL and KIT VARIETY, or a cell that would make a hit cost more (COWBELL's BUMP, IMPULSE's SWEEP, SWEEP TIME and WIDTH).

Every roll starts from the kit as it was when the rolls began. Turning all four amounts back to `OFF` brings back the selected pad as it was, or with `KIT` the whole kit, and SEED browses rolls of the same kit. An edit to the kit itself starts again from the kit as it then is; edits elsewhere don't.

On other engines TARGET is dimmed: it does nothing there.

## Undo

A roll is an edit like a turn of any knob: the Sound glides to it while you play. To get the Part's saved Sound back, use SETTINGS › PART › RELOAD FROM PROJ. Nothing is saved until you save the Part (SAVE TO PROJ or SAVE TO LIBRARY).

With an incomplete update the cells read `NEEDS UPDATE`, and turning them rolls nothing.
