<!-- Copyright (C) 2026 Joe Giralt -->
<!-- SPDX-License-Identifier: GPL-3.0-or-later -->

# 0392. `ed set` reads back what `ed get` printed, within its grammar and line

- **Status:** Proposed (2026-12-11)
- **Deciders:** firmware (private #1042 item 5, from the review of the `small-tickets` batch)
- **Applies to:** `chimera-core/src/console/ed/exact.rs` (`read`, `huge`), `chimera-core/src/console/mod.rs` (`MAX_LINE`), `docs/guide/MIDI.md`'s and the editor's reading of `ed`
- **Would supersede in part:** [0301](0301-small-0-4-tickets-the-page-kept-the-parameter-dump-eds-text-both-ways.md), "What `ed get` printed, `ed set` stores bit for bit."

## Context
ADR 0301 says what `ed get` printed, `ed set` stores bit for bit. Two cases break it today, by design:

- `ed get` prints every digit of a value of 1e9 or more (`exact::huge`; `f32::MAX` is 39 digits), and `nan`, `inf`, `-inf`. `ed set`'s number takes at most nine whole digits (`exact::read`) and refuses the three words.
- A console line is at most 64 B (`console::MAX_LINE`, `line too long, 64 max`). A value with many decimals (a denormal prints up to 46) under a long address doesn't fit `ed set <addr> <value>`.

No stored value of a param the editor writes reaches either bound: `get_then_set_is_bit_exact` walks every stored ALGO param over 1,281 places and reads each back bit for bit.

## Decision
1. `ed set` MUST store bit for bit what `ed get` printed when the value has at most nine whole digits and `ed set <addr> <value>` fits `MAX_LINE`.
2. Past either bound `ed set` refuses the line (`ERR`); it MUST NOT store a rounded or cut value.
3. `nan`, `inf` and `-inf` stay words `ed get` prints and `ed set` refuses (ADR 0301).

## Check
`console_ed_test` (`get_then_set_is_bit_exact`) for 1; `exact::read`'s nine-digit grammar and the console's `Refusal::TooLong` for 2.

## Alternatives considered
- **Widen `read` to 39 whole digits:** no param stores a value that large; the parse is `ed`'s S4 code, and it would grow for no caller.
- **Raise `MAX_LINE`:** every console buffer is sized by it; no stored value needs it.

## Consequences
- The promise is now as narrow as the code: an editor that copies a `val` line's stored word into `ed set` round-trips every value a param holds.
- `ed part` follows the B*n* rule of ADR 0301 (`UiState::follow_part` steps `NavKey::Part`): it keeps the page too, which 0301 didn't say.
- No code changes; nothing measured.

## Sources
ADR 0297, ADR 0301; private #1035, private #1038, private #1039, private #1042.
