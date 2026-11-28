# 0093. TAPE plays 12-bit card sources from the pool through seven RAM machines; STRETCH is the S950's stretch in real time (amends 0087)

- **Status:** Accepted (owner, 2026-10-07)
- **Deciders:** owner (private #279 rulings, 2026-10-01 to 2026-10-04), firmware;
  revised after two adversarial reviews (2026-10-04); amended in place
  while Proposed (owner, 2026-10-05, private #369): the models become seven
  machines, and END before START replaces REVERSE (§ Machines below)
- **Amends:** [0087](0087-sound-pool-by-memory-budget.md) (Proposed, on
  `sound-pool-budget`):
  - `SourceHead`'s payload is fixed: shape, count, root, period;
  - the CRC covers the structure and the bytes, never a root or period;
  - `held` starts with a 16 B descriptor;
  - a TRON instrument is one `ZoneSet` source.

## Context
The owner ruled that TAPE is one engine whose samples are raw oscillator
material:

- Four shared macros: POSITION, MOTION, TAPE and AGE.
- Sources are 12-bit, with a rate per source, S950-style. They live
  write-once on the card as sealed `/CHIMERA/TAPES/<CRC>.SRC` files.
- They are held whole in ADR 0087's arena for the random-access models.
- The models are LOOP, TRANSWAVE, REVERSE, PING-PONG, SCRUB, and STRETCH,
  an S950-style time-stretch.
- TRON (streamed) is next, and RESAMPLE/PROCESS come later. Neither may be
  blocked.

The card is sealed in the case, so WAVs arrive over USB. The 160 KiB arena
leaves 153 600 B for sources beside NEW. The budget is 7 000 cycles a
sample on rev V and 5 833 on rev Y; ADR 0091 reserves 2 016 of either.
Flash has about 97 KB left after private #337.

The master tape stage holds the name `Tape` in code (`BlockRef::Tape`,
code 23, ident `"TAPE"`, ADR 0055).

## Decision
- **Names.** `BlockRef::Tape` stays the master stage: three unmerged
  branches use it 54 times.
  - The engine is `EngineType::Tape` (engine code 2), with block
    `BlockRef::TapeEngine` (code 34, ident `"TAPE_ENG"`), `dsp/tape_engine/`
    and `TapeEngineParams`.
  - The master stage's on-screen word becomes **REEL** (page short, matrix
    labels, bench row; UI strings only).
  - The engine's home page is **DECK**.
  - On screen, TAPE names only the engine and its macro.
- **The engine:** one `SlotKind::Tape`, about 200 B, inside the slot
  `ModalEngine` already sizes. `TapeModel` codes: LOOP 0, PING-PONG 2,
  TRANSWAVE 3, SCRUB 4, STRETCH 5, TRON 6, ONESHOT 7; 1 (REVERSE) is
  retired (§ Machines).
- **Sources.** Mono, 12-bit and packed (ADR 0087).
  - `SourceHead` holds the `SourceRef`, `shape` (`Plain`, `Transwave` or
    `ZoneSet`), `count`, `root` (MIDI cents), `period` (YIN, Q16.16; 0 is
    unpitched) and a name: 34 B.
  - The CRC covers shape, count, any zone layout and the bytes. Root and
    period are labels in the file, so re-importing with a corrected root
    makes the same file.
  - **Playback identity lives in the Sound:** picking SOURCE copies the
    root and period into the Sound (ROOT, PERIOD; a zone set's into a
    `ZoneTune` record, 0x001A). A project then tunes the same on every
    card.
  - `held` begins with a 16 B descriptor (shape, count, rate, head
    frames), so the audio
    reads a source's shape from its own bytes.
  - Files are written by ADR 0087's `write_source`: verified, then sealed.
    A sealed failing file reads as missing and is never rewritten. A torn,
    unsealed one is replaced.
  - Loops are Sound parameters, as on the Digitakt.
- **TRON** (decided now, before 0x0016 freezes): **one `ZoneSet` source per
  instrument.**
  - It is a single file with up to 24 contiguous zones, described by a
    `SourceZones` record (0x0019). Its layout (start, frames, key) is in
    the CRC; each zone's root and period are labels, copied into the
    Sound's `ZoneTune`.
  - In the arena: the descriptor, the layout, then each zone's head.
  - **Built (TAPE Task 10):** a zone table is valid only as 1–24 zones
    end to end from frame 0, each at least `MIN_SOURCE_FRAMES`, keys
    rising MIDI notes, ending at the head's frames; `SourceZones` and
    `SourceLayout` can't hold anything else. The `SourceZones` record
    comes right after the head; a `ZoneSet` written without it, or under
    a CRC that leaves the layout out, reads as damaged. A `SourceRef`
    doesn't count zones: a project load's plan reads them from the file's
    listed size (`listed_zones`), so it costs a zone set exactly, and the
    read keeps what the file says. A Sound's `ZoneTune` lives inside its
    `TapeSource`, beside the ref it tunes.
  - **A head covers only the time until its first refill lands.** Its
    length is the descriptor's `head_frames`, so the format freezes none.
    TRON's spec sizes it from benched worst-case stalls and the refills one
    UI pass queues: a six-note chord queues about 32 ms of 5.4 ms reads,
    landing the last near 58 ms, and wow adds up to 33 cents of speed.
    The lone-note estimate (35 ms, 1 024 frames, 18 576 B an instrument,
    six Parts about 75 % with NEW) is an estimate, not a promise.
  - At about 3.5 MB, a zone set is past `put`'s 1 MiB. It needs ADR 0094's
    chunked `put` made resumable (256 KiB chunks, each with its own CRC and deadline,
    resumed from the unsealed file's length, sealed when whole), under its
    own future ADR, before TRON ships.
  - Six TRON Parts are six sources, so `MAX_SOURCES` = 32 and the `u32`
    `sounding` mask stand, and `SourceRef` freezes unchanged.
- **The voice:**
  - It latches the `SourceId` at note-on, and reads its row each block,
    keeping no pointer across blocks.
  - Its id sets the audio's `sounding` mask.
  - Every tap index is clamped to the row's frames, or wrapped inside a
    transwave frame: the `SourceReader`'s safety argument.
  - A note-on with no playable source is refused before voice allocation.
- **The read:**
  - a 32.32 head;
  - `inc = rate/48 000 · 2^((note·100 + pitch − root)/1200)`, computed once
    a block, ramped per sample, and clamped to 16;
  - a 12-bit decode;
  - 4-point, 3rd-order Hermite interpolation (Niemitalo).

  Its passband is −0.24 dB at 0.2 fs and −1.83 dB at 0.35 fs. Its worst
  image is −51 dB at 0.1 fs, −30 dB at 0.2 fs and −13 dB at 0.35 fs. The
  importer therefore band-limits at **0.35 × rate.**

  There is no anti-aliasing on pitch-up. Content folds above
  `24 000 / (0.35 · rate)` times a source's own speed (+18.2 semitones at
  24 kHz). That is the SP-1200's character, kept and bounded. The S950,
  with its per-voice clocks, didn't fold.
- **Macros.** The home page is MODEL, POSITION, MOTION, TAPE, AGE and SPACE,
  as on MODAL's RES. SIZE is on the model page with XFADE, DRAG and TYPE.
  - All five are modulatable and eased per block (ADR 0056).
  - TAPE is ADR 0053's `Transport` on the head's speed, once a block, one
    per voice: its offsets' sum is the deviation in cents (±25 of wow,
    ±8 of flutter), added to `inc`'s sum before the clamp, so the floors
    take the wow and no head passes `INC_MAX`. Each voice is seeded by its
    index, its phases a golden ratio of a turn apart; each note draws its
    wow rate within ±10 %, the phase running on, so voices' wows never
    lock (TAPE Task 9). It runs, and is billed, when
    stored above 0 or routed (`tape_runs`).
  - AGE is a falling one-pole (20 kHz to 2.5 kHz), white hiss to
    −42 dBFS after the dropout gain, and above ½ dropouts of up to 9 dB
    for 20–80 ms, eased a block at a time, ended at once by AGE at ½ or
    under. It runs, and is billed, when stored above 0 or routed
    (`stage_runs`' rule); eased to 0 it stops, a wire just above 0.
  - MODEL and TYPE latch at note-on.
- **The models:**
  - **LOOP:** plays from START, then loops `[Ls, Ls + Ll)`, latching new
    bounds at each wrap, with a linear crossfade (XFADE).
    - The crossfade reads the material before the loop. Where there is
      too little (always, at neutral), it **folds inside the loop**, so
      INIT never hard-wraps.
    - MOTION walks the loop through the window.
  - **REVERSE** (as built in TAPE Task 6; retired by § Machines, its code
    reused for END before START): LOOP in a mirrored frame with the window
    mirrored, so END is read at note-on and START latches at a wrap.
  - **PING-PONG:** turns at the loop's edges, slowing to a stop over 1 ms
    and back, as a reel reverses: a plain reflection is continuous but
    leaves a corner (a click on a steep slope). New bounds latch at a
    turn; a head left outside them that would not be in within 5 ms moves
    inside under a 5 ms crossfade, and a nearer one plays on into the
    loop.
  - **TRANSWAVE:** plays only `Transwave` sources (on others the note-on is
    refused).
    - A transwave is up to 32 single-cycle frames, stored at octave mip
      levels, nominal 256 (by default; `--top 1024` adds 512) down to 16.
      Each level is band-limited to ⌊0.35 N⌋ harmonics (42 at 128) by the
      importer, its frames turned to one phase:
      the PPG and Waldorf approach.
    - Each level is stored oversampled, 2 N from 128 up and 4 N below
      (1 216 samples a frame by default, 2 240 with `--top 1024`), and
      chosen on its nominal step: at `N` samples the Hermite read's own
      images reached −32 dB at level 16 (TAPE Task 7, fix round 1). The
      tables are rounded to 12 bits, not dithered.
    - The 256 default costs only notes below about 188 Hz half their
      harmonics: C1 tops out at 2.9 kHz, not 5.9.
    - Two heads lerp adjacent frames, and the position `p` is ramped per
      sample.
    - At note-on the level is the **largest** whose step is ≤ 1. It changes
      only past the alias limit (a step over 1.43 or under 0.35), a move
      of more than ±6.2 semitones. Level 16 is alias-free up to a 4.3 kHz
      fundamental, just above C8; higher notes fold. Near Nyquist the
      output fades to silence (0.3 to 0.45 cycles a sample); the phase
      never stops.
    - A change crossfades over one block, reading four heads. That is
      billed only when pitch can move more than ±6.2 semitones (STEAL
      GLIDE, or deep PITCH/FINE routes), as MODAL's `PITCH` term is. A
      vibrato costs nothing.
  - **SCRUB:** a finger, slewed by DRAG, drags a head that loops at
    MOTION's bipolar vari-speed (Morphagene's Slide and Vari-Speed). The
    finger's speed is bounded so the head's never passes `inc`'s clamp.
    - The finger follows the block's POSITION (DRAG is its smoothing, not
      the macros' easing), its speed ramped across the block.
    - The loop's crossfade is a smoothstep, not LOOP's line: near MOTION 0
      it crawls, where a line's corners stand out.
    - A stopped tape is silent: it stops under `STILL` and starts over
      twice it; a note-on into a stopped tape is silent, and a mid-note
      stop or start eases over 30 ms, so the DC blocker sees no tick.
  - Every loop is at least 64 frames, and at least `MIN_PASS_SAMPLES ·
    inc` frames (16 output samples at the block's fastest head; 256 frames
    at `inc` 16), or the whole source: a pass or a turn comes at most once
    in 16 samples whatever the pitch. The floor moves once a block and
    latches at a wrap or a turn, under the crossfades. The next pass's
    bounds are worked out once a block.
  - **STRETCH:** a time pointer at MOTION (−1 to +2), and grains read at
    the note's pitch.
    - A splice every D-TIME/2 (SIZE, 10–250 ms) starts a grain under one
      complementary fade, whose length is set when it starts. The next
      splice waits for it to end, so the gains always sum to 1 and a
      D-TIME change never bumps the level.
    - TYPE MONO starts each grain a whole number of the source's stored
      YIN periods from the old grain's head. An unpitched source plays MONO
      as POLY. These are the S950's MONO and POLY types.
    - A grain starts at the time pointer wherever it is, so time always
      moves on; where time wraps the splice's fade carries the output
      across. The fade is a smoothstep, so splices have no corner. A grain
      that reaches the window's end wraps in the render loop (MONO by the
      fewest whole periods a wrap's travel needs, re-reading its last
      cycles for at most one grain's life; POLY by the window) under a
      one-pole lift (5 ms, or an eighth of the wrap's interval if shorter,
      so repeated lifts leave little DC), as PING-PONG's retargeted clamp. Only a grain
      wrapping more than once in 16 samples, a waveform loop, wraps bare.
      The window is never under 64 frames, and no source is shorter (TAPE
      Task 8).
- **Pages:**
  - `SRC · DECK · DRV · FLT · AMP · MOD`, opening on DECK;
  - SRC holds SOURCE, START, END and VOL;
  - the model page holds SIZE plus XFADE, DRAG or TYPE;
  - PIT is under DECK;
  - ignored controls dim from `tape::reads`;
  - SRC and DECK draw the strip: the waveform with each model's loop,
    frames, finger or grains, and the heads the audio publishes once a
    block.
- **SOURCE is turned in place:** the pool's sources, then the card's,
  dimmed, each with its cost and the meter's preview. One new gesture,
  with its hint (ADR 0086): `MIX + PLUS LOADS · 41K`, or `WON'T FIT ·
  NEEDS 41K, 12K FREE`.
- **CPU,** in cycles a sample, in the house manner: instructions × 1.46 ×
  1.1, + 12 a head for `inc` 16's cache misses, + 12 a `vdiv` left in the
  path, rounded up to 10. These are host estimates, with one head at 88
  instructions (measured on `SourceView::read`, TAPE Task 2) and each
  model's loops measured (TAPE Tasks 3 and 6). The budget is checked a
  block at a time, so each model bills the worst a whole block can sit
  in, the per-call work of its shortest pass included: each model in its
  shortest legal loop at `inc` 16 (256 frames) and XFADE ½, LOOP and
  REVERSE about 260, SCRUB about 280, PING-PONG clamping about 289. The
  bench at build step 3 replaces them:

  | | LOOP, either order | PING-PONG | SCRUB | TRANSWAVE | TRANSWAVE, pitch moving > ±6.2 st | STRETCH, either order | ONESHOT, TRON | TAPE on | AGE on |
  |---|---|---|---|---|---|---|---|---|---|
  | Billed | 450 | 490 | 480 | 400 | 770 | 450 (440 until TAPE Task 12b) | 230 (measured, TAPE Task 12b) | +10 | +30 |

  TAPE Task 9 (fix rounds 1 and 2) measured the macros' tests at 0.44
  instructions a sample on every model (PING-PONG 489, TRANSWAVE 398,
  STRETCH 429.7, billed 440 for margin with its bench row a hard gate),
  TAPE's transport at 1.2 (+10, billed only when it runs) and AGE at
  15.9: AGE's +20 (an estimate that left out its loop and its block)
  became +30.

  - **Admission.** Every plain TAPE voice is admitted 8 on rev V, and
    with ORBIT and the master tape but for TAPE and AGE on PING-PONG (7
    with both) and SCRUB (7 with the master tape); 7 or 6 with DRIVE and
    FOLD. On rev Y, TRANSWAVE with TAPE and AGE off (477) keeps 8 by one
    cycle; STRETCH (517) and LOOP and REVERSE (527) with them off, and
    TRANSWAVE with them (517), 7; STRETCH with them (557), LOOP and
    REVERSE with them, SCRUB and PING-PONG 6; with DRIVE and FOLD, 5 or 6.
    A TRANSWAVE whose pitch can move past ±6.2 semitones (887 with TAPE
    and AGE) is admitted 4 on rev Y and 5 on rev V.
  - **Eight voices hold while the benched engine stays under 546 on rev V
    and 400 on rev Y.**
  - **The bench rows are build step 3:** cold-cache worst blocks with
    eight voices on distinct sources at `inc` 16, STRETCH at its shortest
    D-TIME, TRANSWAVE at C7 changing level every block, and `TAPE TINY`:
    each model in its shortest loop at `inc` 16, PING-PONG clamping under
    a POSITION square wave, each held under its model's bill. They are
    flashed before any model past LOOP is built, and a row over its bill
    raises it.
  - `cost_test` gains `tape_bills_each_model`.
  - **TAPE Task 14 split the terms** (amended in place): each model
    bills its own figure above, TAPE's 10 and AGE's 30 each when it runs,
    and TRANSWAVE its level change's 370 more at STEAL GLIDE, when its
    PITCH and FINE routes can move it past 620 cents, or on a re-snap.
    Task 12 had billed every voice a flat 530, TRANSWAVE 810.
- **Import is host only,** in `chimera-import tape` and `just tape`:
  - `hound` reads the WAV;
  - a high-pass, a trim and normalisation to −0.5 dBFS;
  - the root from `--root`, the `smpl` chunk or YIN, and the period from
    YIN;
  - `rubato` resamples at a 0.35 × rate cut-off (24 kHz by default);
  - `--transwave` stretches the input by `rubato`'s sinc to whole-sample
    cycles, turns each to one phase and builds the mip levels with
    `rustfft` (nominal top 256, or 512 with `--top 1024`), rounded, not
    dithered;
  - TPDF dither, then `pack12` and `write_source`.

  The firmware links no importer, dither or resampler.
- **The USB `put` extension is a dependency.** `put` as merged (ADR 0092,
  private #361) takes project files only. Sources come with ADR 0094, built as the
  TAPE plan's Task 18:
  - a `/CHIMERA/TAPES/XXXXXXXX.SRC` path class;
  - a streaming `SourceCheck` (the CRC must equal the stem);
  - `write_source`'s rules: `OK PRESENT` for a sealed, verified file; a
    torn file replaced; `ERR put: damaged` for a sealed, failing one;
    sealing only after verifying;
  - 1 MiB at most, sent in 256 KiB chunks, each with its own CRC and 30 s
    deadline; a failure deletes the unsealed file, and a re-run retries.
    Resume is TRON's.
- **The factory set:** about 24 sources and four transwaves, about 1 MB.
  - It is frozen as **versioned release assets** (`tapes-v1`): the `.SRC`
    files, a manifest with pinned CRCs, and the CC0 originals with their
    licences.
  - A host render change never renames a source.
  - The rate is chosen per source.
  - The audio follows private #282's dataset rule. None is committed.
  - **Owner ruling (2026-10-05):** `tapes-v1` is openly licensed
    recordings plus Chimera's renders. The owner's own recordings come
    later as new sealed `.SRC` files and new factory Sounds in a later
    versioned release, with no format change.

### Machines (amended 2026-10-05, owner; private #369)
The owner: "you don't want it to be so blank where you don't understand
where things are… modes that have different parameters that nudge you into
a certain direction."

- **The models become Digitakt-style machines.** Each shows its own labels
  for the shared params (POSITION, MOTION, SIZE, XFADE, DRAG, TYPE) and
  dims what it ignores, from one table (`tape_engine::machine`), with its
  own defaults, which the UI writes when MODEL changes and never on load.
  The neutral stays LOOP's. The lineup, in MODEL's order: **ONESHOT, LOOP,
  TRON, STRETCH, TRANSWAVE, SCRUB, PING-PONG.**
- **Reverse is END before START,** replacing REVERSE:
  - direction is the sign of END − START (equal is forward), and the
    window the sorted pair;
  - the minimum window holds on both sides, widening toward END's side;
  - a flip lands at the next wrap (LOOP) or splice (STRETCH), the outgoing
    head finishing its pass in the old direction under the crossfade; at
    XFADE 0 it takes the clamp's 5 ms fade, so a flip never clicks;
  - it applies to ONESHOT, LOOP, TRON and STRETCH. PING-PONG, SCRUB and
    TRANSWAVE take the sorted window; SCRUB keeps MOTION's sign;
  - REVERSE's code is LOOP mirrored, so it is reused. Disk code 1 stays
    loadable: a translation maps it to LOOP with START and END swapped
    (pre-alpha: old patches load safely; this one happens to sound the
    same, bit for bit).
- **ONESHOT** (code 7) plays START→END once and **ignores note-off**: the
  voice keeps its gate while the engine sustains, and ends at END under a
  1 ms ramp. **SLICE** (OFF, NOTE, 1–16) plays one of 16 equal slices of
  the window, exact in frames; under NOTE the key picks the slice (C4 is
  slice 1) and doesn't transpose. PCM drums such as a 909 come from this.
- **TRON** (code 6, the code held for it) is the Mellotron: it plays from
  START toward END while the key is held and never loops.
  - **The tape runs out** after SIZE's length, 0.25–8 s (8 by default),
    of **sound at every pitch**, as each key of an M400 has its own strip
    (owner, 2026-10-05). The head's travel scales with the pitch ratio, so
    a note above ROOT reads more of the source and END may end it first.
  - Note-off fades the tape through a one-pole of DRAG's law, labelled
    FADE (10–500 ms, 32 ms by default).
  - In this core it plays `Plain` sources held whole, so an 8 s tape fits
    the arena only at 8 or 12 kHz. **The owner accepts low-rate RAM TRON
    (8–12 kHz) until the streamed TRON exists** (2026-10-05). Per-key zone
    sets and streaming are the
    same machine, later, under the streamed TRON's ADR; until then a
    `ZoneSet` on TRON is refused.
- **Bills** (the house rule): ONESHOT and TRON 230 each (TAPE Task 12b's
  count: one head, 200 far from the end, 230 where a whole block sits in
  the end's ramp, a short slice retriggered); LOOP stays at 450 in either
  order. STRETCH is re-billed 450 (was 440): one loop plays either way,
  a reversed grain's step negated, 8 instructions a sample over the
  forward loop alone; four const-generic loops held 440 but cost 4.7 KB
  of flash the bench builds don't have.
  `MIN_PASS_SAMPLES` doesn't bind a one-shot (one event a note); the
  window keeps `MIN_LOOP_FRAMES`; a span under 16 samples' travel ends in
  its first block, judged per block as STRETCH's `tiny`.
- **From CHOMPI** (Chompi Club's tape and TEMPO firmware, MIT): **ideas
  only, no code ported or translated.** Taken, each built from its idea
  alone:
  1. a **MUSICAL** step on PIT's PITCH (SNAP, on the shared PIT page, so
     every engine, owner 2026-10-05): fifth,
     fourth, fifth, fourth, so two clicks are an octave;
  2. SCRUB's **jog**: the FINGER's encoder speed over a 1/8 s window moves
     POSITION, gliding to a stop through DRAG's one-pole, a tape stop;
  3. **WOW WARBLE**, a second flutter flavour beside the capstan: a random
     target glided to, redrawn at random, once a block. It replaces the
     transport's call, never adds to it, so it is cheaper than the capstan
     and fits TAPE's +10: adopted;
  4. ONESHOT's sustain-off, and TEMPO's 16 equal slices of the window;
  5. **per-source memory**: each source the pool holds remembers a Part's
     START, END, PITCH and FINE, in RAM only (TAPE Task 17); persisting it
     is a later decision.

  Not taken: CHOMPI refusing END before START (ours reverses), its linear
  interpolation, and its double-size files.

## Alternatives considered
- **Rename the master stage to `MasterTape`** (the second draft). It
  touches 54 uses on three unmerged branches for no change on disk.
- **Name the engine `Reel`** (the first draft). The user-facing name and
  the code would disagree.
- **Linear interpolation.** It is 1–2 dB more droop and 6–13 dB more
  imaging below 0.2 fs, to save about 20 instructions a head.
- **A 0.45 × rate cut-off.** At 0.45 fs, either kernel's image is within
  4 dB of the signal.
- **TRANSWAVE without mip levels.** The cycle step escapes both the import
  cut-off and `inc`'s clamp, so high notes alias hard.
- **TRANSWAVE levels blended every sample (trilinear).** Four heads always,
  where a block's crossfade on a level change needs them only when pitch
  moves.
- **WSOLA STRETCH, its search spread across the blocks before each splice.**
  About +35 cycles a voice, always. It matches period-locking on pitched
  sources, and only smooths POLY, whose metal is the point. It is kept as a
  costed follow-up TYPE.
- **An offline STRETCH writing a new source, as the S950 does.** It can't
  be played or modulated live, and it spends pool bytes.
- **The root in the CRC** (the first draft). Fixing a root would have
  duplicated the source.
- **One `SourceRef` per TRON zone.** 72 sources for six instruments, past
  `MAX_SOURCES` and the `u32` mask.
- **100 ms TRON heads** (ADR 0087's count). 43 200 B an instrument; six
  wouldn't fit beside NEW. A head only has to outlast the first refill.
- **Root and period read from the file.** A re-labelled copy on another
  card would retune a project.
- **A TRANSWAVE top level of 1 024 by default.** It nearly doubles every
  transwave (40 % of the meter for 16 frames, against 25 %) for brightness
  below 188 Hz.
- **TRANSWAVE levels stored at their nominal length.** 17 % fewer bytes,
  but the Hermite read's images fold to −32 dB at level 16; the
  alternatives, a longer kernel or fewer harmonics a level, cost cycles
  or brightness.
- **SPACE off the home page, with SIZE on it** (the first draft). private #279
  rules four macros, and MODAL's RES pattern fits them.
- **Stereo sources.** They double every cost on the meter.
- **Import on the device.** The WAV parser, resampler, FFT and dither cost
  flash. The host has them for free.
- **Keep REVERSE as a model** (the first lineup). It duplicates LOOP's
  controls under another name, and a reversed STRETCH or one-shot would
  each want their own. Order is one rule for all four.
- **TRON's tape counted in source travel,** a note above ROOT running out
  sooner, as one varispeeded tape does. Rejected by the owner: every key
  gets its 8 s, as on an M400, and per-key zones will keep that rule.
- **A blank canvas:** every param on every model with generic labels. The
  owner's ruling above.
- **Warble left for later.** It costs less than the capstan it replaces, so
  only a cell and a disk code argued against it.

## Consequences
- A third engine at about 10 KB of flash (leaving about 87 KB) and about
  4 KB of AXI (the params block's snapshot copies alone measure 2 976 B).
  **D2: 384 B** (measured) for the voices' `played` snapshots. The engine
  state itself fits the existing slot.
- Six one-second 24 kHz sources don't fit beside NEW. At 16 kHz, or at
  0.7 s each, they do. A 16-frame transwave costs 22 % of the meter, and six
  TRON instruments an estimated 75 %.
- The voice guarantees are host estimates until build step 3's bench. If
  the bench comes in higher, the counts are restated.
- MONO is smooth only on pitched sources. POLY keeps the S950's tremolo
  and metal.
- Machines: two params on TAPE's block (SLICE 13, WOW 14) and one on PIT
  (SNAP 4, every engine), all appended; disk code 1 retired with a
  translation; a label table that the pages, dimming, matrix and
  `tape_engine::reads` all read; 512 B of AXI for the per-source memory.
- An on-device RESAMPLE needs a source's CRC before it opens the file, so
  it renders twice, or the FAT layer gains a rename.
- The private #337 plan's on-device importer (Task 9's `quantise_tpdf`, and the
  importer in its flash table) moves to the host.
- Tests:
  - Hermite's measured response;
  - reads stay in the row (proptest);
  - pitch within 0.1 cent;
  - TRANSWAVE alias-free from C1 to C8: everything off the note's
    harmonics, folds and the read's images alike, under −60 dB at every
    level and worst-case step and in each level change's block; its level
    the largest with step ≤ 1, and vibrato billing no level heads;
  - tuning lives in the Sound;
  - STRETCH keeps pitch, scales time, and its fades are complementary;
  - INIT never hard-wraps;
  - PING-PONG clamps with a fade;
  - a missing source is refused before allocation;
  - a zone set is one source;
  - click-free sweeps, goldens, the cost row, the bench rows and importer
    fuzzing.

## Sources
- Spec: `docs/superpowers/specs/2026-10-04-tape-core-design.md`.
- Issues: private #279 (TAPE), private #282 (dataset rule), private #337 (pool; plan at
  `sound-pool-budget` 4b7ac2c1), private #317, private #214, private #215, private #267.
- ADRs: 0011, 0013, 0040, 0042, 0045, 0051, 0053, 0055, 0056, 0060, 0063,
  0065, 0066, 0070, 0086, 0087, 0088, 0090, 0091, 0092.
- Code: `chimera-core/src/dsp/engines.rs`, `dsp/voice.rs`, `dsp/delay.rs`
  (`Transport`), `dsp/tape/` (the master stage), `params.rs`, `addr.rs`, `hw.rs`,
  `storage/codes.rs`, `ui/block_registry.rs`, `ui/mod_grid.rs`,
  `project/codec.rs`, `project/parts.rs`; `chimera-core/tests/cost_test.rs`.
- Akai S950 Operator's Manual, p. 32 (TIMESTRETCH: D-TIME, AUTO-D, MONO and
  POLY).
- E-mu SP-1200 (12-bit, 26.04 kHz, uninterpolated pitch).
- Elektron Digitakt II manual; Octatrack manual OS 1.25.
- Polyend Tracker manual v1.5.
- PPG Wave and Waldorf Microwave wavetables.
- Make Noise Morphagene manual.
- O. Niemitalo, "Polynomial Interpolators for High-Quality Resampling of
  Oversampled Audio", 2001.
- W. Verhelst and M. Roelands, WSOLA, ICASSP 1993.
- Private issue #369 (END before START; the machines ruling).
- Elektron Digitakt II (machines, as the owner cites them; § Playback
  modes) and Octatrack manual OS 1.25, § Machines.
- Mellotron M400 (Streetly Electronics): about 8 s of tape a key, the
  pressure pad.
- CHOMPI (Chompi Club), tape and TEMPO firmware, MIT licence: ideas only,
  no code (`DSPEngine.h` varispeed steps, `Sampler.h` jog, `Warble.h`,
  `SampleReader.h` sustain, TEMPO `SliceEngine.h`).
- `hound`, `rubato`, `rustfft` (MIT/Apache-2.0): host only.
