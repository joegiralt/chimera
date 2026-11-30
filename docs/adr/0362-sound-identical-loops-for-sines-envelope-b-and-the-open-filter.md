# 0362. Cheaper sound-identical loops: one table for a sine, Envelope B's block in bank 2, no blend on an open LP4

- **Status:** Proposed (2026-11-30)
- **Deciders:** firmware, for the owner's review (private #1036)

## Context
private #1036's plan ranks what is left of the sound-identical per-voice work. Its structural levers are in (ADR 0341's pool, ADR 0343's share and bills, ADR 0361's bus). No unit was at hand, so each candidate was counted on the release build's thumb code (instructions a sample of the loop a voice runs, `rust-objdump` on origin/main c11bedc9 and this change) and picked by what it saves for its bytes.

| Candidate | Instructions a sample, before → after | Bytes | Taken |
|---|---|---|---|
| ALGO, one table read where the second changes nothing | 61 → 46 an operator with one link, 65 → 50 two, 57 → 42 none (36 with FEEDBACK 0), 116 → 85 a pair of operators: 15 each, 90 a six-sine voice | 13,408, bank 2 | yes |
| Envelope B on the VCA, a segment a loop | about 50 → 25 rising, 54 → 26 falling, two calls and a table branch fewer; held or done, about 22 → 1; no divide at SHAPE's centre, as before | 1,800, bank 2; bank 1 gives 900 back | yes |
| CLEAN LP4 fully open (its open top, ADR 0327; every INIT ALGO's filter), the blend that weighs the dry 1 | 12 → 1 | 40, bank 2 | yes |
| The delay's line write (ADR 0363) | 130 → 124 | 0 | yes |
| Moving filters' reciprocal by a Newton step | about 10 a routed voice | 4 kernels | no: not bit for bit |
| ALGO's block prep memoised | 60 to 120 cycles on a steady note | bank 2 | no: the worst block has everything moving, and the bill is the worst block's |
| `recost` kept per Part | 130 to 200 of the block's fixed work (estimate) | bank 1 | no: the fixed floor, not a voice's bill; bank 1's hottest admission path |
| RES four modes a pass, BOW's taps | 85 to 200 and 45 to 60 (estimates) | about 2 KB | no: RES keeps 0.4's bill till its strikes are billed (ADR 0343), so it gives no voice; after that |

## Decision
1. **ALGO** (`algo::kernel`). A third copy of `render_ops` (`ONE`) plays a block whose sounding table operators each read one table: the same table twice, or a second whose weight stays 0 over the block. `a + (h − a)·w` is then `a`, bit for bit: with `h` equal to `a` the step is +0; with `w` 0 it is ±0, and `a`, summed from an integer, is never −0. `WaveId::mip` hands a sine's eight mips as the one table they are. One copy, its no-PM arm in, serves both of the others' cases. `algo::kernel` moves from S0–S3 to the S4 groups (bank 2's room, ADR 0272): S0–S3 had 1,120 B on ORBIT and now has 47 KB.
2. **Envelope B** (`modulator::func::kern`, `FillDoor`). The VCA's block runs in bank 2: each segment in its own loop, the sample that ends one through `env_step` as before. With the door closed the block takes its last output, held: those voices' engines are silent then.
3. **CLEAN LP4 fully open** (`OpenTop`, weight 1 on both ends) copies the input after the cascade ran for its states, where it took `x·1 + y·0`.

## Why no bill moves
A bill follows a unit row (ADR 0262), and each of these has none yet. The table's counts times ADR 0056's 1.61 cycles an instruction put a six-sine ALGO voice about 130 to 160 cycles lower and an Envelope B VCA about 40, which would be a voice more on INIT ALGO and most ALGO Sounds. Nothing is billed lower here.

## Consequences
- **Sound:** every golden and hash bit for bit, TINZ's among them. A fully open LP4 now gives a −0 as it came (it gave +0 beside a positive cascade), which nothing after it can hear, and a cascade gone to infinity no longer reaches it (`lp4_wide_open_keeps_every_bit`).
- **Flash:** bank 1 is under its lines (ORBIT −600, default −800, about; the PR has the exact figures). Bank 2's lines rise about 18.9 KB with ADR 0361's.
- **Layout:** ALGO's kernel sits at new addresses in the same bank. The instruction cache's conflicts can only be read on the unit.

## Hardware checks owed
Each with the same build's other rows, rev V, 12 voices, the worst marginal slope W (ADR 0262):
- bench-algo `1 OP`, `ALT`, `6 OP`, `CHAIN`, `WC`, `A16+17` (two tables a read, at a new address): at or under ADR 0343's readings (507, 631, 891 top, 934, 988 top, 987). They set nothing unless one reads higher, which would take the move back.
- bench-routing `1 SINE`, `6 SINE`, `A16+17 S` (new): 490 to 505, 720 to 790, 830 to 910 expected. `(6 SINE − 1 SINE) / 5`, expected 47 to 58, would set a sine operator's own `COST_OP` (78 now).
- bench-routing `B VCA`, `B CURVE`, `B GLIDE` (existing; 637, 638, 662 read): 590 to 620 expected. They would set `ModRouting::ENV_B` (120 now), about 80.
- bench-algo `1 OP` less 10 to 16 for the open LP4 blend, which `COST_BASE` (352) would take.

## Sources
private #1036, private #793; ADR 0056, 0108, 0212, 0218, 0249, 0262, 0272, 0327, 0343. `chimera-core/tests/algo_single_table_test.rs`, `func_fill_hash_test.rs`, `algo_kernel_test.rs`, `clean_open_test.rs`.
