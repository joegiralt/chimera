<!-- Copyright (C) 2026 Joe Giralt -->
<!-- SPDX-License-Identifier: GPL-3.0-or-later -->

# 0388. Build release images the same on every host

- **Status:** Proposed (2026-12-11)
- **Deciders:** owner (2026-12-11: "go through every known bug, fix it", which takes in chimera#28); firmware (the wrapper, over the issue's earlier wait-for-cargo ruling)
- **Applies to:** `tools/rustc-one-metadata`, `Justfile` (`release-bin`), `.github/workflows/ci.yml` (`same-image`)

## Context
One commit built three different `chimera.bin` and `chimera-orbit.bin` images on Linux x64, Linux ARM and macOS (chimera#28). Cargo hashes the host triple into each crate's `-C metadata` (rust-lang/cargo#8140); rustc mixes that into every symbol name, and names steer code layout. Diagnostic CI runs 46336764857, 46337311353 and 46338207215 showed that with only `-C metadata` normalised both images, both banks, match on all three hosts. Paths were already remapped (`release-bin`) and panics carry no locations.

No stable cargo or rustc option removes the host from that hash: a second `-C metadata` in RUSTFLAGS is appended, not substituted, and `__CARGO_DEFAULT_LIB_METADATA` is an internal variable hashed in beside the host. The cargo fix (rust-lang/cargo#17522) is an open draft.

## Decision
1. `release-bin` MUST build through `tools/rustc-one-metadata` (`RUSTC_WRAPPER`). For a target crate (an invocation with `--target`) it replaces `-C metadata` with the package name, version, crate name, crate types and enabled features; host crates pass unchanged. Cargo cannot see the wrapper, so `release-bin` MUST also pass a rustflag cargo fingerprints (`--cfg=one_metadata_vN`, used by no code, its version bumped whenever the wrapper changes): without it, crates built without the wrapper (an old target dir, a CI cache) are reused. The first CI run without it matched default images on all hosts and ORBIT's not on macOS, whose cache held them.
2. CI MUST build the release images on Linux x64 (`firmware`), Linux ARM (`arm`) and macOS (`macos`) and fail `same-image` unless all sha256s match.
3. The wrapper is POSIX `sh`, no Python or extra binary, so any contributor's host runs it.

## Check
CI's `same-image` job compares the three hosts' `shasum -a 256 target/release-bin/*`. The marker's version bump: review only (cargo cannot see the wrapper's text).

## Alternatives considered
- **Wait for cargo** (the issue's first ruling): leaves images host-dependent for an unknown time.
- **Fake `host:` in `rustc -vV`** through `RUSTC`: also changes `HOST` for build scripts and `[target.<host>]` config; wider than the one flag that matters.
- **A linker script or section sort independent of names**: rustc already orders and partitions code by these names before the linker runs, and a hand-kept section order is far more to maintain than one flag.
- **Wrap every build** (`build.rustc-wrapper` in `.cargo/config.toml`): would override contributors' own wrappers (sccache) and touch host builds for no gain; only shipped images need it.

## Consequences
- The wrapper changes the release images' bytes once (new symbol hashes); sizes before and after are in the PR. Code and behaviour are unchanged.
- `just firmware` and the bank budget checks build without the wrapper, so their images can differ from `release-bin`'s by a few bytes of layout, as the remapped paths already made them.
- Cargo also can't see the wrapper's text: a change to it bumps the marker (`one_metadata_v1` → `v2`), which rebuilds every crate; no `cargo clean` needed.
- Two crates of the same name, version, crate types and features from different sources would share a metadata value, and rustc refuses the build (colliding crate ids); the workspace has none, and the failure is loud, never a wrong image. Revisit when cargo#17522 or an equivalent ships: drop the wrapper and keep the CI check.
- `same-image` adds one ARM runner (about 3 minutes) and one release build each to the Linux firmware job.

## Sources
chimera#28; rust-lang/cargo#8140; rust-lang/cargo#17522; CI runs 46336764857, 46337311353, 46338207215.
