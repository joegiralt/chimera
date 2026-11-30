<!-- Copyright (C) 2026 Joe Giralt -->
<!-- SPDX-License-Identifier: GPL-3.0-or-later -->

# 0347. `f64` is hardware on the Cortex-M7 build; the render path stays `f32`

- **Status:** Proposed
- **Deciders:** owner
- **Supersedes in part:** ADR 0022 (§ Context, "`f64`, which the Cortex-M7
  does in software" and libm's `sinf` "soft-double inside"). ADR 0294's
  "two soft-float `sinf`" is corrected the same way. The rest of both
  stands.

## Context
ADR 0022 (2026-09-26) measured the ported FM engine's envelope at 24
soft-double calls a sample. That was true of the build then: the firmware
compiled for plain `thumbv7em-none-eabihf`, whose FPU features are single
precision only, so every `f64` operation was an `__aeabi_d*` call.

The next day (746f7824, 2026-09-27) `.cargo/config.toml` added
`-C target-cpu=cortex-m7`. LLVM's `cortex-m7` has the FPv5-D16 FPU with
double precision, which the STM32H7's core has, so `f64` arithmetic has
compiled to VFP instructions since. A two-line check on the current
toolchain: `a * b + 1.5` and `a / b` on `f64` build to `vmla.f64` and
`vdiv.f64` with `target-cpu=cortex-m7`, and to `__aeabi_dmul`,
`__aeabi_dadd` and `__aeabi_ddiv` without it. The review in
chimera-releases#45 found the "soft-float" claim still in ADR 0022 and in
comments (chimera#2).

## Decision
- On the firmware build `f64` is done in hardware. No code comment calls
  it software float; the older ADRs and specs that do are read through
  this one.
- The render path stays `f32` only, and ALGO's source scan (no `f64`, no
  libm in `dsp/algo/`) stays: double-precision operations take more cycles
  than single (the divide and square root most) and use twice the
  registers. libm's `f32` trig still runs in `f64` inside, so
  it stays out of per-sample code for cost, not for soft-float.
- Code that was shaped to avoid soft-float (the per-Part `pan_gains`
  cache, the stereo pan polynomials) is kept as it is until it is costed
  again on the unit (chimera#12).

## Alternatives considered
- **Edit ADR 0022:** it is accepted and records what was measured then;
  accepted ADRs are superseded, never edited.
- **Allow `f64` in the render path now:** not without the unit's cycle
  counts; that is chimera#12's question.

## Consequences
Comments describe the FPU as it is. Costs justified by soft-float are
open to re-measurement, not presumed wrong.

## Sources
- ADR 0022, ADR 0294; commit 746f7824 (`target-cpu=cortex-m7`).
- Arm Cortex-M7 Technical Reference Manual, FPU (FPv5, single and double
  precision); STM32H750 datasheet (Cortex-M7 with double-precision FPU).
- chimera-releases#45 (review), chimera#2, chimera#12.
