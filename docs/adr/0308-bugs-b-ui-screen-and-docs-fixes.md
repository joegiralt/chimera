# 0308. Fix the 0.4 UI, screen and docs bugs as recorded here

- **Status:** Accepted (2026-11-21)
- **Deciders:** owner (every known bug ships fixed in 0.4), Claude (the batch)

## Context
The owner's rule for 0.4: every known bug ships fixed. Batch B took the
open `bug` issues on the UI, the screen and the docs. Most were small and
fixed in place; a few needed a choice that later work should not undo
without a reason, and the batch's bank-2 code moved its budget lines.

## Decision
- **The header and map key on the Part's chain (private #1068).** `loc_tag`'s
  place for a Part's pages is `64 + 8 × PartChain + n`, so a program change
  that swaps the engine under a page that stays put redraws the strip and
  the tabs on the frame the body does. FRM's own map key folds into it.
- **HOLD under 0.1 ms reads three places (private #159).** `0.001 ms` and up, never
  `0.0 ms`; any time law whose value is above 0 and under 0.095 ms does the
  same. No µ: the fonts are ASCII.
- **A fragmented source reads `FRAGMENTED · SILENT`, its cell `FRAG`
  (private #643).** True, inside the band, and no copy promised: `put` will not
  replace a sealed file (ADR 0106).
- **A browser row's cost stops 3 px clear of the widest tag (private #640).**
  `COST_RIGHT = TAG_RIGHT − TAG_ROOM − 3`; the name's gap to the cost or tag
  is 4 px (was 6), so the names keep their room.
- **MST's `OUT` sits 3 px lower (private #1066)**, clear of KEY's hint by three rows.
- **ENV A's stage bars show the routes they prime (private #149).** ATTACK, DECAY,
  RELEASE and HOLD move by the slot's TIME sum as `ACoefs` takes it,
  `v − 5·Σ/oct` of each law's octaves (Σ clamped to ±1); SUS by the LEVEL
  route's peak, `v × clamp(Σ, 0, 1)`. Bank 2's (`ui::notes`, `Ask::Stage`);
  closed, the bars stay as they were.
- **A glyph's params off its page ease (private #284, private #365).** Each gets a lane: a
  param and its value, eased at `KNOB_SPEED`, kept while the last draw
  asked for it, at most `TAPE_GLYPH_PARAMS.len() + 1`. The lanes and their
  pass are bank 2's (`notes::Lanes`, `Ask::Ease` and `Ask::Lane`); bank 1
  keeps two door calls and `eased_set` out of line for every size. Closed,
  the glyph reads the stored values, as before. The still glyphs' region
  keys and the composites' per-frame redraw then follow the lane.
- **The reverb's TAIL takes SYNC and the reverb's clock (private #366)**: the
  lengths the reverb plays, at its tempo and fold.
- **Under LOOPFM, WAVE's glyph is `Gauge::VaLoop` (private #667)**: the oscillator's
  `lbfm` at `target_b0(BLEND, WAVE)` (`LoopB0`, −0.95..=0), as the engine
  plays it; SHAPE, which LOOPFM ignores, leaves it. WAVE's glyph and
  BLEND's crossfader read MODE as stored, never eased: a choice never
  rolls through the modes between.
- **Tap and hold (private #289).** In a frame stalled past `HOLD_MS` across a
  release and a re-press, the release's tap wins and the new press's hold
  fires the frame after. A key pressed while MIX was down, MIX let go
  after it inside the same frame (`chorded`, MIX pressed in that frame or
  held from before), is muted, as a held MIX mutes it. Accepted, not fixed:
  a MIX double tap inside one stalled frame reads as its last press alone
  (the latch keeps one edge of each kind), so a key pressed during the
  first tap is not muted; a stall that long is itself the fault.
- **WAVE on a source it can't play (private #709, owner 2026-11-22):**
  `SourceState::NotWaveTable`; the band reads `NEEDS A WAVE TABLE` (178 px), the hint's place `TURN SOURCE TO A
  WAVE TABLE`; the owner's `NEEDS A WAVE TABLE · TURN SOURCE` is 312 px.
  The SOURCE list by machine and a playable source on a MODEL change are
  0.5.0's enhancement.
- **PART's LIVE SNAP row is ORBIT's alone (private #323).** Without ORBIT no
  harmony reaches `live_note`, so the row did nothing. What the page should
  draw is an enhancement, filed apart.
- **Budgets.** Measured on the batch merged onto 0.4 after private #1070 (whose
  own lines were its measures), every line set to its measure. Bank 1:
  orbit −56 B, default −632 B, bank2-gate −648 B, bench-orbit −112 B (the
  composites' `eased_set` out of line for every size outweighs the new
  door calls). Bank 2: orbit +704 B, default and bank2-gate +768 B, the
  stage bars and the lanes in `ui::notes`. private #709's words ride
  `band_note`'s door (SOURCE asks with no address), so they live in
  bank 2.

## Alternatives considered
- private #1068: forcing a full redraw on every program change; the key is cheaper
  and covers any other path that swaps a chain.
- private #159: µs (`1 us`): no µ glyph, and `us` reads oddly beside `ms`.
- private #643: a fix in the words (`COPY IT AGAIN`) is false
  on the internal card; `FRAGMENTED · WON'T STREAM` and `· NO STREAM` are
  wider than the band.
- private #640: moving the cost 4 px left alone clipped GLASS PLUCK's K.
- private #284: lanes in `Renderer` in bank 1 cost 2 KB there (inlined in every
  composite and the layout shift of a bigger `UiState`); a static of lanes
  in bank 2 races between host tests.
- private #289: returning two presses a frame; the hold a frame later costs
  33 ms once in a stall that is itself the bug.

## Consequences
- Every change above is pinned by a test that failed before it.
- Goldens moved: env_a, row_mod (private #159); every browser and library list
  (private #640); mixer_master, mixer_master_key (private #1066);
  mixer_fx_reverb_gate_sync (private #366); docs/screens re-recorded whole (private #454,
  private #525).

## Sources
- Private issues #1068, private #1066, private #149, private #159, private #284, private #365, private #366, private #640, private #643, private #667,
  private #289, private #323, private #454, private #525.
- ADR 0106 (sealed sources), 0129 (VA glyphs), 0162 (LOOPFM), 0198 and
  0272 (budgets), 0289 (inlined helpers bank 2 calls).
