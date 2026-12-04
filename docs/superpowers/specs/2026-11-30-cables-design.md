# CABLES: one Part's audio modulates another Part's engine (chimera-releases#49)

Date: 2026-11-30. Design only: not scheduled, nothing built. Proposed on
chimera-releases#49. An ADR follows if a prototype is worth building on.

## Intent

Engines that play each other, not only beside each other: a DRUM pattern
that roughens a held ALGO note, an ALGO operator into a VA Part's OSC 1. It
has to be quick to patch, plain to read later, and free when unused.

## Words

- A **route** is inside a Sound and lives in the MOD matrix.
- A **cable** runs between two Parts and lives in the project.

The page is CABLES (chain map: CBL). LINK, ROUTE, SEND, TAP and PATCH
already mean other things here. The source Part **feeds** the other.

## Decided (owner, 2026-11-30)

1. The name is CABLES, not a second modulation matrix.
2. A cable belongs to the project, never to a Sound: a Sound can't name a
   Part, and loading one must not switch on modulation nobody asked for.
3. A cable stays plugged in when either Part's Sound changes.
4. Not ALGO alone: either end may be any engine's, such as an operator of
   one Part into OSC 1 of a VA Part. (The issue asks for ALGO operators as
   the first destination; this goes further.)

## Restrictions, and why

| Restriction | Why |
|---|---|
| Never saved with a Sound | A Sound can be loaded on any Part of any project, so "Part 2" means nothing in it |
| Audio inputs only, not every parameter | The rest are read once a block (64 samples): audio into them would step |
| One source mix for every voice | The source Part's notes have no one-to-one match with the receiver's |
| A fixed 64 samples late | Voices render in slot order, so the source's block may not be done yet |
| No loops, no Part into itself | Feedback through a block's delay rings at a fixed pitch |
| Four a Part | They fit one screen, and bound the cost |

## Proposed

### Where

The receiving Part's mixer, under PART beside VOICES and EQ. The receiver
grabs the signal, so the list of what reaches a Part is on that Part.

```
 mixer:  PART ── SENDS ── CHORUS ── DELAY ── REVERB ── MASTER
          ├ VOICES
          ├ EQ
          └ CABLES
```

### The page

Four cables a Part, all on one screen, the six cells below. Mock-ups, drawn
with the firmware's own components:

| Part 1, a VA Sound | The same, Part 1 now TAPE | Part 2, the source |
|---|---|---|
| ![CABLES](2026-11-30-cables/cables.png) | ![A dormant cable](2026-11-30-cables/cables_dormant.png) | ![FEEDS PART 1](2026-11-30-cables/cables_feeds.png) |

- FROM: OFF, then the other Parts. The receiver itself isn't listed.
- SOURCE: AUDIO (the whole Part), or a part of its engine (below).
- TO: the receiving engine's audio inputs (below). Every list is short
  enough for one knob.
- AMOUNT: bipolar, 0 by default, eased as every knob is. Squared either side
  of 0, as the sends are (ADR 0278), and SEQ + turn steps it fine (ADR 0279):
  the first steps have to be subtle. The prototype's clips settle the curve.
- MIX + MINUS unplugs the cable. No modal and no new chord.
- No preference: OFF is the default.

A source Part's page says `FEEDS PART 1`. A fed operator's page shows the
source's mark (`P3`), so the sound is never unexplained.

### The ends

Audio rate needs an input that is read every sample, so TO lists inputs
an engine has, never every parameter. What exists today:

| Receiver | TO | Today |
|---|---|---|
| ALGO | OP 1 to OP 6, phase | Operators take links; a tap is one more |
| VA | OSC 1, OSC 2, phase | The read phase (ADR 0158), in its `MOD` renders: the MODEs that move it use it, plain ones (MIX) don't yet |
| Any engine | FREQ, Q, VCA, FOLD | The OP 5/6 taps' four inputs (ADR 0096); the filter is every engine's, the taps ALGO's alone so far |
| MODAL | EXCITE, the exciter's signal | To design |
| TAPE | POSITION, the read head | To design; streamed sources may not allow it |
| DRUM | None of its own at first | Its filter inputs, which are the pad's |

| Source | SOURCE |
|---|---|
| Any engine | AUDIO |
| ALGO | OP 1 to OP 6, summed over its voices; its level and envelope apply |
| VA | OSC 1, OSC 2, summed |

An operator used only as a source still plays its part in its algorithm.

### When it can't reach

| Event | The cable |
|---|---|
| Receiver's Sound saved | Not saved with it |
| Another Sound of the same engine, either end | Plays, on the same input and output |
| Receiver lacks the input (OP 2 on a VA Part) | Dormant: dimmed, `NEEDS ALGO`, costs nothing, can be unplugged; AMOUNT doesn't turn |
| Source lacks the output (OP 4 on a TAPE Part) | Dormant the same way, and silent: it never falls back to AUDIO |
| The engine comes back | Plays at the same amount |
| FREQ, Q, VCA, FOLD, and AUDIO | Any engine: never dormant |
| Source silent or empty | Adds nothing |
| Source muted or its fader moved | Fader, pan and expression don't reach the tap; a mute that stops notes does |
| Project loaded | That project's cables |

A cable never remaps to another engine's parameter. Every ALGO Sound has
six operators and every VA Sound two oscillators, so a change between two
Sounds of one engine never breaks one. An operator can mean
different things in two Sounds, so one cable can sound
very different in each: accepted, as a real cable would.

### The signal

- An AUDIO tap is the source Part's mono bus, after its voices and before Part
  EQ, WIDTH, expression, level, pan, sends and effects. No mixer move
  changes a timbre.
- To feed a cable unheard, a source Part needs its LEVEL and its three sends
  at 0: the sends are taken before LEVEL. The manual says both.
- Voices render in slot order, not Part order, so the receiver reads the
  source's **previous block**: a fixed 64 samples (1.33 ms at 48 kHz). The
  block's order then never matters.
- A loop of cables is refused when it is plugged, and names why.
- Every voice of the receiver gets the same mix of the source. Per-note
  matching is another, much larger feature.
- A tap of an operator or oscillator is summed over the Part's voices, as
  each leaves it, before that Part's filter and VCA.
- Into an operator the tap is one more phase input, beside the algorithm's
  own. A table, noise or formant operator takes links today; each needs
  proving with a tap.

### Types

- `CableTo` is an enum of audio inputs, each naming its engine (or any),
  not a `ParamAddr`: a cable into a block-rate parameter can't be written.
  Dormant is a match on the engine, not a flag.
- `CableFrom` is a Part other than the receiver, validated on load.
- `CableSource` is an enum of outputs, the same way. Both have append-only
  disk codes.
- A project record of its own; projects without it load with no cables.
  An unknown source code loads as dormant and is kept on save.

## Cost, from today's bills (cycles a sample at rev V; not measured)

| What | Cost |
|---|---|
| A link in a table operator (`COST_LINK`, ADR 0343), the nearest term | 11 a voice |
| The same over 12 voices | 132, under 2 % of the 8,000 booked |
| A VA MIX voice on its own Part, as a source | 671 + 274 = 945, 12 % |
| A formant operator as the target (`COST_FRMT_LINKED` over `COST_FRMT`) | 170 a voice |
| VA's FM over MIX, the nearest to a fed OSC 1 | 80 a voice |
| A FREQ or Q tap's shaping (ADR 0096) / VCA / FOLD | 80 / 30 / 45 a voice, more with the clip and move terms |
| An operator as the source (ADR 0096's capture) | 15 a source voice |
| RAM: one kept block for each tap in use | 256 B; a limit on distinct taps bounds it (six: 1.5 KB) |

The cable is cheap; the Part that feeds it isn't. It spends voices whether
or not it is heard. To settle: the kernel's no-PM fast path
(`skip_pm_gains`) is lost on a fed operator, both kernel loops
(`render_ops`, `render_samples`) need the input, and the bank 1 stub for
the kept block has to fit a frozen bank.

## Risks

- **Aliasing.** Phase modulation by a bright source (VA saws, DRUM noise)
  aliases, and depth makes it worse. The prototype is judged by ear first.
- **Level.** A chord's sum can pass ±1. The OP 5/6 taps clamp there
  (ADR 0096); whether a cable clamps or scales is the prototype's.
- **Flash.** Each new input is a render variant in an engine's inner loop;
  VA's are monomorphs by MODE (ADR 0158), so OSC inputs cost the most.
- **ADR 0096** refuses audio-rate taps to operator pitch or level, as
  double FM. Phase is a different input but a near one: the ADR for this
  would extend that decision.

## Goals, non-goals

- Goals: a patch made in four turns; readable from either Part; bit for bit
  today's output with no cable.
- Non-goals: per-note or MPE matching, feedback between Parts, replacing an
  operator's waveform, control-rate sources.
- It fails if it takes a manual to find out why a Part sounds different.

## Later

AMOUNT from a learned CC first, then a wheel or pressure (asked for on
Elektronauts). TILT is the nearest precedent: a Part's setting, outside the
Sound, that takes a learned CC. A MIDI map is saved with its Sound, so one
that names a cable would reach any Part that loads it: that needs a rule.

SOURCE could carry values as well as audio: WHEEL and PRESS are one value a
Part already; LFO, ENV, VELO and NOTE belong to a voice, so they need a rule
(the newest note's, say). Their TO is any parameter the matrix reaches,
which doesn't fit on a knob: that needs a gesture of its own.

## Alternatives

- **A cross-Part row in the Sound's matrix.** Few presses, but it mixes
  project data into a page that is otherwise the Sound's, and needs its
  columns kept out of the Sound's registry.
- **MIX + PLUS, then choose a Part.** A modal for each connection; and
  MIX + PLUS marks a destination, whose Part is already known.
- **Five grids, one a source Part.** Mostly empty cells, and five pages to
  learn what reaches one Part.
- **Amounts in the Sound, the Part in the project.** A loaded Sound would
  start modulating on any Part with a source already chosen.

## Order

1. A host prototype: AUDIO and an operator into ALGO's operators, VA's
   OSC 1 and the filter's FREQ, rendered clips for the owner's ear: a DRUM
   pattern into a held ALGO note and a ringing MODAL Part into VA's OSC 1
   among them, each with a slow AMOUNT sweep. Stop here if it isn't worth it.
2. Measured cost and flash; the ADR.
3. Engine, project record, page, editor, manual. ALGO's inputs, the
   filter's and AUDIO first; then VA's, then MODAL's and TAPE's if they
   prove out. The page and the file are the whole design's from the start.
