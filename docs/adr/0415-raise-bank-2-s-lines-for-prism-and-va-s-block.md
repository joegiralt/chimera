<!-- Copyright (C) 2026 Joe Giralt -->
<!-- SPDX-License-Identifier: GPL-3.0-or-later -->

# 0415. Raise bank 2's lines for PRISM and VA's block

- **Status:** Proposed (2026-12-23)
- **Deciders:** owner, firmware
- **Applies to:** `tools/bank2-budget.txt` (`default`, `orbit`, `bank2-gate`)

## Context
`just check-bank2` holds each set's bank-2 bytes in use to its line in `tools/bank2-budget.txt`, under bank 1's rules: more than 64 B over fails (ADR 0272). Two changes on the PRISM branch put every line about 37 KB over. Neither raised it.

- **PRISM** (chimera#76, ADRs 0411, 0412) is bank 2's by design: the tones' code and the settings reads, each in a `.bank2_prism.*` section, and the TONES pages, in the S6 groups `prism` and `prism_pages` (`chimera-stm32/build.rs`).
- **VA's block** moved to bank 2 to give bank 1 back 17.5 KB (ADR 0414). It measured +17,536 B in bank 2 on `default`.

The measurement: release builds of the PRISM branch after Task 9's costs (on 70bbd527), `CHIMERA_STAMP_CLEAN=1`, read by `just bank-measure`'s rows and `just check-firmware`.

| Set | Line | Used | Raise | S0–S3 free | S4–S5 free | S6–S7 free |
|---|---|---|---|---|---|---|
| `default` | 720,736 | 758,592 | +37,856 | 72,768 | 5,792 | 209,312 |
| `orbit` | 754,720 | 792,736 | +38,016 | 43,840 | 576 | 209,312 |
| `bank2-gate` | 721,344 | 759,168 | +37,824 | 72,800 | 5,184 | 209,312 |

On `default`, PRISM's part is the raise less VA's: +20,320 B. That splits as Tasks 4b–5 +320, Task 6 +19,552, Task 7's pages +1,216, and Task 9's tanf fix −768 (libm's `tanf` left bank 2).

## Decision
1. **Each line MUST equal its set's measured use:** `default` 758,592, `orbit` 792,736, `bank2-gate` 759,168. Each note names this ADR, the raise and its line before the raise.
2. **The raise covers PRISM and VA's block only.** Any later growth needs its own raise with its own ADR.

## Check
`just check-bank2 <set>`, run by `just check-firmware` for the three sets. It fails a set that is more than 64 B over its line, more than 1 KB under it, or under 8 KB free in all.

## Alternatives considered
- **Keep the lines and move code out of bank 2.** The only other place is bank 1, which is frozen (ADR 0198). Bank 2 is where new features go.
- **Trim PRISM first.** A speed pass on the tone and strike paths is owed (the owner's ruling at Task 9). Any size change from it lowers the lines by bank 1's rule of giving back 1 KB freed. It shouldn't hold this raise.

## Consequences
- 253,728 B of bank 2 stays free on `orbit` and 287,872 B on `default`. Almost all of it is in S6–S7, where new groups go (ADR 0272).
- S4–S5 is under 8 KB on all three sets, and on `orbit` 576 B. It was 672 B after ADR 0414, and Task 7's `ed` tone panels took 96 B. `check-bank2` warns on this. New S4 groups must go to S6.
- Bank 1 is a separate question: its lines rose by PRISM's tone select (+368 B `default`, +264 B `orbit`), owner-approved 2026-12-23 under ADR 0198.
- Not measured: the bench sets' bank 2, which has no line.

## Sources
- ADRs 0198 (bank 1 frozen), 0251 (8 KB free), 0272 (bank 2's regions and budget), 0411 and 0412 (PRISM), 0414 (VA's block).
- chimera#76.
- `tools/bank2-budget.txt`, `chimera-stm32/build.rs`, `chimera-tools/src/budgets.rs`.
