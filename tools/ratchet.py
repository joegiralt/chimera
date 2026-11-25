# Copyright (C) 2026 Joe Giralt
# SPDX-License-Identifier: GPL-3.0-or-later

"""The ratchet lists' shared rules (ADR 0342), standard library only:
tools/file-size-allowlist.txt and tools/idents-baseline.txt against the
merge base, and the renames a lowering follows. Imported by file_size.py
and idents.py; not run on its own.

The base is the merge base of HEAD and the base ref: `$CHIMERA_RATCHET_BASE`
if set (CI sets it to the pull request's target), else `git config
chimera.ratchetBase` (set it to an integration branch, `origin/0.4` while
0.4 is open), else `origin/HEAD`, the remote's default branch. A list
absent at the base is new: nothing to compare. A base ref that can't be
found skips the comparison with a note, and fails it under CI (`CI` 1 or true),
where a skip would pass every list unchecked.
"""

import os
import pathlib
import subprocess

ROOT = pathlib.Path(__file__).resolve().parent.parent


def switch(name):
    """True only for `1` or `true` (any case): `0`, `no` and empty are off."""
    return os.environ.get(name, "").strip().lower() in ("1", "true")


def git(*args):
    """git's stdout, or None if it failed."""
    done = subprocess.run(["git", "-C", str(ROOT), *args], capture_output=True, text=True)
    return done.stdout if done.returncode == 0 else None


def base_ref():
    configured = (git("config", "--get", "chimera.ratchetBase") or "").strip()
    return os.environ.get("CHIMERA_RATCHET_BASE") or configured or "origin/HEAD"


def merge_base():
    found = git("merge-base", "HEAD", base_ref())
    return found.strip() if found else None


def text_at(base, path):
    """`path`'s text at commit `base` (relative to the repo), or None."""
    if base is None:
        return None
    return git("show", f"{base}:{path}")


def renames(base):
    """{new path: old path} from `git diff -M` between `base` (HEAD if
    None) and the working tree."""
    listing = git("diff", "-M", "--name-status", base or "HEAD")
    moved = {}
    for row in (listing or "").splitlines():
        fields = row.split("\t")
        if fields[0].startswith("R") and len(fields) == 3:
            moved[fields[2]] = fields[1]
    return moved


def follow(allowed, moved):
    """`allowed` with each renamed path's line carried to its new path."""
    new_of = {old: new for new, old in moved.items()}
    return {new_of.get(path, path): line for path, line in allowed.items()}


def compare(base, head, moved, allow_new, what):
    """Why `head` loosens `base` ({path: line} each), a line a problem: a
    line rose, the total rose, or a new path came without a matching drop.
    A renamed path (`moved`, new to old) carries its old line. With
    `allow_new` false, any new path fails."""
    errors = []
    carried = {new: base[old] for new, old in moved.items() if old in base and new not in base}
    fresh = 0
    for path, line in sorted(head.items()):
        before = base.get(path, carried.get(path))
        if before is None:
            fresh += line
            if not allow_new:
                errors.append(f"{what}: {path} is new on the list (base has none): split the file instead")
        elif line > before:
            errors.append(f"{what}: {path} rose from {before} to {line} since the merge base")
    new_of = {old: new for new, old in moved.items()}
    after = {path: head.get(new_of.get(path, path), head.get(path, 0)) for path in base}
    freed = sum(line - after[path] for path, line in base.items() if after[path] < line)
    if allow_new and fresh > freed:
        errors.append(f"{what}: {fresh} on new paths, only {freed} dropped elsewhere: a new line needs a matching drop")
    if sum(head.values()) > sum(base.values()):
        errors.append(f"{what}: the total rose from {sum(base.values())} to {sum(head.values())} since the merge base")
    return errors


def against_base(relative, head, load, allow_new, what):
    """`compare` of the list file `relative` (as `load` reads it) at the
    merge base with `head`; ([], note) when there is no base to compare."""
    base = merge_base()
    if base is None:
        why = f"{what}: no merge base with {base_ref()}"
        if switch("CI"):
            return [f"{why}: CI must compare (fetch-depth 0, CHIMERA_RATCHET_BASE)"], None
        return [], f"{why}, base comparison skipped"
    text = text_at(base, relative)
    if text is None:
        return [], f"{what}: not at the merge base (a new list), nothing to compare"
    return compare(load(text), head, renames(base), allow_new, what), None
