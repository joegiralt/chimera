<!-- Copyright (C) 2026 Joe Giralt -->
<!-- SPDX-License-Identifier: GPL-3.0-or-later -->

# 0378. Miri runs on riscv64, with strict provenance

- **Status:** Proposed (2026-12-03)
- **Deciders:** firmware
- **Applies to:** `Justfile` (`miri`), `chimera-engine/tests/unsafe_paths_test.rs`, `#[cfg_attr(miri, ignore)]` on host tests

## Context
ADR 0377 puts Miri in the nightly CI. How it runs was settled by the chimera#10 audit, which found three things:

- **Target.** On x86_64, libm 0.2.16 computes `sqrtf` and `fma` with inline SSE asm; on i586, `expf` uses x87 asm. Miri can't run asm, so the first ALGO voice aborts the binary. Every arm Linux target reports `vfp2`, which selects the engine's own VFP asm (`vsqrt`, `vmaxnm`, `vcvta`, `vrinta`, `vrintm`). riscv64 runs libm's portable Rust.
- **Speed.** Miri ran 10³–10⁵× slower than the opt-level-1 native tests. A 13 ms chorus test did not finish in 25 minutes; every test over about 0.05 s natively was a sweep with no unsafe code in its path.
- **Leaks.** The host leaks `'static` arenas and kits on purpose (`ArenaWriter::leaked`), which fails Miri's leak check after the tests pass.

## Decision
1. `just miri` MUST run with `--target riscv64gc-unknown-linux-gnu` and `-Zmiri-strict-provenance -Zmiri-ignore-leaks`.
2. A host test that is a sweep with no unsafe code in its path, and takes over about 0.05 s natively, MUST carry `#[cfg_attr(miri, ignore = "…")]` with its reason.
3. New unsafe code that a host test can reach SHOULD be reached by a test in one of `just miri`'s parts. `unsafe_paths_test` is the place for DSP paths: a few blocks of every engine, and every reverb TYPE from a non-prefilled build.
4. A machine where `rust-src` won't install points `MIRI_LIB_SRC` at the `library/` of a rust-src from the same rustc commit (`just miri`'s comment).

## Check
`just miri <part>`, and the nightly jobs (ADR 0377). Decision 2 is review only: no check measures a test's native time.

## Alternatives considered
- x86_64, the host. It lost: libm's SSE asm aborts it.
- An arm Linux target, closer to the chip. It lost: every one takes the engine's VFP asm.
- Shrinking each slow test under `cfg!(miri)`. It lost: the sweeps hold no unsafe code. `arena_test::model_10k_ops` was tried at 1,000 ops and still ran past 2.5 hours, so it is ignored too.
- Leak checking on. It lost: the host's leaks are by design. `unsafe_paths_test` stays leak-clean without the flag.

## Consequences
- The ARM asm, and the board and flasher shells, are reviewed by reading, never run by Miri.
- `bank2_door_test` (39 minutes under Miri) and chimera-screen's ABI test (7 minutes a test) pass under Miri but are in no part. The flasher's host tests are in none either: a local run had passed 9 of `run_test`'s 23 with no UB when this was written. Issues to be filed:
  - "Miri: the flasher's host tests in a `just miri` part";
  - "Miri: `bank2_door_test` and the screen ABI test in a `just miri` part".
- Revisit if libm drops the x86 asm, or a faster Miri makes the host target usable.

## Sources
chimera#10 and its audit; libm 0.2.16 `src/math/arch/{x86,i586}.rs`; the orderings stay loom's (`just loom`, `chimera-core/tests/loom_*.rs`, CI's loom job under ADR [0339](0339-the-code-gets-its-own-public-repo.md)).
