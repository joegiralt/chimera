<!-- Copyright (C) 2026 Joe Giralt -->
<!-- SPDX-License-Identifier: GPL-3.0-or-later -->

# 0401. Run the repo's checks from a light Rust crate

- **Status:** Proposed (2026-12-11)
- **Deciders:** owner (chimera#81: port the Python tools to Rust); firmware (the crate, its scope and the batches)
- **Applies to:** `chimera-tools/**`, `Justfile` (`tools`, `check-tools`, `file-size`, `headers`, `idents`, `clippy-main`), `.github/workflows/ci.yml` (tools job), `Cargo.toml` (`[profile.dev.package.chimera-tools]`)
- **Would supersede in part:** [0330](0330-open-the-source-under-gplv3-with-0-4.md) decisions 3 and 4 (the scan and the headers as `tools/oss_export.py`, `tools/headers.py`); [0342](0342-short-files-full-names-and-move-only-refactors.md) decision 1's `tools/file_size.py` and the names' `tools/idents.py` and `tools/ratchet.py`; [0348](0348-one-lints-table-denies-what-is-clean-and-ratchets-the-rest.md)'s `tools/lint_ratchet.py`; [0370](0370-retire-the-file-size-allowlist-keep-the-limits.md) decision 1's `tools/file_size.py`. The rules those tools hold stand; only the tool changes.

## Context
The checks `just check` and CI run were Python scripts under `tools/`, each with a unittest file, beside a Rust workspace. chimera#81 asks for them in Rust. The obvious home, chimera-utils, links the engine for A/B work: it depends on 85 packages, against 10 for a crate holding only the tools (regex, serde_json and theirs; `cargo tree -p <crate> --prefix none`, unique lines, both counts including the crate itself). CI's tools job has no Rust cache, so the tools must build cold in seconds: a cold `cargo build -p chimera-tools` took 9 s here.

Measured on this tree, Python against the Rust dev build: `idents --static` 2.5 s to 0.5 s, `lint-ratchet --static` 2.5–3.2 s to 0.6 s, `headers --check` 0.14 s to 0.04 s, `file-size` 0.07 s to 0.02 s. The dev build is a few times slower than a release build: unoptimised regex dominates.

## Decision
1. The repo's checks, budgets and release tools MUST live in the `chimera-tools` crate: one host binary, a subcommand each (`chimera-tools/src/main.rs` lists them), host only, never linked into firmware.
2. `chimera-tools` MUST NOT depend on chimera-utils, the engine or any firmware crate; a tool that needs the engine (a render, an A/B) belongs in chimera-utils.
3. `chimera-tools` and `regex-automata` MUST build at opt-level 2 in the dev profile, so the gates are no slower than the Python they replace.
4. A ported tool MUST match its Python original's output and exit code on the same real inputs before the `.py` and its test are deleted; the PR records the comparison.
5. The port lands in four batches, one draft PR each: the lint gates; the budgets and analysis; the release tools; then the USB console alone.

## Check
`just check-tools` runs `cargo test -p chimera-tools`, which holds every ported Python test case. CI's tools job runs `cargo run -q -p chimera-tools -- idents --static`, `lint-ratchet --static` and `headers --check`. `just clippy-main` lints the crate with the host ratchets.

## Alternatives considered
- **chimera-utils:** 85 packages to build before a lint gate can run, cold in CI.
- **Keep Python:** two languages and two test runners for the same checks; chimera#81 asked for one.
- **One binary per tool:** more Cargo targets to build and name in the Justfile, no gain.
- **One PR for every tool:** one review of a few thousand lines; the USB console, which the unit's update depends on, would wait on the lint gates.

## Consequences
No firmware change: bank 1 and bank 2 are unchanged. The CI tools job now builds a crate (about 9 s cold) where it ran Python; ADR 0342 calls that job cargo-free, which no longer holds. Until batches 2–4 land, the remaining `.py` tools and their tests run as before under `unittest discover`, and `chimera-tools/src/private.rs` copies `tools/oss_export.py`'s private-path list (batch 3 makes them one). The `regex-automata` profile line applies workspace-wide, so host crates that link regex get it optimised in dev builds too.

## Sources
chimera#81; ADR 0330, 0342, 0348, 0370.
