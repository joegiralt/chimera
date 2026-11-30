# 0350. TAPE's SOURCE offers what the machine can play

- **Status:** Proposed
- **Deciders:** owner (private #709's rules, private #1082), firmware
- **Amends:** [0093](0093-tape-plays-12-bit-card-sources-through-six-ram-models.md) (SOURCE turns through every pool and card source)

## Context
SOURCE turned through every source in the pool and every file on the card, whatever MODEL was. WAVE plays wave tables only, SCRUB, STRETCH, WAVE and WALK's PING and REVERSE need their source in RAM, and TRON plays no zone set, so most stops could be silent, each saying why only once reached. The card's listing gives a file's stem and size; its shape is in its head, 4 KB read when SOURCE comes onto the row.

## Decision
- **A pool source** is a stop only if a note on the Part's machine would play it (`SourceState::of`: not `NotWaveTable`, `ZonesOnTron` or `NeedsRam`).
- **A card file** is a stop unless its shape, once its head is read, can't play (WAVE: a wave table; TRON: no zone set), or it is bigger than the empty arena on a machine that needs it in RAM. One that would fit if the pool had room stays a stop: its `WON'T FIT` words say what to free.
- **A file read and found unplayable is passed over** the way SOURCE was turned, a head a UI pass under BUSY. A detent is a row that plays: a fast turn counts those, on WAVE and TRON reading each unread file it meets (any file may play on the rest, so there only the one it lands on is read), and ends on the last one if the list runs out first. With none, SOURCE is back where it was: the card row it left, or off the card. Turned again meanwhile it still comes back there; MIX + PLUS loads nothing under BUSY (`CARD BUSY`).
- **A damaged streamed source** is a stop on a machine that streams it, where it plays and drops out, and none on one that needs it in RAM, where `NeedsRam` is now read before `Damaged`.
- **Where SOURCE stands is always a stop.** A MODEL or DIRECTION turned under it changes no source: the cell and the band say why it can't play, as before (0186, 0308).

## Alternatives considered
- **Dim what can't play, as MODEL does (0151):** SOURCE can hold 96 rows; a player looking for the one wave table would turn through them all. Elektron's machines list only the slots they can use.
- **Read every head when the card is listed:** up to 64 reads before the first detent shows, for the rows most turns never reach.
- **Hide files that don't fit the free room:** the list would change with the pool, and nothing would say why a file went.
- **Load a playable source on a MODEL change** (private #1082's second part): it writes the Sound and needs the factory wave tables on the card; not a fix to the list.

## Consequences
- The first turn over a card with many plain files on WAVE reads each head in turn (16 are kept), BUSY over it.
- Flash, with the 0.4.1 UI bugs beside it (private #401, private #456, private #631, private #803, private #945, private #1078) and before ADR 0351: bank 2 +1,472, +1,408 and +1,504 B on default, ORBIT and bank2-gate, nearly all in `ui::notes`' S4 group (ORBIT's S0-S3 keeps 960 B free, from 1,120); bank 1 -48, +56 and -40 B.
- The rule sits in bank 2 (`ui::notes::silent`), the turn's in `source_cell::card`; with bank 2 closed SOURCE doesn't turn, as before.

## Sources
- private #709, private #1082; ADR 0093, 0151, 0186, 0308.
- `chimera-core/src/ui/{notes/silent,source_cell/card}.rs`, `chimera-core/tests/tape_source_cell_test/offered.rs`.
