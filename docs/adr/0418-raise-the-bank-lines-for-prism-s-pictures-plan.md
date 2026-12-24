<!-- Copyright (C) 2026 Joe Giralt -->
<!-- SPDX-License-Identifier: GPL-3.0-or-later -->

# 0418. Raise the bank lines for PRISM's pictures plan

- **Status:** Proposed (2026-12-24)
- **Deciders:** owner, firmware
- **Applies to:** `tools/bank1-budget.txt` (every set), `tools/bank2-budget.txt` (`default`, `orbit`, `bank2-gate`)

## Context
The PRISM pictures plan (`docs/superpowers/plans/2026-12-24-prism-pictures.md`) adds the following. Each item runs in bank 2 behind PRISM's UI door (`notes::Ask::Prism`), in the S6 group `prism_ui`:
- the tone select;
- ALL (ADR 0417);
- tone copy;
- `N OF M TONES`;
- the picture band's plumbing.

Bank 1 keeps only the door calls, plus:
- the cell grid's foot call;
- the shift's reset on a page change;
- the audio's published reserve (`AudioStats::reserve`), which `N OF M TONES` counts its pool against.

Bank 1 is frozen (ADR 0198). The owner allowed it to grow by up to 1 KB a set for this plan on 2026-12-24, raised from 500 B the same day.

Measured with `CHIMERA_STAMP_CLEAN=1 just bank-measure` and `just check-firmware`, on the branch after Task 7 and the gate fixes. The bank-1 base is 6848f3d8.

| Set | Bank 1 at 6848f3d8 | Now | Growth |
|---|---|---|---|
| `default` | 887,320 | 887,984 | +664 |
| `orbit` | 905,424 | 906,224 | +800 |
| `bank2-gate` | 891,720 | 892,376 | +656 |
| `orbit,usb-config-writer` | 900,304 | 901,096 | +792 |
| `fault-inject` | 843,108 | 843,700 | +592 |
| `bench-algo` | 881,776 | 882,392 | +616 |
| `bench-algo,master-tape` | 860,092 | 860,692 | +600 |
| `bench-routing` | 881,776 | 882,392 | +616 |
| `bench-memory` | 885,840 | 886,464 | +624 |
| `bench-stress` | 886,832 | 887,448 | +616 |
| `bench-orbit` | 863,728 | 864,440 | +712 |
| `bench-tape` | 849,852 | 850,356 | +504 |
| `bench-prism` | 880,496 | 881,112 | +616 |
| `filter-probes` | 844,204 | 844,764 | +560 |

| Set | Bank 2 line | Used | Raise | S0–S3 free | S4–S5 free | S6–S7 free |
|---|---|---|---|---|---|---|
| `default` | 757,472 | 761,568 | +4,096 | 72,768 | 5,632 | 206,496 |
| `orbit` | 791,616 | 795,744 | +4,128 | 43,872 | 352 | 206,496 |
| `bank2-gate` | 758,048 | 762,144 | +4,096 | 72,800 | 5,024 | 206,496 |

## Decision
1. **Bank 1 lines:** each set's line MUST equal its measured use above. Each note names this ADR and the raise.
2. **Bank 2 lines:** each line MUST equal its measured use above. Each note names this ADR, the raise and the old line.
3. **New PRISM UI code:** it MUST go in `ui::prism` (the S6 group `prism_ui`) or a `.bank2_prism.*` section. It MUST NOT be inlined into an S4 group. `prism::ask_in` and `tones_line` are `#[inline(never)]` for this.

## Check
`just check-firmware` runs `check-bank1` and `check-bank2` on each set. A set fails if it is more than 64 B over its line or more than 1 KB under it. `door-check` and `check-door-placed` also run.

## Alternatives considered
- **Keep the 500 B cap.** ALL's foot and the carry's guard took bank 1 past it (+712 B on orbit at Task 5). The owner raised the cap rather than fund a byte-shaving round.
- **Count `N OF M TONES` from the Sound alone.** That model read 8 four-SAW notes where admission fits 7, because the FX bus's reserve is the audio's. Publishing the reserve costs bank 1 a store and a read.

## Consequences
- Orbit's S4–S5 has 352 B left. The growth there, +160 B on orbit, is the larger `SlotCtx` copied by `ed` and `notes`, which are existing S4 groups. Any further `SlotCtx` growth will fail orbit's link. Shrinking what `SlotCtx` carries of `PrismUi` is the remedy.
- The glyph drawings are still to come (owner's redesign). They are bank 2's (S6) and will need a further bank-2 raise.
- Not measured: the bench sets' bank 2, which has no line.

## Sources
- ADRs 0198, 0272, 0415, 0417.
- The owner's approvals of 2026-12-24 (pictures plan ledger).
- `tools/bank1-budget.txt`, `tools/bank2-budget.txt`, `chimera-stm32/build.rs`.
