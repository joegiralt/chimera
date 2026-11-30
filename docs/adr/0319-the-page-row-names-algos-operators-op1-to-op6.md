# 0319. The page row names ALGO's operators OP1 to OP6

- **Status:** Accepted (2026-11-22)
- **Deciders:** owner (playing 0.4 on the unit), Claude (`play-04` batch)

## Context
Paging through ALGO's operator pages, the row under the map read
`OPERATOR 1` … `OPERATOR 6` (`dungeon_map::ROW_WORDS`, ADR 0145's full
words). At ten letters a tab, the row has room for fewer neighbours, and
everyone who has played an FM synth reads `OP1`.

## Decision
- The row's word for `ALGO_OP_PAGES[i]` is `OP{i+1}`: `ROW_WORDS` only.
- An exception to the full-word rule (ADR 0145, owner's full-word labels),
  not a change to it: full words stay the default everywhere else.
- The page header keeps the operator in full (`PART 1 · SOUND · OPERATOR 1`,
  `BlockDef::name`), as does the mod grid's readout and the NRPN guide
  (`mod_grid::block_name`, whose `OPERATOR n` is `docs/guide/NRPN.json`'s
  `block`).
- Nothing on the wire or on disk changes: `ed describe` and saved Sounds
  name pages by id, not by these words.

## Alternatives considered
- `OP 1` with a space: wider for nothing; the map's other short tabs
  (`ENV1`, `LFO1`, `OSC1`) run the number on.
- Shortening the header too: the owner kept the title in full; it has the
  width.

## Consequences
- Screens with the operator pages on the row re-recorded: `row_osc_last`,
  `row_osc_ops`.
- Bank 1 the same size, measured: default 896,904 B and ORBIT 912,160 B
  before and after.

## Sources
- Owner, 2026-11-22, playing 0.4 on the unit.
- ADR 0145 (the row and `ROW_WORDS`).
