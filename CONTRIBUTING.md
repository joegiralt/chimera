<!-- Copyright (C) 2026 Joe Giralt -->
<!-- SPDX-License-Identifier: GPL-3.0-or-later -->

# Contributing to Chimera

## Pull requests

Chimera is read-only for now. It takes no outside pull requests until a
contributor licence agreement (CLA) is in place, before 1.0. Every change
is still tested on the hardware by one person, and code from outside
needs the CLA first.

You are free to fork it and change it under the GPL (`LICENSE`).

## Bugs and questions

Open an issue in the repository the fix would land in:

- the firmware code (the engine and each machine's port):
  [joegiralt/chimera](https://github.com/joegiralt/chimera/issues),
  labelled `preenfm3` or `blackbox` for one machine, or neither for the
  shared engine;
- the PreenFM3's editor, site, user guide and downloads:
  [chimera-releases](https://github.com/joegiralt/chimera-releases/issues).

If you are not sure, file a PreenFM3 problem in chimera-releases: an
issue that turns out to be in the code is moved to joegiralt/chimera.

Cite an issue as `chimera#123` or by URL. A `private #123` in the code is
from the private tracker used before 2026-11-28 (`docs/private-issues.md`).

A bug report helps most with:

- the firmware version, from SETTINGS › SYSTEM › ABOUT;
- the steps that trigger the bug;
- what you expected, and what happened instead;
- a photo, screenshot or short recording, if you can.

## Code rules

These hold for every change, and the checks enforce most of them.

- No `unsafe` without a `// SAFETY:` comment saying why it is sound,
  next to the block (`clippy::undocumented_unsafe_blocks`).
- The lints live in the root Cargo.toml's `[workspace.lints]` (ADR
  0348). An exception is `#[expect(lint, reason = "why")]`, never a bare
  `#[allow]`. The lints too big to clean at once (unwraps, casts, `let
  _`, wildcard arms and more) are per-file ratchets like the names':
  `tools/lint_ratchet.py`, its baselines in `tools/*-baseline.txt`, never
  silenced (`LINTS_LOWER=1 just clippy-main` lowers them; chimera#30
  burns them down).
- No heap allocation in the audio callback. The audio thread never
  blocks and never allocates.
- No libc.
- Parameter changes are smoothed, never snapped.
- Encode invariants in types (newtypes for units and ranges, enums over
  magic numbers) before reaching for a runtime check. Heavy typing is how
  one maintainer keeps whole classes of bugs out: if the type system can
  rule a mistake out, it must.
- Follow the [Rust API Guidelines](https://rust-lang.github.io/api-guidelines/)
  and the standard naming: `UpperCamelCase` types and traits,
  `snake_case` functions, modules and variables, `SCREAMING_SNAKE_CASE`
  constants and statics, `as_`/`to_`/`into_` for conversions by cost,
  no `get_` prefix on getters.
- Names say what they hold: no single-letter names, loop indices
  included (`idx`, `voice_idx`, `row`, never `i` or `j`). The exceptions
  are `x` and `y` only for screen coordinates and
  DSP samples (anywhere else, name it; clippy allows them everywhere,
  so review holds the scope); `_`, generic and lifetime parameters (`T`,
  `N`, `'a`), and a closure's parameters when the closure fits on one
  line (`.map(|v| v * 2)`). Write `sample`, `gain`, `coeff`, `voice`,
  not `s`, `g`, `k`, `v`. `just idents` runs clippy's `min_ident_chars`
  and holds every file to `tools/idents-baseline.txt`, the names that
  predate the rule: a file may lose them, never gain one. Silencing the
  lint with `#[allow]` or `#[expect]` fails the check.
- Keep files short, so people and tools can read them whole. Up to 1,000
  lines is the aim; over 1,000 `just file-size` warns; over 2,000 it
  fails, and the file must be split. The files already past 2,000 are on
  `tools/file-size-allowlist.txt` at their current length: they may
  shrink, never grow, and leave the list once under 2,000. Test files
  are held to the same limits: a long test file is as hard to read.
- Both lists only go down, also against the branch's merge base with
  the base ref (`CHIMERA_RATCHET_BASE`, else `git config
  chimera.ratchetBase`, else `origin/HEAD`; CI uses the pull request's
  target): no line or total may rise, and no new path appears but by
  a rename. In a private clone, set `git config chimera.ratchetBase
  origin/0.4` (or the current release branch). A
  renamed or moved file carries its line to the new path
  (`FILE_SIZE_LOWER=1 just file-size` and `IDENTS_LOWER=1 just idents`
  follow `git diff -M` renames); a split carries part of a file's
  `idents` line to the new file, the total unchanged.
- No surprise refactors. A large refactor or a sweeping style change
  (renaming across crates, splitting a big file, reformatting) starts as
  an issue the maintainer has agreed to, and lands in small steps. A
  refactor commit only moves or renames: it changes no behaviour, the
  golden renders stay bit-identical, and each symbol keeps its flash
  bank.
  Every change is tested on the hardware by one person, so a diff has to
  be reviewable at a glance, and a move mixed with a fix hides the fix.
- Every source file carries the copyright and SPDX header
  (`just headers` writes it).
- A decision that constrains future work gets an ADR in `docs/adr/`,
  from `docs/adr/0000-template.md`, with a row in `docs/adr/README.md`.
  An accepted ADR is never edited: a new one supersedes it.
- Bank 1 of the firmware is frozen: new features go to bank 2, and
  `just check` holds each build to its budget.
- `just check` passes: tests, clippy with `-D warnings`, `cargo fmt`,
  the header and export scans, the file-size, name and lint ratchets, and the
  firmware builds. CI runs it a part a job: the file-size check with the
  tools' tests and the lint ratchets with clippy on every push and pull
  request, the name ratchet (`just idents`) nightly with the bench and
  release builds, so run `just idents` yourself before a pull request.

### Splitting a big file

1. Agree the split in an issue first: which items go where.
2. Move code in its own commit, with no edits beyond the `mod` and `use`
   lines the move needs. Renames and fixes come in later commits.
3. Prefer child modules (`ui/mod.rs` gaining `ui/pages.rs`) over moving
   items to a distant module, and keep public paths with `pub use`.
4. Watch the flash banks. `chimera-stm32/build.rs` places code in bank 2
   by matching mangled symbol names, and those include the module path
   (`.text.*12chimera_core2ui4walk15machine_edit_in`). An `impl` block's
   symbols carry the module it sits in. Moving code to another module can
   therefore move it from bank 2 to bank 1, or the other way. Bank 1 is
   frozen. Before moving anything, grep `build.rs` and the Justfile's
   `check-door-placed` for the module's path, and carry every pattern
   that names it to the new path in the same commit.
5. `just check` holds the result: the bank-1 and bank-2 budgets, the door
   checks and the door placement catch most moves between banks, and the
   goldens catch a change in behaviour. Lower the file's line in
   `tools/file-size-allowlist.txt` (`FILE_SIZE_LOWER=1 just file-size`),
   and split its line in `tools/idents-baseline.txt`, and in each lint
   baseline that lists it (`tools/*-baseline.txt`, ADR 0348), between
   the old and new files, each total unchanged. Each symbol keeps its
   flash bank.
