# 0363. Of the Cortex-M7's packed 16-bit instructions, take only SSAT for the delay's line write

- **Status:** Accepted (2026-12-01)
- **Deciders:** firmware, for the owner's review (private #380)

## Context
private #380 asks whether the M7's DSP instructions (SMLAD, SSAT, the halfword adds) make the hot i16 loops cheaper: the reverb's rings, TAPE's 12-bit reads. The release build's loops were counted (`rust-objdump`, origin/main c11bedc9, ORBIT).

| Loop | Halfword loads | Then | Saturations |
|---|---|---|---|
| QUAD, in `Reverb::process` | 88 `ldrsh` | `vmov`, `vcvt.f32.s32`, float | 48, all `ssat` |
| ROOM | 271 | the same | 26, all `ssat` |
| HALL | 61 | the same | 14, all `ssat` |
| BLOOM | 30 | the same | 19, all `ssat` |
| GATE, REVERSE | 43 | the same | 4, all `ssat` |
| TAPE's spans | none (two unaligned words, four shifts each way) | `vcvt`, float | none |
| ALGO's tables | one word a pair, `sxth` and `asr` | `vcvt`, float | none |
| The delay's TAPE line | 12 `ldrsh` | the same | 6, by float compares and a NaN select |

## Decision
1. **The delay's line write uses SSAT** (`delay::line_word`): the float converts to i32 and clamps, which LLVM emits as `ssat`, where the cast straight to i16 costs two float compares and a NaN select. 6 to 8 instructions fewer of a sample's 130 to 193, no bytes. Equal for all 2³² inputs, infinities and NaNs among them (`the_saturating_write_is_the_cast`, run whole in release; a sample of every exponent in the suite). It needs no `asm!`: the portable source is the fallback.
2. **Nothing else.** Every other loop turns its i16 into f32 at once and does its arithmetic there, so a packed multiply or add has nothing to take: done in integers it would round where the float doesn't, and the bits would move.

## Alternatives considered
- **SMLAD for the linear pairs** (`x0 + f·(x1 − x0)`): the fraction is a float; a Q15 one rounds. Not bit for bit.
- **SMUSD for the pair's step alone** (`x1 − x0`, exact in 17 bits, the rest in float): one `vsub` fewer of about 46 to 61 a read, with an `asm!` block and its `unsafe` in ALGO's, the rings' and the delay's kernels. Two percent, within the bench's spread, and it takes the slot of an `asr` the pair's load has anyway.
- **`vcvt.f32.s16`** in place of `sxth` and `vcvt`: it reads the low half of a float register, so the word moves over first; no instruction saved on a pair.
- **SADD16, QADD16 over the rings' writes:** each line's write is its own saturation of its own float; no two are ready together.

## Consequences
The delay plays bit for bit as before. Its bill is in the bus's rows and moves with them (`AWAKE DLY`, ADR 0361's checks): 8 to 12 cycles a sample of it is expected.

## Sources
private #380; ADR 0090, 0211, 0214. ARM DDI 0403 (ARMv7-M, A7), the Cortex-M7 TRM.
