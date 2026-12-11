<!-- Copyright (C) 2026 Joe Giralt -->
<!-- SPDX-License-Identifier: GPL-3.0-or-later -->

# 0388. Build release images the same on every host

- **Status:** Proposed (2026-12-11)
- **Deciders:** owner (2026-12-11: fix chimera#28 for 0.4.1 instead of waiting for cargo), firmware (the wrapper)
- **Applies to:** `tools/rustc-one-metadata`, `Justfile` (`release-bin`), `.github/workflows/ci.yml` (`same-image`)

## Context
One commit built three different `chimera.bin` and `chimera-orbit.bin` images on Linux x64, Linux ARM and macOS (chimera#28). Cargo hashes the host triple into each crate's `-C metadata` (rust-lang/cargo#8140); rustc mixes that into every symbol name, and names steer code layout. Diagnostic CI runs 46336764857, 46337311353 and 46338207215 showed that with only `-C metadata` normalised both images, both banks, match on all three hosts. Paths were already remapped (`release-bin`) and panics carry no locations.

No stable cargo or rustc option removes the host from that hash: a second `-C metadata` in RUSTFLAGS is appended, not substituted, and `__CARGO_DEFAULT_LIB_METADATA` is an internal variable hashed in beside the host. The cargo fix (rust-lang/cargo#17522) is an open draft.

## Decision
1. `release-bin` MUST build through `tools/rustc-one-metadata` (`RUSTC_WRAPPER`). For a target crate (an invocation with `--target`) it replaces `-C metadata` with the package name, version, crate name, crate types and enabled features; host crates pass unchanged.
2. CI MUST build the release images on Linux x64 (`firmware`), Linux ARM (`arm`) and macOS (`macos`) and fail `same-image` unless all sha256s match.
3. The wrapper is POSIX `sh`, no Python or extra binary, so any contributor's host runs it.

## Check
CI's `same-image` job compares the three hosts' `shasum -a 256 target/release-bin/*`.

## Alternatives considered
- **Wait for cargo** (the issue's first ruling): leaves images host-dependent for an unknown time.
- **Fake `host:` in `rustc -vV`** through `RUSTC`: also changes `HOST` for build scripts and `[target.<host>]` config; wider than the one flag that matters.
- **A linker script or section sort independent of names**: rustc already orders and partitions code by these names before the linker runs, and a hand-kept section order is far more to maintain than one flag.
- **Wrap every build** (`build.rustc-wrapper` in `.cargo/config.toml`): would override contributors' own wrappers (sccache) and touch host builds for no gain; only shipped images need it.

## Consequences
- The wrapper changes the release images' bytes once (new symbol hashes); sizes before and after are in the PR. Code and behaviour are unchanged.
- `just firmware` and the bank budget checks build without the wrapper, so their images can differ from `release-bin`'s by a few bytes of layout, as the remapped paths already made them.
- Two crates of the same name, version and features from different sources would share a metadata value; the workspace has none. Revisit when cargo#17522 or an equivalent ships: drop the wrapper and keep the CI check.
- `same-image` adds one ARM runner (about 3 minutes) and one release build each to the Linux firmware job.

## Sources
chimera#28; rust-lang/cargo#8140; rust-lang/cargo#17522; CI runs 46336764857, 46337311353, 46338207215.
