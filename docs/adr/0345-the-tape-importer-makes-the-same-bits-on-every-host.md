# 0345. The TAPE importer makes the same bits on every host: rubato patched scalar, libm's math

- **Status:** Proposed
- **Deciders:** owner (private #1160: resampling deterministic on every host, the factory TAPE sources rebuilt once); firmware

## Context
The same WAV made differently named `.SRC` files (the name is the CRC) through `chimera-import tape`, the editor's `tape.wasm` (the same converter, ADR 0093) and `just factory-tapes`, depending on the host (private #1160). Two causes, both in the last bits of f32 values that the TPDF dither and the 12-bit rounding then turn, now and then, into a sample 1 LSB apart:

- rubato 5's sinc resampler picks its dot product at run time (`make_interpolator`: AVX or SSE on x86-64, Neon on aarch64, scalar elsewhere, wasm32 included), and each sums in its own order.
- rubato builds its sinc table with the platform's `f32::sin` and its window with `f64::cos` (through `windowfunctions`). glibc and libm (wasm32's) differ in the last bit for about 1.3 % of the table's sines and 3 % of the window's cosines.

rubato's scalar interpolator alone (reachable through its undocumented `bench_asyncro` feature) made the editor's nine reference cases identical, but not longer takes: a 20 s 44.1 kHz take at 24 kHz still came out 2 samples apart. There is no public way to give rubato a table.

## Decision
- **rubato and windowfunctions patched** (`[patch.crates-io]`, `vendor/rubato`, `vendor/windowfunctions`, outside the workspace): `make_interpolator` always builds the scalar interpolator; `Sample::sin`/`cos` are `libm::sinf`/`cosf` (f32) and `libm::sin`/`cos` (f64); the cosine windows take `libm::cos` in f64. Nothing else changes (`lib.rs` allows the unused SIMD interpolators' dead code); benches, examples and dev dependencies are dropped. libm is pure Rust, the same code on every target, and what wasm32's std already uses: the browser's files did not change.
- **The converter's own math is libm's.** `clean`'s high-pass `expf`, the peak `powf`s, YIN's Lanczos `sin` and `log2`, the LOOP suggestion's `log`. The transwave mips' FFT is rustfft's `FftPlannerScalar` (the auto planner picks AVX or Neon).
- **The editor is held to full identity.** chimera-releases' `tape.check.js` requires every reference file byte for byte; the 1 LSB allowance is gone.
- **The factory set is rebuilt once.** Ten sources move (each by 1 to 3 samples, 1 LSB) and the twelve factory TAPE Sounds on them are re-pointed; `manifest-v1.json` and the factory Sounds' pin follow. The set keeps its name (`tapes-v1`): it ships only inside each release's `factory-v1.zip`, built fresh by `just release`.
- **WAVE MORPH stays FD87A9B7 (ADR 0325 holds).** Its recipe gains `kept = "frozen/WAVE-MORPH.12"`: its 29,184 packed bytes as the AVX build made them. `factory_tapes::source` builds it as before, refuses a kept file of another length, and seals the kept samples under the build's head. TINZ, on it, stays the owner's saved file (`factory_tinz_is_the_saved_file`) and plays as on 0.4 (`tinz_plays_as_on_0_4`). The new build would move 2 of its 19,456 samples 1 LSB.

## Alternatives considered
- **rubato's `bench_asyncro` feature and `ScalarInterpolator` from our code:** no patch, but it leaves the table's sin and cos to the platform (measured: still 2 samples apart on a 20 s take).
- **Our own windowed sinc:** a new resampler to prove, and every resampled factory source would move, for a last-bit problem.
- **Re-pointing TINZ to the rebuilt WAVE MORPH (816DA486):** ADR 0325 rejected it ("this changes TINZ"); TINZ's saved file names FD87A9B7.
- **Keeping the AVX bytes for every moved source:** freezes ten files to avoid renaming them once; a new source would still be host dependent, which is the bug.

## Consequences
- Every host and the browser make one file for one WAV and flags: the nine reference cases and 30 s and 20 s takes at 8 to 32 kHz, left, right and mixed, and a transwave, all byte for byte (x86-64 native against tape.wasm).
- Scalar costs about 0.07 s more for a 30 s stereo 44.1 kHz take at 16 kHz on the x86-64 build host (0.09 s to 0.16 s for the whole import).
- Two vendored crates to carry: a rubato or windowfunctions upgrade re-applies the patch (each change is marked `Chimera (ADR 0345)`).
- rustfft's twiddles still come from the platform's f64 `sin`/`cos`; a last-bit twiddle can only move an f64 mip by about 1e-16, far under the 12-bit rounding.
- A card that had the old factory set keeps the ten old `.SRC` files beside the new ones until removed.
- WAVE MORPH no longer follows the build path; a pipeline change reaches it only by keeping it again (and changing TINZ, the owner's call).

## Sources
- private #1160; ADR 0093 (the importer), ADR 0325 (WAVE MORPH frozen).
- rubato 5.0.1 (MIT OR Apache-2.0, Henrik Enquist), https://github.com/HEnquist/rubato: `src/asynchro_sinc.rs` (`make_interpolator`), `src/sample.rs`, `src/sinc.rs`.
- windowfunctions 0.1.1 (MIT, Henrik Enquist), https://github.com/HEnquist/windowfunctions-rs.
- libm 0.2.16 (MIT, a port of musl's libm), https://github.com/rust-lang/compiler-builtins.
