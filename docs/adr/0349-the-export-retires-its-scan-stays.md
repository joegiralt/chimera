<!-- Copyright (C) 2026 Joe Giralt -->
<!-- SPDX-License-Identifier: GPL-3.0-or-later -->

# 0349. The export retires, its scan stays

- **Status:** Proposed
- **Deciders:** owner
- **Supersedes in part:** ADR 0330 (§ 3, the public tree is an export),
  ADR 0339 (§ 1–2, the export's tree and its plain-text tracker links; § 7,
  where the CI workflow is kept) and ADR 0346 (§ 4, the references rewritten
  in the export, and its consequence on tracker links)

## Context
`tools/oss_export.py` made this tree from the private repo (ADR 0330,
0339, 0346). Development is here now (ADR 0346 § 1), so the export does not
run again, but it was still in the tree, and CI ran it on every push and
pull request. One of its rewrites turns `joegiralt/chimera#N` into "private
issue #N", which is wrong for this repo's own issues. CI's scan also read
the export's output, so a home path or a private file in the tree was
rewritten or dropped before the scan could see it (chimera#15).

## Decision
1. **The export is removed:** `oss_export.py`'s `export` and `refs`
   commands, every rewrite they made (tracker links, bare references to
   `private #nnn`, home paths, private pages and notes, the plans' banners,
   the MIT-era records), the `tools/oss-root/` overlay, `just oss-export`
   and their tests. The results stay as they are in the tree.
2. **The scan stays, over this repo itself:** `python3 -I
   tools/oss_export.py scan <dir>`, with the same rules and deny list. In a
   checkout it reads the files git tracks or would add, so the ignored ones
   and `.git` are not read. CI runs `scan . --no-deny`; `just check-tools`
   runs it too, with the deny list where there is one.
3. **What the export left out or rewrote, the scan now fails:** a file at
   one of the export's private paths, a home path anywhere, and a private
   claude.ai page or private-note path in a `.md` file.
4. **The file keeps its name,** which CI and the working notes call.
5. **References are written by hand** as ADR 0346 § 5 says. Nothing
   rewrites or counts bare `#N`s.

## Alternatives considered
- **Keep the export unused.** Rejected: its tracker rewrite is wrong here,
  and CI spent a step on a tree nobody publishes.
- **Remove the scan too.** Rejected: GitHub's own checks do not know the
  deny list, home paths, audio and bank data or the private paths.
- **Rename it `scan.py`.** Rejected for now: it would break the command in
  use for no change in what runs.
- **Scan tracked files only.** Rejected: a leak in a new file is caught
  before `git add`.

## Consequences
- A leak now fails the check where the export would have hidden it.
- A stray file git does not ignore (an `.mp3` left at the root) fails
  `just check-tools` until it is ignored or removed.
- The deny list is never on CI, as before: that rule runs only on a machine
  that has it.

## Sources
- chimera#15; ADR 0330, 0339, 0346
- `tools/oss_export.py`, `tools/test_oss_export.py`
