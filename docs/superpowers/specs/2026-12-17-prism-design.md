<!-- SPDX-License-Identifier: GPL-3.0-or-later -->
<!-- Copyright (C) 2026 Joe Giralt -->

# PRISM: a four-tone layered engine

Issue: https://github.com/joegiralt/chimera/issues/76. Release: 0.5.
Decided with the owner on 2026-12-10 and 2026-12-17.

## Intent

PRISM gives Chimera the layered tones of the early-90s digital synths of the Roland JD-800: glassy, bright, stacked. No Chimera engine makes it today. A PRISM Sound stacks up to four cheap **tones**, layered or split across the keyboard, so a sound is built the way it was on those synths: a struck attack over a swelling loop, a breath over a vowel.

The first three sounds it must make, and the measure of success (owner's choice):

| Sound | Built from |
|---|---|
| Glassy bell pad | a bell attack tone that rings out over about 1 s, over two detuned pad loops that swell in under a slowly opening filter; chorus and reverb |
| Brass stab | two detuned saw loops, each with a fast filter envelope and a small upward pitch blip; velocity to the filter |
| Breathy choir | vowel loops (aah, ooh) with slow vibrato, plus a noise tone through a band-pass filter with a soft attack |

## Goals

- The three sounds above, judged by the owner's ear.
- Cheap tones: about 130–180 cycles a tone a sample, so a 4-tone Sound plays about 8–10 notes on rev V.
- A UI that shows what each tone does to the sound (see UI).
- Flash for code only: no sample data in flash.

## Non-goals

- Emulating the JD-800 or any Roland sound; importing JD patches.
- PRISM's own effects (JD-800 group A/B). PRISM uses Chimera's chain and send FX.
- Multisamples from the card. They come later, through TAPE's machinery.
- More than 12 notes. The voice pool stays 12.

## Anti-goals

- Ported code, ROM-derived or sampled-ROM waves. Clean room only: every shipped wave is generated or rendered by Chimera, or recorded by the owner.
- Attack data in flash. Flash (bank 2: about 292 KB free with ORBIT) is kept for features.
- A tone that costs a TAPE player (345–520 cycles).
- Steppy filters: every cutoff and level glides (owner rule).

## Constraints (measured, from the code)

| What | Value | Source |
|---|---|---|
| Bank 1 free, shipping (ORBIT) build | 6,200 B | `tools/bank1-budget.txt` (911,304 of 917,504) |
| Bank 1 rule | frozen: only door stubs, param specs and codes; growth needs the owner's OK | ADR 0198 |
| Bank 2 free, ORBIT | about 292 KB | `tools/bank2-budget.txt` (754,720 of 1,046,464) |
| Voice pool | 12 voices; the heaviest Sound must still allow 4 | `hw.rs:15`, `hw.rs:32`, ADR 0341 |
| Engine state per voice | the `EngineSlot` is about 4.3 KB; a bigger PRISM grows all 12 voices | `memory_budget_test.rs:66` |
| Audio budget | 8,000 cycles a sample on rev V, 6,666 on rev Y | `hw.rs:45`, ADR 0343 |
| Sound record | at most 3,008 B, blocks of at most 32 params at 5 B each | `storage/sound.rs:44`, `block_codec.rs:20-23` |
| MIDI map | at most 90 rows per engine | `midi_map/ctl.rs:34`, ADR 0266 |
| Sample memory | 160 KiB arena shared by Sounds and TAPE sources | `project/arena.rs:15` |

## Approaches considered

1. **A lean tone of its own, in bank 2 (chosen).** A new 6th engine. Each tone: a wave read (ALGO's linear interpolation and mips), a 2-pole CLEAN SVF, block-rate envelopes, 2 LFOs. Reads ALGO's wave tables and shares its read code. Bank 1 gains only the door stub, params and codes.
2. **Tones as ALGO operators with no FM.** Less new code, but tied to ALGO's six-operator layout; an operator already costs 78 cycles with its FM before any filter; attacks still need their own reader.
3. **Tones as TAPE players.** ONESHOT 345, LOOP 520 cycles a tone: 3–4 four-tone notes. Rejected.

Attacks, separately:

1. **Generated from recipes (chosen for factory attacks).** An attack is a recipe of about 30 B (partials with ratios, levels and decays; a noise burst with its filter and decay), played live as the note sounds (owner, 2026-12-22; first chosen as rendered into RAM at load, which had no room). Flash: the player plus the recipes, a few KB. Works with no card.
2. **From the card (later, for recordings).** Loaded into the 160 KiB arena as TAPE sources are.
3. **In flash.** About 5 KB per 100 ms attack, about 30 would fit. Rejected by the owner: flash is for features.

## Decisions

### Sound and tones
- A Sound has up to four tones, A–D. Each tone: key range (low, high), level, pan, on/off.
- A tone has one wave. An attack is a tone of its own, as on the JD-800: a bell is tone A over pad tones B and C (owner, 2026-12-17).
- Each tone: wave; pitch (coarse, fine, key follow, random); a 3-stage pitch envelope; a 2-pole SVF (LP, BP, HP) with its own envelope and key follow; an amp envelope with key bias and velocity; velocity to the filter; 2 LFOs (TRI, SAW, SQR, S&H, RND; delay, fade, key trigger), each with its own depth to pitch, filter and amp, as the JD-800 tone has (Claude's call).
- The voice mixes its tones, then runs Chimera's chain: FLT (the Sound's filter type), fold/fuzz, AMP/LPG, MOD, the sends.

### Voices are counted in tones
- Owner, 2026-12-17: polyphony is counted per tone, like the JD-800, within the 12-note pool. A note takes as many tones as sound at its key; a tone that is off or outside the note's key range takes none.
- A one-shot attack tone hands its tone back once it has played out, so a held chord keeps only its loop tones.
- The tone pool is the cycle bill counted in tones, not a new hard cap: the voice allocator and its cross-Part stealing stay as they are, and a PRISM note bills its sounding tones (Claude's call, so the allocator in bank 1 does not change).
- The voices readout on a PRISM Part shows tones: `24 OF 36 TONES`. The size of the tone pool is not decided: it follows from the measured cost per tone (see Builder).
- When the pool runs out, the oldest **whole note** is taken back (all its tones), released notes before held ones (owner, 2026-12-17). Never single tones.

### Waves
- One library, about 60 waves, in families: BASIC (SAW, SQR, P25, P12, TRI…), ALGO (W1–W8, TSAW, RSQR, SSAW), VOX (vowel loops), BELL, KEYS, PLUCK, HIT (one-shot attacks), NOISE.
- Loops: ALGO's 16 single cycles, read where they are (DTCM), plus loops made from recipes (harmonic sets, vowels). A recipe loop is built at note-on for the note's own sounding pitch into the tone's period buffer in the voice, so its formants stay put and no partial passes 20 kHz (the host prototype found that a period built for another pitch moves its formants and can alias). Nothing is cached or reserved (owner, 2026-12-22).
- ALGO is not changed: it keeps its 16 waves and does not get PRISM's new ones. Sharing back is its own ticket, if bank 1 ever has room (owner, 2026-12-17).
- Vowels: recipes tuned by ear against ALGO's formant operators, rendered into the cache like any new loop.
- Factory attacks: played live from their recipes (partials and a filtered noise burst, synthesized as the note plays), each a short one-shot of at most 150 ms. A long ring is built the JD-800 way: a short strike tone plus a looping wave on a fading amp envelope, so the glassy bell pad uses two tones for its bell (owner, 2026-12-17).
- No attack audio is stored: no sample data in flash and no reserved RAM (owner, 2026-12-22; the 48 KB reservation decided on 2026-12-17 had no room: ADR 0341 leaves the ORBIT build 2,400 B of AXI above its margin, SRAM4 holds the stream rings). The first set is what the sounds need: GLASS, TINE, CHIFF, WOOD; recipes are tuned by ear.
- Owner recordings: from the card, later.

### UI (owner picks from the mockups, 2026-12-17)
- Chain bar: `TONES · FLT · AMP · MOD`. TONES' sub-pages: `HOME · WAVE · PITCH · FILTER · AMP · LFO`, in Chimera's usual page frame (header, focus value, picture, six cells, chain bar, sub-page tabs).
- **HOME, "in time":** the four amp envelopes drawn over each other in the tone colours (A teal, B amber, C rose, D violet), the selected tone filled, an off tone not drawn. It shows when each tone sounds: the bell strikes and dies while the pads swell. Cells: TONE, WAVE, LEVEL, LOW, HIGH, PAN.
- **Selecting a tone:** MIX + −/+ steps A, B, C, D, **ALL**, on every tone page.
- **ALL:** on any tone page, each knob shifts that setting on every tone that is on, keeping their differences (the JD-800's palette). Each cell shows the four tone values as small coloured bars. A setting that can't be shifted together (WAVE, MODE) reads `—`. The first tone to reach an end stops them all, a cell reads the steps moved since ALL was entered on its page, and the bars sit in the cell's foot (Claude's call, 2026-12-24; ADR 0417).
- **WAVE page:** a FAMILY knob and a WAVE knob. The picture shows the wave: one cycle for a loop, the decay for a one-shot, which is tagged `ONE-SHOT · GIVES ITS TONE BACK WHEN DONE`.
- **Copying a tone:** a MIX hold, with its focus-band hint (Claude's call, as DRUM copies a pad). Built as a carry: hold MIX + −/+ for 500 ms, step to the target, let go of MIX to copy (owner's pick, 2026-12-24).
- Every MIX combo or hold shows its hint when its cell is touched.

### MIDI map and storage
- The map (≤ 90 rows) carries the ten most-played settings of each tone (40 rows) plus whole-Sound rows; everything else through NRPN (Claude's call).
- Storage: per-tone blocks, as ALGO stores operators (`BlockRef::AlgoOp`); a block holds at most 32 params, so a tone may take two (Claude's call). NRPN addresses are frozen once shipped (ADR 0216).
- The mod matrix reaches whole-Sound targets and ALL (every tone together), not single tones (Claude's call: fewer destination codes in bank 1). The matrix's ALL is deferred to chimera#137 (owner, 2026-12-24).

### Build order
1. **Throwaway host prototype** (chimera-utils, no firmware code): the three sounds rendered as short phrases from the lean tone, generated attacks and ALGO's waves, into a Listening Room artifact for the owner's ear. Go/no-go there.
2. Then firmware, with the measurements below first.

## Left to the builder

- The tone's exact cycle cost, measured on the unit, and from it the tone pool size and the per-tone bill (as DRUM bills per hit, ADR 0274).
- The attack recipe format and generator, within a few KB of bank 2.
- Whether PRISM's per-voice state fits the 4.3 KB `EngineSlot`; if not, stop and ask.
- The bank-1 bytes PRISM needs (stub, params, codes), against 6.2 KB free; the owner approves the growth.
- Which ten settings per tone go on the map.
- ADRs: tone counting and whole-note stealing; generated attacks and no attack data in flash; the ALL edit.

## Mockups

Paths: `hw.rs` and `project/arena.rs` are in chimera-engine, `memory_budget_test.rs` in chimera-core/tests.

`.superpowers/brainstorm/` (not committed): prism-overview, prism-palette, prism-wave.
