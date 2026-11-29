<!-- Copyright (C) 2026 Joe Giralt -->
<!-- SPDX-License-Identifier: GPL-3.0-or-later -->

# 0348. One lints table denies what is clean and ratchets the rest

- **Status:** Proposed (2026-11-29): the owner decides it, the six
  deny-list lints this ratchets instead among it
- **Deciders:** owner (chimera#3, widened 2026-11-29)

## Context
The rules CONTRIBUTING.md states (a `// SAFETY:` comment on every
`unsafe`, no stray `allow`) were enforced only by review, and the lint
flags lived in the Justfile's `cargo clippy … -D warnings` lines, so
rust-analyzer and a plain `cargo clippy` never applied them. A review of
the source (chimera-releases#45) and the owner's list in chimera#3 named
the lints worth holding. Measured on the tree: some were clean or a few
dozen sites from clean; others had hundreds or thousands (`let _` 880,
wildcard arms 504, numeric casts over 4,000 in the firmware's code), and
the float `==` fixes change the firmware image.

## Decision
- One `[workspace.lints]` table in the root Cargo.toml, every crate on it
  (`lints.workspace = true`; loom's `check-cfg` moved into it, as a crate
  can't add to the table). The Justfile keeps `-D warnings`.
- Denied there, the tree cleaned first: `undocumented_unsafe_blocks`,
  `unnecessary_safety_comment`, `unnecessary_safety_doc`,
  `allow_attributes`, `allow_attributes_without_reason`, `dbg_macro`,
  `todo`, `unimplemented`, `too_many_lines` (200, clippy.toml; the 14
  longer functions carry an `#[expect]` until chimera#30 splits them),
  `lossy_float_literal`, `mem_forget`, `exit`. An exception is an
  `#[expect(…, reason = "…")]`, which fails once stale.
- Inner `#![allow(…, reason)]` stays only where the lint differs per
  build: a test helper module shared by test binaries, the bench areas'
  helpers. clippy's `allow_attributes` checks outer attributes only, so
  an inner `allow` is held by review, not by clippy; one that fires the
  same in every build is an `#![expect]`.
- Denied at the roots of the crates the firmware links, where they mean
  something: `print_stdout`/`print_stderr` (no `println!` in `no_std`
  today: a guard for a future std build); outside tests,
  `large_stack_arrays` (16 KB, half the DTCM stack),
  `large_types_passed_by_value` (432 bytes, the largest the tree passed)
  and `trivially_copy_pass_by_ref` (4 bytes, the M7's pointer, so the
  host flags what the target does); `multiple_crate_versions` in the two
  binaries, with clippy.toml's `allowed-duplicate-crates` naming the
  duplicates upstream pins.
- Ratcheted per file, like the single-letter names (ADR 0342), by
  `tools/lint_ratchet.py` over `just clippy-main`'s runs, which CI runs on
  every pull request: unwraps, panics and indexing; numeric casts;
  untyped numeric literals (the firmware's shipping builds); bare asserts
  (host runs, tests included); and five deny-list lints whose cleaning is
  bigger than one change: several unsafe operations in one block, `let
  _`, wildcard enum arms, same-bodied arms, float `==` outside tests. A
  file's count only falls, a file not listed has none, and no
  `allow`/`expect` of a ratchet's lint. chimera#30 burns the lists down.

## Alternatives considered
- Denying everything at once: hundreds of edits to unsafe and DSP code
  in one change, and image changes from the float fixes; the ratchet
  stops growth today and lets each fall in its own change.
- Counting the ratchets nightly with `just idents`: a pull request could
  add a `let _` on a card write and pass; the counts ride the per-PR
  clippy runs instead, as `--force-warn` flags.
- `disallowed-types`/`disallowed-macros` per crate: clippy.toml is found
  per crate but never merged, so a crate's rule needs a full copy of the
  root file, and the `no_std` crates already can't name `format!` or
  `Vec` outside their test features.
- `pedantic` wholesale, `arithmetic_side_effects`, `suboptimal_flops`,
  `missing_docs`, `inline_always`, `nursery`: noise, every DSP `+`, sound
  changes, or fights with bank-1 placement (chimera#3).

## Consequences
rust-analyzer and a plain `cargo clippy` apply the same rules as `just
clippy`. The deny list costs no CI time (the same clippy runs); the
ratchets ride `just clippy-main`'s runs as extra lints, and the jump
stub's clippy moves there from the nightly bench job. Bench-only code is
not in the firmware ratchets. A ratchet's lint moves to the deny list
when its baseline reaches zero.

## Sources
chimera#3; chimera#30; chimera-releases#45; ADR 0342; `tools/lint_ratchet.py`,
`tools/ratchet.py`; clippy's lint list (rust-lang/rust-clippy).
