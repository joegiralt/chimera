<!-- Copyright (C) 2026 Joe Giralt -->
<!-- SPDX-License-Identifier: GPL-3.0-or-later -->

# 0377. Miri checks the unsafe code's host tests nightly, on riscv64

- **Status:** Accepted (2026-12-02, the owner's yes to Miri in the nightly CI)
- **Deciders:** owner (nightly CI), firmware (target, scope and flags)
- **Applies to:** `Justfile` (`miri`), `.github/workflows/ci.yml` (`heavy` matrix), `chimera-engine/tests/unsafe_paths_test.rs`, `#[cfg_attr(miri, ignore)]` on host tests

## Context
chimera#10 asked for Miri over the engine's unsafe code: ALGO's rows and the reverb's scratch are `MaybeUninit` invariants that audio goldens can't see. The audit on this branch ran Miri over the engine lib, the stream rings and registry, the bank-2 door, the triple buffer, the arena, the scope and the screen ABI. It found no UB, and it found three things that shape how Miri can run here:

- On x86_64, libm 0.2.16 computes `sqrtf` and `fma` with inline SSE asm; on i586, `expf` uses x87 asm. Miri can't run asm, so the first ALGO voice aborts the binary. Every arm Linux target selects the engine's own VFP asm. riscv64 runs libm's portable Rust.
- Miri ran 10³–10⁵× slower than the opt-level-1 native tests: a 13 ms chorus test did not finish in 25 minutes, and the engine lib took about 4 hours across four shards.
- The host leaks `'static` arenas and kits on purpose (`ArenaWriter::leaked`), which fails Miri's leak check after the tests pass.

The owner chose nightly CI over per-push; the per-push jobs are capped at 45–120 minutes.

## Decision
1. `just miri` MUST run with `--target riscv64gc-unknown-linux-gnu` and `-Zmiri-strict-provenance -Zmiri-ignore-leaks`. It covers:
   - the engine lib and `unsafe_paths_test`;
   - the stream tests (`bank2`);
   - core's `triple_buffer_test`, `arena_test` and `scope_test`.
2. CI's nightly `heavy` matrix MUST run `just miri`, with `rustup component add miri rust-src` for the pinned nightly. A machine where rust-src won't install points `MIRI_LIB_SRC` at the `library/` of a rust-src from the same rustc commit.
3. A host test that is a sweep with no unsafe code in its path, and takes over about 0.05 s natively, MUST carry `#[cfg_attr(miri, ignore = "…")]` with its reason. A test in another branch's hot file is skipped by name in the recipe instead.
4. New unsafe code that a host test can reach SHOULD be reached by a test in `just miri`'s set. `unsafe_paths_test` is the place for DSP paths: a few blocks of every engine and every reverb TYPE from a non-prefilled build.

## Check
The nightly `heavy` job `miri`. `just miri` locally.

## Alternatives considered
- Run on x86_64, the host. It lost: libm's SSE asm aborts it.
- Run on an arm Linux target, closer to the chip. It lost: every arm Linux target reports `vfp2`, which takes the engine's VFP asm.
- Run per push. It lost: hours against the jobs' limits, the owner's choice.
- Shrink every slow test under `cfg!(miri)`. It lost: the sweeps hold no unsafe code. Only `arena_test::model_10k_ops` was tried that way, and at 1,000 ops it still ran past 2.5 h, so it is ignored too.

## Consequences
- ARM asm (`vsqrt`, `vmaxnm`, `vcvta`, `vrinta`, `vrintm`) and the board and flasher shells are reviewed by reading, never by Miri.
- `bank2_door_test` (39 min under Miri) and chimera-screen's ABI test (7 min a test) pass under Miri but stay out of the recipe.
- The flasher's host core is safe code; its tests are not in the recipe yet.
- Revisit if libm drops the x86 asm, or a faster Miri makes per-push affordable.

## Sources
chimera#10 and its audit (summarised here); libm 0.2.16 `src/math/arch/{x86,i586}.rs`; ADR [0087](0087-sound-pool-by-memory-budget.md) (loom covers the source table's orderings).
