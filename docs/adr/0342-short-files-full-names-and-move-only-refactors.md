<!-- Copyright (C) 2026 Joe Giralt -->
<!-- SPDX-License-Identifier: GPL-3.0-or-later -->

# 0342. Short files, full names and move-only refactors

- **Status:** Accepted (2026-11-25)
- **Deciders:** owner

## Context
Chimera's source opens with 0.4 (ADR 0330, ADR 0339), and outside
contributors will read it and copy its habits. Code should be neat and
organised, to be read by people and by robots. Today it is not
everywhere: 15 `.rs` files are over 2,000 lines (`chimera-core/src/ui/mod.rs`
is 4,847, "library territory"), 86 more are over 1,000, and single-letter
names are common in the DSP and the tests (44,823 under clippy's
`min_ident_chars`, below). Rules with no check drift; a check that fails
on day one for old code gets switched off. The owner decided the rules on
2026-11-25.

## Decision
1. **File size.** A `.rs` file aims to stay under 1,000 lines (the soft
   limit) and may not pass 2,000 (the hard limit): past it, the file is
   split. `tools/file_size.py` (`just file-size`, in `check-tools`) warns
   for every tracked `.rs` file over 1,000 lines and fails for one over
   2,000 that is not on `tools/file-size-allowlist.txt`. The allowlist
   holds today's 15 at their line counts and is a ratchet: a listed file
   that grows fails; one that shrank fails until its line is lowered; one
   back under 2,000, or gone, fails until its line is removed.
   `FILE_SIZE_LOWER=1` lowers and drops lines, never raises or adds one.
   Test files are held to the same limits and the same list: a 3,500-line
   test is as hard to read as a 3,500-line module, and a separate
   allowance would only move the drift there.
2. **No single-letter names.** A name says what it holds, loop indices
   included: `idx`, `voice_idx`, `row`, never `i` or `j`. Allowed: `x`
   and `y` only for screen coordinates and DSP samples; anywhere else,
   name it (owner, 2026-11-25). They are all of clippy.toml's
   `allowed-idents-below-min-chars`, replacing clippy's default `i`,
   `j`, `x`, `y`, `z`, `w`, `n`; clippy cannot see the scope of `x`
   and `y`, so review holds it. Also allowed: `_`, generic and lifetime
   parameters (which `min_ident_chars` never flags), and a closure's
   parameters when its body follows the head on the same line
   (`.map(|v| v * 2)`; a body on the next line or an unclosed `{` block
   does not count).
   `just idents` (run by `just clippy`; nightly in the public CI) runs
   clippy with `-W clippy::min_ident_chars
   --message-format=json-diagnostic-short` over the host
   crates, bank 2's proxies (`bank2,test-support`), the ORBIT firmware,
   every bench area at once and the jump stub, in its own target
   directory, each run's records to a file of its own, parsed only once
   every run has passed (so `IDENTS_LOWER=1` never lowers from part of
   them); `tools/idents.py` drops the one-line closures' parameters,
   counts each place once and holds each file to
   `tools/idents-baseline.txt` under the same ratchet as the allowlist.
   A file not listed may have none, and an `allow` or `expect` of the
   lint anywhere in the source fails.

   **The lists against the merge base.** `tools/ratchet.py` compares
   both lists with their copies at the merge base of HEAD and a base
   ref: `CHIMERA_RATCHET_BASE` (the public CI sets the pull request's
   target, else the branch run, with the full history), else `git
   config chimera.ratchetBase` (an integration branch such as
   `origin/0.4`), else `origin/HEAD`. No line and no total may rise; a new path
   on the baseline needs a matching drop, and none may join the
   allowlist. A renamed file (`git diff -M`) carries its line, and the
   `*_LOWER` switches follow renames. They are on only for `1` or `true`.
   A list absent at the merge base is new, with nothing to compare. A
   base ref that can't be found skips the comparison with a note
   locally, and fails it under CI (`CI` 1 or true). The CI's cargo-free tools
   job runs this comparison for both lists and the bypass scan
   (`tools/idents.py --static`) on every push; the clippy count runs
   nightly.

   **A rule change recounts once.** Taking an allowed name away (as the
   owner did with `i` and `j` on 2026-11-25) counts today's uses: a rise
   from old names newly counted, not new code. `IDENTS_RECOUNT=1 just
   idents` writes the counts as they are: the rule change and its
   recount, alone, in a `baseline: …` commit. This PR's recount passes because the list is new at its merge
   base. A later one fails the merge-base check, so it must be its own
   pull request, or the first commit of one, with the rule change in
   its ADR: the maintainer reads its diff and checks the pull request
   with `CHIMERA_RATCHET_BASE` set to the recount commit, which then
   still holds every later commit to the ratchet. The maintainer refuses
   a recount after other commits, since that base would hide them.
3. **Rust conventions.** The Rust API Guidelines and the standard naming
   (RFC 430) hold. Type-driven development stays the core rule (CLAUDE.md):
   for a single maintainer, heavy typing removes whole classes of bugs.
4. **Move-only refactors, issue first.** A large refactor or a sweeping
   style change needs an issue agreed with the maintainer first and lands
   in small steps. A refactor commit changes no behaviour: the goldens
   stay bit-identical and each symbol keeps its flash bank. Neither
   ratchet forces anyone to fix old code; they only stop it growing.
5. **The bank trap.** `chimera-stm32/build.rs` places code in bank 2 by
   matching v0-mangled section names, which carry module paths (an `impl`
   block's carry the module it sits in). Moving code between modules can
   move it between banks, and bank 1 is frozen (ADR 0198).
   `CONTRIBUTING.md`'s split guide says to grep `build.rs` and
   `check-door-placed` for a module's path and carry every pattern with a
   move. The existing checks catch most such moves: bank 1 growing past
   its line by 64 B, or shrinking by 1 KB, fails `check-bank1`; a direct
   call from bank 1 into bank 2 fails `door-check`; door code left in
   bank 1 fails `check-door-placed`. No per-symbol check is added (below).

## Alternatives considered
- **`#[expect(clippy::min_ident_chars)]` on each old site, the lint on
  in the workspace.** Exact, but it adds up to 44,823 attributes to
  the source, a sweeping change of the kind rule 4 forbids, and an
  `#[expect]` cannot exempt one-line closures.
- **A regex checker instead of clippy.** Cheaper to run, but it cannot
  tell a binding from a field access or a macro's token, and would need
  its own Rust lexer to be right. Clippy is pinned with the toolchain.
- **A separate allowance for test files.** Rejected: see rule 1.
- **A per-symbol bank check for refactors** (each function's bank before
  and after a move-only change). It needs the firmware built at the base
  and at the head (two release builds per feature set), and a match of
  symbols whose module paths the move itself changed (by leaf name and
  type, with ambiguity for same-named items). That is a day's tool and
  doubles the firmware check, so it is left until a big split is agreed;
  the budgets and door checks above cover the common case.
- **No check, rules in prose only.** Rejected: unchecked rules drift.

## Consequences
- New code meets the rules from today; old code is never forced to,
  but the counts can only go down, and a split of a big file has a
  written method.
- `just clippy` gains six clippy runs in `target/idents` (the first one
  checks the dependencies once more; later ones re-check only the
  workspace). Only the lint's records of clippy's JSON (~800 MB in all)
  reach the disk.
- Changing the toolchain can change the lint's findings; the re-measure
  that a toolchain bump already does for the bank budgets
  (`rust-toolchain.toml`) covers the baseline too.
- Code under feature sets none of the six runs enables is not scanned
  (sd-probe, usb-console alone, `walk-styles`, `master-tape` on the host).

## Sources
- Owner's rules, 2026-11-25 (file size, names, conventions, refactors).
- Rust API Guidelines: https://rust-lang.github.io/api-guidelines/
- RFC 430, naming conventions.
- Clippy `min_ident_chars` and `allowed-idents-below-min-chars`.
- ADR 0198 (bank 1 frozen), ADR 0330 and ADR 0339 (open source).
