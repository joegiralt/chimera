<!-- Copyright (C) 2026 Joe Giralt -->
<!-- SPDX-License-Identifier: GPL-3.0-or-later -->

# Contributing to Chimera

## What goes where

- [joegiralt/chimera](https://github.com/joegiralt/chimera) holds all the
  firmware code: the shared engine and every hardware port.
- [chimera-releases](https://github.com/joegiralt/chimera-releases) is the
  PreenFM3's user side: the editor, the site, the manual and the
  downloads. It has its own `CONTRIBUTING.md`.

An issue goes in the repository its fix would land in
([ADR 0346](docs/adr/0346-the-public-repo-takes-the-issues-and-old-numbers-read-private.md)).

## Pull requests

Chimera is read-only for now. It takes no outside pull requests until a
contributor licence agreement (CLA) is in place, before 1.0
([ADR 0339](docs/adr/0339-the-code-gets-its-own-public-repo.md) § 6); what
it has to grant is in
[ADR 0271](docs/adr/0271-open-everything-under-gplv3-at-1-0.md) § 4. The
agreement itself has not been chosen, so there is none to sign. Every
change is still tested on the hardware by one person.

You are free to fork it and change it under the GPL (`LICENSE`).

The pull requests here work like this:

- The body closes each issue it resolves with `Closes
  joegiralt/chimera#123`: GitHub does not read the short `chimera#123`.
- It says what changed, how it was checked and what review found.
- Commit messages are short and plain, with no `fix:`-style prefixes.
- `just check` passes first, and so does `just idents`, which it includes.
- Nothing private goes in: `python3 -I tools/oss_export.py scan .
  --no-deny` fails on emails, keys, home paths, audio and patch banks, and
  CI runs it.

## Issues

- Firmware bugs go in
  [joegiralt/chimera](https://github.com/joegiralt/chimera/issues); the
  PreenFM3's editor, site, manual and downloads in
  [chimera-releases](https://github.com/joegiralt/chimera-releases/issues).
- If you play Chimera rather than work on it, file in chimera-releases.
  An issue there that turns out to be in the firmware is transferred to
  joegiralt/chimera.
- A platform label says which machine: `preenfm3`, `blackbox` (1010
  Blackbox) or `kick` (Behringer KICK), or none for the shared engine.
- Every issue carries one of `bug` (something is broken), `enhancement`
  (makes an existing feature better) or `feature` (something that doesn't
  exist yet). Epics, questions and owed hardware checks carry none.
- Cite an issue as `chimera#123`, `chimera-releases#123` or by URL, never
  a bare `#123`. A `private #123` in the code is from the private tracker
  used before 2026-11-28 (`docs/private-issues.md`).

A bug report helps most with:

- the firmware version, from SETTINGS › SYSTEM › ABOUT;
- the steps that trigger the bug;
- what you expected, and what happened instead;
- a photo, screenshot or short recording, if you can.

## Building

`README.md` lists the tools to install and the common commands. Without
hardware, `just desktop` runs the simulator; `just test` runs the host
tests and `just firmware` builds the PreenFM3's image. `just check` runs
everything before a pull request and takes a while.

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
  a rename. A renamed or moved file carries its line to the new path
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
  the header check and the secrets scan, the file-size, name and lint
  ratchets, and the firmware builds. CI runs it a part a job: the file-size check with the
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

## Adding a hardware port

Every port lives in this repository, beside the PreenFM3's
([ADR 0346](docs/adr/0346-the-public-repo-takes-the-issues-and-old-numbers-read-private.md)
§ 2).

1. Open an issue (`feature`, with a platform label for the machine) and
   agree the shape there first, as for any large change. Decisions that
   constrain later work get an ADR.
2. Shared code is `chimera-engine` (what the audio runs) and
   `chimera-core` (UI, console, parameters), both `no_std`. They reach the
   hardware through `chimera-hal`'s traits: `Controls`, `ChimeraDisplay`,
   `Link`, `Store` and `Files`. `chimera-desktop` implements them for the
   host, and `chimera-board` with `chimera-stm32` for the PreenFM3. A port
   adds its own crates next to those.
3. `chimera-hal` still holds the PreenFM3's sizes as constants
   (`SCREEN_WIDTH`, `NUM_ENCODERS`, `NUM_BUTTONS`), as does some of the UI.
   Moving one is a refactor of shared code: move-only, the goldens
   bit-identical, and the PreenFM3's bank budgets still met.
4. A new crate goes in the workspace's `members`, takes
   `lints.workspace = true`, and has headers (`just headers`). Its builds,
   tests and clippy runs go in the Justfile's `check` parts, which are
   what CI runs.
5. The machine's downloads, manual, editor and site go in a releases
   repository of its own, with its own version numbers. The commit a
   release was built from is tagged here as `<machine>-v<version>`
   (`preenfm3-v0.4.0`)
   ([ADR 0339](docs/adr/0339-the-code-gets-its-own-public-repo.md) § 3).
