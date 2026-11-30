<!-- Copyright (C) 2026 Joe Giralt -->
<!-- SPDX-License-Identifier: GPL-3.0-or-later -->

# 0349. The export retires, its scan stays

- **Status:** Accepted (2026-11-30)
- **Deciders:** owner
- **Supersedes in part:** ADR 0330 (§ 3, the public tree is an export,
  and § 8, its path rewrite and scan of `docs/superpowers/`), ADR 0339 (the
  export in § 1–2, where § 7 keeps the CI workflow, and what its
  Consequences say the export drops) and ADR 0346 (§ 4, the references
  rewritten in the export, and its consequence on tracker links)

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
   tools/oss_export.py scan <dir>`, with the same deny list and its old
   rules. In a checkout it reads:
   - every blob of HEAD and of the index, whatever the worktree holds;
   - the worktree's copy of a tracked file where it differs;
   - the untracked files git lists as not ignored.

   git runs without the caller's `GIT_*` variables and without replace
   refs, so it reads the tree named and the objects a push would send.

   A directory that is not a checkout (an archive's tree) is read whole. A
   symlink is read as its target's text; the link itself is not followed.
   File names go through the same rules as a line of text. The scan fails
   on a blob that cannot be read whole, on a worktree file that is there
   and cannot be read, on an untracked file git lists that is not there,
   on git missing or failing, and on reading nothing at all. A tracked file
   missing from the worktree is no failure: its blob is read. A folder git
   cannot open is not listed by git, which could not add it either.
3. **New rules,** for what the export dropped or rewrote: a file at one of
   its private paths (the browser editor's build output aside, which is not
   in this repo), and in a `.md` file a claude.ai artifact page or a path
   into private notes. A home path, which the export rewrote, was a rule
   already and now fails.
   **Not checked, though the export did them:** the plans' agent banner and
   attribution rule, links into the private tracker, and bare `#N`s.
   References are written by hand as ADR 0346 § 5 says.
4. **The file keeps its name,** which CI and the working notes call.
5. **CI runs `scan . --no-deny`,** and `just check-tools` runs the scan
   too, with the deny list where there is one.

## Alternatives considered
- **Keep the export unused.** Rejected: its tracker rewrite is wrong here,
  and CI spent a step on a tree nobody publishes.
- **Remove the scan too.** Rejected: GitHub's own checks do not know the
  deny list, home paths, audio and bank data or the private paths.
- **Rename it `scan.py`.** Rejected for now: it would break the command in
  use for no change in what runs.
- **Read the worktree only.** Rejected: a leak that is committed but
  deleted, edited clean or not checked out would read as clean.
- **Scan tracked files only.** Rejected: a leak in a new file is caught
  before `git add`.

## Consequences
- **History is not read.** The scan sees HEAD, not the commits before it: a
  leak committed and then removed in the same branch passes, and is
  published. Nor are commit messages, author and committer identities, tags
  or other branches read. CI runs after the push, so the scan before it is
  the one that can stop a leak.
- Also not read: ignored files that are not tracked, submodules, nested
  repos, and text that is not UTF-8 beyond its printable ASCII runs.
- A private path or a home path fails the check where the export dropped or
  rewrote it.
- A stray file git does not ignore (an `.mp3` left at the root) fails
  `just check-tools` until it is ignored or removed. A leak staged away but
  still in HEAD fails until the removal is committed.
- The deny list is never on CI, as before: that rule runs only on a machine
  that has it.

## Sources
- chimera#15; ADR 0330, 0339, 0346
- `tools/oss_export.py`, `tools/test_oss_export.py`
