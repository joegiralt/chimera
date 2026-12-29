<!-- Copyright (C) 2026 Joe Giralt -->
<!-- SPDX-License-Identifier: GPL-3.0-or-later -->

# 0420. Raise bank 2's lines for PRISM HOME's two glyphs

- **Status:** Proposed (2026-12-28)
- **Deciders:** owner, firmware
- **Applies to:** `tools/bank2-budget.txt` (`default`, `orbit`, `bank2-gate`)

## Context
Stage 1 of the PRISM glyph review replaces HOME's single picture with MIX and KEYS (ADR 0421), moves the ALL line to AMP and starts L1's and L2's traces clear of their lane words. All of it is picture code in `ui::prism`, the S6 group `prism_ui` (ADR 0418, decision 3).

Measured with `just check-firmware` on branch `prism-firmware` over 758cfc34, against the lines at 758cfc34 (which equal that commit's use). Orbit's regions at 758cfc34 were measured from a clean worktree of it. Re-measured after KEYS was redrawn as zone bars (the prism fan rejected): 768 B under the first raise of 1,824 B (736 B on orbit).

| Set | Bank 1 | Bank 2 line | Used | Raise | S4–S5 free | S6–S7 free |
|---|---|---|---|---|---|---|
| `default` | +0 | 796,640 | 797,696 | +1,056 | 5,472 | 170,496 |
| `orbit` | +0 | 830,784 | 831,872 | +1,088 | 224 (224 before) | 170,496 (171,584 before) |
| `bank2-gate` | +0 | 797,216 | 798,272 | +1,056 | 4,896 | 170,496 |

## Decision
1. Each set's bank-2 line MUST equal its measured use above; each note names this ADR and the raise.
2. Bank 1 lines MUST NOT move: the stage adds nothing there.

## Check
`just check-firmware` runs `check-bank1` and `check-bank2` on each set: a set fails more than 64 B over its line or more than 1 KB under it.

## Alternatives considered
- **Shave the glyphs to fit the old line.** The growth is two new pictures less the old one, all in S6 with 170 KB free; the owner's flash rule is to cut real waste only.

## Consequences
- All of the growth is in S6–S7. Orbit's S4–S5 still has 224 B, as before this stage.
- Not measured: the bench sets' bank 2, which has no line.
- Later review stages (PITCH, F.ENV, L1/L2, the focus graphics) will need their own raises.

## Sources
- ADRs 0198, 0272, 0418, 0421.
