<!-- Copyright (C) 2026 Joe Giralt -->
<!-- SPDX-License-Identifier: GPL-3.0-or-later -->

# 0389. A push lands where a fresh Sound is

- **Status:** Proposed (2026-12-11)
- **Deciders:** coordinator (chimera#62: every cell's push default is a fresh Sound's, no special cases), firmware (the replay)
- **Applies to:** `chimera-core/src/ui/feel/fresh.rs`, `UiState::push_default` (`chimera-core/src/ui/passes.rs`), `bank2::feel::fresh`, `ed set <addr> default` (`chimera-core/src/console/ed/edits.rs`); every cell a Sound or a pad holds, on every engine

## Context
ADR 0140 says a push alone sets a cell to "its default" without saying which. `push_default` took the param's spec default (`ParamAddr::spec`), a pad knob its machine's. The specs' defaults are not what a new Sound holds (ADR 0337 counted 143 params across the engines), and a spec can't see the Part's choices. chimera#62: filter MODE took CLEAN's index whatever the TYPE (LADDER landed on BP2, DIRTY on HP2, SEM's OUTPUT on BP); its follow-up found OP1 LEVEL at 0 against INIT's 99, FREQ 1 kHz against 20 kHz, ENV 3 TYPE A against B, LFO 1 DEPTH 127 against 0, VA's STABILITY, OSC 2 FINE and TYPE off INIT's, and FX PLACE PRE where FOLD puts it POST.

## Decision
1. A push's value MUST be what a fresh Sound holds at the cell under the Part's choices (`feel::fresh::default_at`): INIT on the Part's engine (`Sound::init`) and the selected pad's INIT (`Kit::default_pad`), with every stored choice (`ParamKind::Enum`, `stored`) of the Part, but the pushed cell, written into it as a turn writes it: `Block::set`, then WALK's `machine_edit_in` and its ENV 1 writes. TAPE's engine goes first, so a MODEL's ENV 1 writes come before ENV 1's own choices.
2. A choice is context, a value is not. So MODE is the TYPE's (`kind_change`), PLACE the FX's, a machine's knobs and ENV 1 its MODEL's, an operator's formant cells its WAVE's, FORM its MODE's, with no rule of its own for any of them.
3. A live view (`ParamSpec::stored` false: ENV's FORM) is the pushed cell together with the stored slots writing it moves; those are not replayed.
4. Cells a fresh Sound doesn't hold (the mix, the shared FX, SETTINGS, ORBIT, the kit's own) MUST keep their spec's default. A route cell's push stays 0 (ADR 0140).
5. The work is bank 2's (`ui::feel`, through `UiDoor::feel`'s `Ask::Fresh`); bank 1 keeps the call and, closed, the spec's default.
6. The editor's double-click MUST be the same answer: `ed set <addr> default` queues the set and the UI pass reads `default_in` on the Part it lands on, a pad cell's with that pad selected, so a TYPE queued before it counts; a cell with no default it could store (a choice whose fresh value is no option) is refused `NO DEFAULT`, never set to 0; a build without `push-encoders` (the benches) has no push and sets the spec's default. `ed describe`'s default stays INIT's (ADR 0337): one line per panel can't say a default another axis moves (a TAPE MODEL's ENV 1).

## Check
`push_ui_test::every_push_lands_where_a_fresh_sound_is`: on each engine's INIT, and with each value of each choice its pages show, every cell that takes a push is turned off its value, pushed, and must read the fresh Sound's value (INIT's on the choice's own cell), and so must the editor's double-click, `ed set <addr> default`, after the same turn. It fails on main.

## Alternatives considered
- **The specs' defaults set to INIT's.** One spec serves every engine and every TYPE (VA's INIT and ALGO's differ at the same address), and ADR 0337 kept them for the mix and SETTINGS.
- **`ed describe`'s INIT value (ADR 0337).** Right on INIT's TYPE only: one stored MODE index names another mode under each TYPE.
- **Per-variant defaults in `ed describe`.** Covers a panel's own axis (MODE under each TYPE) but not a default another axis moves (ENV 1 under a TAPE MODEL, PLACE under an FX); the editor would replay the choices itself, a second copy of the box's writes.
- **A default per dependent cell (MODE from `FilterKind::default_mode`, PLACE from `FxType::default_place`, …).** Each new choice would need its own rule, and missing one is silent. The replay uses the writes a turn already makes.
- **The SlotCtx's choices written back onto INIT.** A second mapping from each panel to its writes, kept in step by hand.

## Consequences
- Bank 1: −80 B on the default set (893,296 → 893,216), −8 on orbit and on orbit,usb-config-writer, −72 on bank2-gate, the bench sets unchanged (built without `push-encoders`); against main 30061a9a. Bank 2: +2,336 B on default, +2,304 on orbit (+2,272 before the merge of main 612fc3e1), +2,368 on bank2-gate (`feel::ask_in` takes the replay inlined; `ed set <addr> default` about +800, its NO DEFAULT refusal included), the lines in `tools/bank2-budget.txt` raised under this ADR. Voices: none; the push runs in the UI pass, not measured on the unit.
- A push builds an INIT Sound and replays the Part's stored choices, once a push, in the UI pass; never in audio. Its time on the unit was not measured.
- A new choice that moves other cells is honoured with no change here, so long as a turn's own write moves them.
- `ed describe`'s default is INIT's, no longer what a double-click sets; an editor sends `ed set <addr> default`. An older editor still sets describe's value; an older box answers `default` with `ERR ed set <addr> takes a number` (a choice: `takes one of its names`).
- The manual's Default columns are INIT's values, which a push now matches.

## Sources
- ADR 0140 (push encoders), 0337 (describe's defaults), 0279 (the feel), 0198 (bank 1 frozen).
- chimera#62 and its comment.
