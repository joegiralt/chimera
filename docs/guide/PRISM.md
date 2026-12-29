# PRISM

PRISM builds a Sound from layered tones. A Sound has up to four tones, **A**, **B**, **C** and **D**. Each tone is a voice of its own:
- one wave;
- a pitch envelope;
- a 2-pole filter with its own envelope;
- an amp envelope;
- two LFOs;
- a key range, a level and a pan.

A note plays every tone that is on and whose key range holds it, mixed, then runs the Part's chain: FLT, AMP and MOD, as on every engine.

A bell pad is three tones: a short glass strike on A over two slow pads on B and C. The strike rings out while the pads swell.

The chain bar reads `TONES · FLT · AMP · MOD`. TONES has nine pages, one under the other: HOME, WAVE, PITCH, FILTER, AMP, L1, L2, F.ENV and FADE. EDIT steps down them.

Each tone has a colour on every page: A blue, B amber, C rose, D violet.

## Picking a tone

Every TONES page edits one tone. **MIX + −/+** steps the tone: A, B, C, D, then ALL. Each page's hint line says so: `MIX + -/+ TONE · HOLD COPIES`.

The picked tone is drawn bright and filled in the picture, and tagged with its letter. The other tones are drawn as thinner lines behind it, and a tone that is off is not drawn, unless it is the picked one: then it is a dark dotted ray. HOME's TONE cell shows the letter.

The pictures draw the tones as they play **C4 at velocity 100**. Where a picture shows a soft hit, it is velocity 32.

## HOME

HOME's picture follows the focused cell. TONE, WAVE and LEVEL show **MIX**: who is in the stack, and how loud. LOW, HIGH and PAN show **KEYS**: where each tone plays. When each tone sounds is on [AMP](#amp).

![HOME's MIX on a bell pad, LEVEL in focus: tone A a GLASS strike, B and C pads, annotated](img/prism-home.png)

1. **Header:** the Part, the Sound and the page.
2. **The hint:** `MIX + -/+ TONE` steps the tone; `HOLD COPIES` copies it (see [Copying a tone](#copying-a-tone)).
3. **The wave:** one period of each tone's wave, under its letter. The picked tone's column is lit. A tone that is off shows `OFF`.
4. **Wave and role:** the wave's name, and `STRIKE` (a one-shot that gives its tone back) or `LOOP`.
5. **The dB scale:** 0 to −48 dB, one scale for every fader.
6. **The picked tone's fader:** its LEVEL in dB, the number under it. With LEVEL in focus its top is capped white and the number lit.
7. **Another tone's fader**, dimmer. On ALL every fader is an outline.
8. **ALL:** the tones that play C4, summed.
9. **TONE:** `A` to `D`, or `ALL`. Turning it picks the tone, as MIX + −/+ does.
10. **WAVE:** the tone's wave. It walks the waves family by family (see [WAVE](#wave)).
11. **LEVEL:** the tone's level, 0 to 127.
12. **LOW:** the lowest note the tone plays.
13. **HIGH:** the highest note the tone plays. A note outside LOW to HIGH does not play the tone, and takes no voice for it.
14. **PAN:** `L64` to `R63`. PRISM's voice is mono through the chain, so PAN does not place the tone in the stereo field: a tone panned away from the centre plays up to 3 dB quieter. See https://github.com/joegiralt/chimera/issues/138.
15. **Chain map:** TONES lit, HOME under it.

![HOME's KEYS on the same Sound, LOW in focus, annotated](img/prism-keys.png)

1. **Header.**
2. **The note:** C4, and how many tones it plays.
3. **PAN:** a crossfader. The picked tone's pan is the cap, lit while PAN is in focus; the other tones' pans are ticks on the track.
4. **The picked tone's bar:** its light over its keys, LOW to HIGH, in its colour. The bars stack A to D, each tone's letter at the left.
5. **Another tone's bar**, dimmer. On ALL every tone that is on is lit.
6. **A tone that is off:** a dotted outline over its keys, `OFF` in it.
7. **The C4 line:** the bars it crosses are the tones C4 plays, and each takes a voice.
8. **LOW's edge and note:** with LOW or HIGH in focus, the picked tone's edge is lit white, its note named and its key lit.
9. **The keyboard,** the picked tone's keys glowing, C4 marked.
10. to 15. **The cells,** as above.
16. **Chain map.**

## WAVE

![WAVE, tone A a GLASS strike in the BELL family, annotated](img/prism-wave.png)

1. **Header.**
2. **The hint.**
3. **The one-shot tag:** `ONE-SHOT · GIVES ITS TONE BACK` when the picked wave is a strike.
4. **The beat:** two tones close in pitch print how fast they beat at C4, here `B/C 2.0 HZ`.
5. **One period:** the picked tone's wave, filled, with every other tone traced at the same time scale.
6. **The first 150 ms:** a looping wave holds its level; a strike falls away. Each line ends in its tone's tag.
7. **The ruler:** each tone's pitch as a tick across all of COARSE's range.
8. **FAMILY:** `OFF`, then `BASIC`, `ALGO`, `VOX`, `BELL`, `KEYS`, `PLUCK`, `HIT` and `NOISE`. `OFF` turns the tone off and keeps its wave; turn up from `OFF` and the tone is back on, on its own wave. Another family lands on its first wave.
9. **WAVE:** the waves in family order. Turning past a family's last wave goes on into the next family.
10. **COARSE:** semitones, ±48.
11. **FINE:** cents, ±50.
12. **KEYF:** how far the tone follows the keyboard, 0 to 200 %. 100 plays in tune; 0 plays the same pitch on every key.
13. **RAND:** up to 100 cents of random detune, rolled for each note.
14. **Chain map.**
15. **Sub-page row:** WAVE underlined.

### The waves

| FAMILY | WAVE |
|---|---|
| `BASIC` | `TRI` `SAW` `SQR` `P25` `P12` |
| `ALGO` | `W1` to `W8` `TSAW` `RSQR` `SSAW`: ALGO's waves |
| `VOX` | `AH` `OO`: vowels |
| `BELL` | `RING` `RINGHI` `GLASS` |
| `KEYS` | `KEYS` `TINE` |
| `PLUCK` | `WOOD` |
| `HIT` | `CHIFF` |
| `NOISE` | `NOISE` |

`GLASS`, `TINE`, `WOOD` and `CHIFF` are strikes: one-shots of at most 150 ms, played from recipes as the note sounds. A strike gives its tone back once it has played out, so a held chord keeps only its looping tones. To make a long ring, put a strike on one tone and a looping wave on a fading amp envelope on another.

`RING`, `RINGHI`, `KEYS`, `AH` and `OO` are built for each note's own pitch as it starts, so their formants stay where they are across the keyboard.

## PITCH

![PITCH, P.T1 in focus, annotated](img/prism-pitch.png)

1. **Header.**
2. **The focused cell, large.**
3. **Its arc.**
4. **The hint.**
5. **The pitch envelope**, above and below the played note. Ticks mark a semitone (`1st`) and an octave (`8va`) each way. The focused stage is lit, and T1, T2 and T3 are labelled under it. T3, after the dotted note-off, is what letting go mid-bend does.
6. **P.START:** where the pitch starts, as a share of P.DEPTH, ±100.
7. **P.T1:** the time from START to MID.
8. **P.MID:** the middle point, as a share of P.DEPTH, ±100.
9. **P.T2:** the time from MID back to the note's pitch, where it stays while the key is held.
10. **P.T3:** let go before the envelope is done, and the pitch returns to the note over T3.
11. **P.DEPTH:** how far ±100 reaches, up to an octave either way. Small values are fine: near 0 a step is a few cents.
12. **Chain map.**
13. **Sub-page row.**

## FILTER

![FILTER, tone A band-pass, F.MODE in focus, annotated](img/prism-filter.png)

1. **Header.**
2. **The focused cell, large.**
3. **The hint.**
4. **The responses:** each tone's filter on a frequency axis, at the cutoff a held C4 at velocity 100 settles on, filled as bright as the tone is loud. For the picked tone, dotted ghosts show the filter envelope's peak and velocity 1, and marks above show F.ENV, F.VEL and F.KEYF.
5. **F.MODE:** `OFF`, `LP`, `BP` or `HP`.
6. **CUTOFF.**
7. **RESO:** 0 to 100.
8. **F.KEYF:** how far the cutoff follows the keyboard, ±100 % of an octave per octave.
9. **F.VEL:** velocity to cutoff, ±120 twentieths of an octave (±6 octaves).
10. **F.ENV:** the filter envelope's depth, in the same steps. F.ENV's page sets its shape.
11. **Chain map.**
12. **Sub-page row.**

Each tone's filter comes before the mix. The FLT block in the chain filters the layered note as a whole.

## AMP

![AMP, A.ATK in focus, annotated](img/prism-amp.png)

1. **Header.**
2. **The focused cell, large.**
3. **The hint.**
4. **The envelopes:** each tone's on the dB scale, with its handles. The picked tone is filled and the focused stage lit, A D S R under it. Dotted: the soft hit, from A.VEL. Dashed: the note an octave up, from A.KEYB. The dotted white line tagged `ALL` is the layered note, every tone that plays C4 together: AMP shows when each tone sounds.
5. **A.ATK:** attack time.
6. **A.DEC:** decay time.
7. **A.SUS:** sustain level.
8. **A.REL:** release time.
9. **A.VEL:** how much of the level follows velocity, 0 to 100 %.
10. **A.KEYB:** dB per octave around middle C, ±12: positive gets louder up the keyboard.
11. **Chain map.**
12. **Sub-page row.**

## L1 and L2

Each tone has two LFOs. L1 and L2 are the same page, one for each.

![L1, L1 SHAPE in focus, annotated](img/prism-lfo.png)

1. **Header.**
2. **The focused cell, large.**
3. **The hint.**
4. **The lanes:** `P` pitch, `F` filter and `A` amp, each with its depth. Each tone's trace starts at the note's start (the ring), runs flat through DELAY and fades in over FADE. Past 12 cycles in the window, a lane shows a band and the rate in words.
5. **L1 SHAPE:** `TRI`, `SAW`, `SQR`, `S&H` or `RND`.
6. **L1 RATE:** 0 to 127.
7. **L1 DELAY:** how long after the note starts the LFO begins.
8. **L1 PITCH:** depth to pitch, up to an octave either way, fine near 0.
9. **L1 FILTER:** depth to cutoff, ±120 twentieths of an octave.
10. **L1 AMP:** depth to level, ±100 %.
11. **Chain map.**
12. **Sub-page row.**

## F.ENV

![F.ENV, F.DEC in focus, annotated](img/prism-fenv.png)

1. **Header.**
2. **The hint.**
3. **The scale bar.**
4. **The picked tone's cutoff in time:** from CUTOFF at velocity 100 to the envelope's peak, its sustain and release, with the handles and the focused stage lit.
5. **The frequency axis.**
6. **The open band:** under the cutoff for LP, over it for HP, about it for BP. It is lit by how loud the tone is at that moment, so a tone gone quiet, or a negative depth that closes the filter, reads dark.
7. **The stages, and the depth:** FILTER's F.ENV in octaves, here `DEPTH +1.20 OCT`.
8. **F.ATK:** attack time.
9. **F.DEC:** decay time.
10. **F.SUS:** sustain level.
11. **F.REL:** release time.
12. **Chain map.**
13. **Sub-page row.**

## FADE

![FADE, L1 FADE in focus, annotated](img/prism-fade.png)

1. **Header.**
2. **The focused cell, large.**
3. **The hint.**
4. **L1 over L2,** from the note's start (the dotted line). A faint cone shows each fade-in. With KEYTRIG `ON`, one sharp trace: every note starts the LFO in the same phase. With `OFF`, a dimmer trace and a shaded band, the phases a note may start in.
5. **L1 FADE:** how long L1 takes to reach its full depth, after its DELAY.
6. **L1 KEYTRIG:** `ON` restarts L1 on every note; `OFF` lets it run free.
7. **L2 FADE.**
8. **L2 KEYTRIG.**
9. **Chain map.**
10. **Sub-page row.**

## ALL

Step past D with MIX + PLUS, or back from A with MIX + MINUS, and the page edits ALL. On ALL, turning a cell moves that setting on every tone that is on, by the same steps, so the tones keep their differences. The first tone to reach an end of its range stops them all.

![FILTER on ALL, CUTOFF turned up 12 steps, annotated](img/prism-all.png)

1. **Header.**
2. **The focused cell, large:** `ALL CUTOFF`, and the steps moved, `+12`.
3. **The hint:** `MIX + -/+ TONE · ALL TONES MOVE`.
4. **The picture:** every tone drawn as an outline, none filled.
5. **A choice reads `--`:** F.MODE, WAVE, FAMILY, an LFO's SHAPE and KEYTRIG can't move together, and turning them on ALL does nothing.
6. **Each cell reads the steps it has moved since you entered ALL on this page.** Beside the value, a bar for each tone that is on, in its colour, shows where that tone sits.
7. to 10. **The page's other cells**, each with its bars.
11. **Chain map.**
12. **Sub-page row.**

The steps go back to `+0` when you leave ALL or the page, or when the Sound changes under them (a program change, a load, a CC). The tones keep what they were moved to.

## Copying a tone

Copy one tone onto another by carrying it:

1. Hold **MIX + −** or **MIX + +** for half a second. The tone you were on is the one carried. A carry starts from A with **+** and from D with **−**; from A, **−** steps to ALL, and from D, **+** does, and neither carries anything.
2. Still holding MIX, press **−** or **+** to step to the target tone. The steps wrap A to D.
3. Let go of **MIX**. Everything about the carried tone is copied onto the target, ON included: wave, pitch, filter, amp, envelopes, LFOs and key range.

![HOME carrying tone A onto C, annotated](img/prism-copy.png)

1. **Header.**
2. **The carry's hint:** `LET GO OF MIX COPIES A TO C`. Over the carried tone itself it reads `LET GO OF MIX CANCELS`.
3. **The carried tone,** A, its fader dimmed while C is picked.
4. **The target,** C: off until the copy lands.
5. to 10. **The target's cells**, as they are before the copy.
11. **Chain map.**

Letting go over the carried tone copies nothing. Any other key, a page change, a Part change, a program change or any other write to the Sound (a CC, for one) cancels the carry with nothing written.

## Voices count in tones

PRISM's polyphony counts tones, not notes. A note takes a tone from the pool for each tone that sounds at its key: a four-tone Sound uses four for each note. A strike hands its tone back once it has played out. When the pool runs out, the oldest whole note is taken back, all its tones together, released notes before held ones.

![MIXER › PRT › VOICES on a PRISM Part, annotated](img/prism-voices.png)

1. **Header:** MIXER, PRT, VOICES.
2. **VOICES**, in focus.
3. **`N OF M TONES`:** N tones sounding on this Part now, of the M its Sound could have at once. M follows the measured cost of the Sound's tones, so it changes with the Sound.
4. **The Parts' voice bars.**
5. **MODE.**
6. **VOICES.**
7. **RESERVE.**
8. **Chain map:** PRT lit.
9. **Sub-page row:** VOI underlined.
