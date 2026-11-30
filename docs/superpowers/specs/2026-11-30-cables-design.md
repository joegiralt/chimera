# CABLES: one Part's audio modulates another Part's ALGO operator (chimera-releases#49)

Date: 2026-11-30. Design only: not scheduled, nothing built. Proposed on
chimera-releases#49. An ADR follows if a prototype is worth building on.

## Intent

Engines that play each other, not only beside each other: a DRUM pattern
that roughens a held ALGO note, a VA Part as an FM modulator. It has to be
quick to patch, plain to read later, and free when unused.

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

Four cables a Part, all on one screen, the six cells below:

```
 PART 1 · CABLES
 ─────────────────────────────────────
 ▸1  P3 DRUM    AUDIO → OP 2     +40
  2  P5 TAPE    AUDIO → OP 3     -12
  3  -
  4  -
 ─────────────────────────────────────
 A CABLE      B FROM       C SOURCE
   1            P3           AUDIO
 D TO         E AMOUNT     F
   OP 2         +40
```

- FROM: OFF, then the other Parts. The receiver itself isn't listed.
- SOURCE: AUDIO alone for now. The cell and its saved code exist from the
  start, so later sources don't change the page or the file.
- TO: OP 1 to OP 6, phase.
- AMOUNT: bipolar, 0 by default, eased as every knob is.
- MIX + MINUS unplugs the cable. No modal and no new chord.
- No preference: OFF is the default.

A source Part's page says `FEEDS PART 1`. A fed operator's page shows the
source's mark (`P3`), so the sound is never unexplained.

### When it can't reach

| Event | The cable |
|---|---|
| Receiver's Sound saved | Not saved with it |
| Another ALGO Sound on the receiver | Plays into the same operator |
| Receiver's Sound isn't ALGO | Dormant: dimmed, `NEEDS ALGO`, costs nothing, can be unplugged; AMOUNT doesn't turn |
| Back to ALGO | Plays at the same amount |
| Source's Sound changed | Plays the new Sound |
| Source silent or empty | Adds nothing |
| Source muted or its fader moved | Fader, pan and expression don't reach the tap; a mute that stops notes does |
| Project loaded | That project's cables |

A cable never remaps to another engine's parameter. Every ALGO Sound has
six operators, so a change between two of them never breaks one. An
operator can mean different things in two Sounds, so one cable can sound
very different in each: accepted, as a real cable would.

### The signal

- The tap is the source Part's mono bus, after its voices and before Part
  EQ, WIDTH, expression, level, pan, sends and effects. No mixer move
  changes a timbre.
- Voices render in slot order, not Part order, so the receiver reads the
  source's **previous block**: a fixed 64 samples (1.33 ms at 48 kHz). The
  block's order then never matters.
- A loop of cables is refused when it is plugged, and names why.
- Every voice of the receiver gets the same mix of the source. Per-note
  matching is another, much larger feature.
- Into the operator the tap is one more phase input, beside the algorithm's
  own. A table, noise or formant operator takes links today; each needs
  proving with a tap.

### Types

- `CableTo` is an operator, not a `ParamAddr`: a cable into another
  engine's parameter can't be written.
- `CableFrom` is a Part other than the receiver, validated on load.
- `CableSource` has one variant and an append-only disk code.
- A project record of its own; projects without it load with no cables.
  An unknown source code loads as dormant and is kept on save.

## Cost, from today's bills (cycles a sample at rev V; not measured)

| What | Cost |
|---|---|
| A link in a table operator (`COST_LINK`, ADR 0343), the nearest term | 11 a voice |
| The same over 12 voices | 132, under 2 % of the 8,000 booked |
| A VA MIX voice on its own Part, as a source | 671 + 274 = 945, 12 % |
| A formant operator as the target (`COST_FRMT_LINKED` over `COST_FRMT`) | 170 a voice |
| RAM: one kept block a source Part | 256 B, 1.5 KB for all six |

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
- **ADR 0096** refuses audio-rate taps to operator pitch or level, as
  double FM. Phase is a different input but a near one: the ADR for this
  would extend that decision.

## Goals, non-goals

- Goals: a patch made in four turns; readable from either Part; bit for bit
  today's output with no cable.
- Non-goals: per-note or MPE matching, feedback between Parts, replacing an
  operator's waveform, a source other than AUDIO.
- It fails if it takes a manual to find out why a Part sounds different.

## Later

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

1. A host prototype: the tap into the kernel, rendered clips of DRUM, VA,
   MODAL and TAPE into ALGO, for the owner's ear. Stop here if it isn't
   worth it.
2. Measured cost and flash; the ADR.
3. Engine, project record, page, editor, manual.
