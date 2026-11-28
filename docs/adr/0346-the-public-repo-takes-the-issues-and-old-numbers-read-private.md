<!-- Copyright (C) 2026 Joe Giralt -->
<!-- SPDX-License-Identifier: GPL-3.0-or-later -->

# 0346. The public repo takes the issues, and the old numbers read `private #nnn`

- **Status:** Accepted (2026-11-28)
- **Deciders:** owner
- **Supersedes in part:** ADR 0339 (§ 4, development moves after 0.4;
  § 5, the tracker stays private). The rest of 0339 stands.

## Context
ADR 0339 put the code in a public repo, `joegiralt/chimera`, but kept the
tracker in `chimera-private` and the public repo's Issues off, because the
tree's bare `#nnn` numbers are the private tracker's and a second numbering
beside them would collide. Development was to move only after 0.4.

On 2026-11-28 the owner decided that everything moves to the public repos
now. Issues open on the public repo, so the collision 0339 avoided has to
be resolved in the text: a reader of the public tree must be able to tell
an old private number from a new public one.

## Decision
1. **Everything moves to the public repos.** Development moves to
   `joegiralt/chimera` now, and its Issues are turned on. `chimera-private`
   takes no new work and is archived when 0.4.1 ships.
2. **The repo split.**
   - `joegiralt/chimera` holds all the firmware code: the shared engine and
     every hardware port (the PreenFM3 crates now, the 1010 Blackbox
     later). A code issue carries the platform label `preenfm3` or
     `blackbox`, or none for the shared engine.
   - `joegiralt/chimera-releases` is the PreenFM3 user side: the editor, the
     site, the manual and the downloads. A `chimera-blackbox-releases` does
     the same for the Blackbox later.
3. **Where bugs go:** to the repo the fixing pull request would be made
   against. Users file in their hardware's releases repo; an issue there
   that turns out to be in the code is transferred to `joegiralt/chimera`.
4. **Old references are rewritten in the export.** A bare `#nnn` in the
   tree (and `(#nnn)` in prose) is the private tracker's. `just oss-export`
   (`tools/oss_export.py`) writes it `private #nnn` in the public tree, and
   after "issue", "PR", "pull request" or "epic" the word takes the mark
   ("private issue #162"). It marks a doc's prose (headings included, but
   not code blocks, code spans or URLs) and code's comments, never code's
   strings, which builds and tests read.
   It leaves alone what is already marked (`private #nnn`, "private issue
   #nnn"), `chimera#N`, colours, Rust attributes, format strings, numbers
   that are not issues (a TX81Z bank's voice, a MidiVerb II preset, a patch
   sheet's or a paper's number), third-party code under `vendor/`, test
   fixtures, and the mapping table. `just oss-export`'s `refs` step reports
   what is left bare.
5. **New references** are `chimera#N` or a full URL.
6. **A mapping table,** `docs/private-issues.md`, maps old private numbers to
   the public issues they became, a row each as issues are imported. The
   export never rewrites it.
7. **Published commit messages keep their numbers.** Commits already in the
   public repo cannot change; a `#nnn` in one is the private tracker's, as
   it was when written.

## Alternatives considered
- **Keep the tracker private (ADR 0339 § 5).** Rejected by the owner: with
  development public, its issues belong beside it.
- **Rewrite the private tree itself.** Rejected: 4,000-odd edits across
  1,000 files for no gain in a repo that is archived at 0.4.1; the export
  does it on the way out, and the private tree keeps its own numbering.
- **Renumber: import every private issue first and rewrite each `#nnn` to
  its new number.** Rejected for now: the import is gradual, and the
  mapping table records each one as it lands.
- **Leave bare numbers as they are.** Rejected: once the public repo has
  issues of its own, a bare `#123` there links to the wrong one.

## Consequences
- The public repo's README, CONTRIBUTING and exported `CLAUDE.md` name its
  own tracker and the where-bugs-go rule. The no-outside-pull-requests rule
  before a contributor agreement (ADR 0330 § 2, 0339 § 6) stands.
- Until the private tree is archived, the export still turns
  `github.com/joegiralt/chimera/issues/N` links and `joegiralt/chimera#N`
  into "private issue #N" (ADR 0339 § 2), since in this tree they were
  written for the private tracker. A new reference written here therefore
  reads `chimera#N`, which the export keeps.
- A bare `#nnn` in a code string or a code block stays bare in
  the public tree; `refs` counts them, and they get fixed by hand where
  they matter.
- GitHub links a bare `#nnn` in a published commit message to the public
  repo's issue of that number; that cannot be helped.

## Sources
- ADR 0330, 0339
- `tools/oss_export.py`, `tools/test_oss_export.py`, `docs/private-issues.md`
