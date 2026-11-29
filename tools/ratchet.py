# Copyright (C) 2026 Joe Giralt
# SPDX-License-Identifier: GPL-3.0-or-later

"""The ratchet lists' shared rules (ADR 0342), standard library only:
tools/file-size-allowlist.txt and the clippy baselines (idents' and
lint_ratchet.py's) against the merge base, the renames a lowering
follows, and the per-file counting both clippy ratchets share. Imported
by file_size.py, idents.py and lint_ratchet.py; not run on its own.

The base is the merge base of HEAD and the base ref: `$CHIMERA_RATCHET_BASE`
if set (CI sets it to the pull request's target), else `git config
chimera.ratchetBase` (set it to an integration branch, `origin/0.4` while
0.4 is open), else `origin/HEAD`, the remote's default branch. A list
absent at the base is new: nothing to compare. A base ref that can't be
found skips the comparison with a note, and fails it under CI (`CI` 1 or true),
where a skip would pass every list unchecked.
"""

import json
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


def compare(base, head, moved, allow_new, what, new_hint="split the file instead"):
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
                errors.append(f"{what}: {path} is new on the list (base has none): {new_hint}")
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


def against_base(relative, head, load, allow_new, what, new_hint="split the file instead"):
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
    return compare(load(text), head, renames(base), allow_new, what, new_hint), None


def findings(messages, codes, skip=None):
    """{(path, line, column)} of each place one of `codes` flags in clippy's
    JSON lines (`--message-format=json`), workspace files only, each place
    once; `skip(text)` (a span's first text line) leaves a place out."""
    places = set()
    for raw in messages:
        raw = raw.strip()
        if not raw.startswith("{"):
            continue
        record = json.loads(raw)
        message = record.get("message") if record.get("reason") == "compiler-message" else None
        if not message or (message.get("code") or {}).get("code") not in codes:
            continue
        for span in message["spans"]:
            if not span["is_primary"] or os.path.isabs(span["file_name"]):
                continue
            if skip and skip(span["text"][0]):
                continue
            places.add((os.path.normpath(span["file_name"]), span["line_start"], span["column_start"]))
    return places


def per_file(places):
    counts = {}
    for path, _, _ in places:
        counts[path] = counts.get(path, 0) + 1
    return counts


def load(text):
    """{path: count} from a baseline: `<path> <count>` a line, `#` comments."""
    allowed = {}
    for number, raw in enumerate(text.splitlines(), 1):
        line = raw.partition("#")[0].strip()
        if not line:
            continue
        fields = line.split()
        if len(fields) != 2 or not fields[1].isdigit():
            raise ValueError(f"line {number}: want `<path> <count>`: {raw!r}")
        if fields[0] in allowed:
            raise ValueError(f"line {number}: {fields[0]} twice")
        allowed[fields[0]] = int(fields[1])
    return allowed


def judge(counts, allowed, what, hint):
    """Why `counts` breaks the ratchet `allowed`, a line a file: `what` names
    the counted thing, `hint` says what to do instead."""
    errors = []
    for path in sorted(set(counts) | set(allowed)):
        count, limit = counts.get(path, 0), allowed.get(path, 0)
        if count > limit:
            errors.append(f"{path}: {count} {what}, {limit} allowed: {hint}")
        elif count < limit:
            errors.append(f"{path}: {count} {what}, under its baseline line of {limit}: lower it")
    return errors


def lowered(counts, allowed, moved=None):
    """`allowed` lowered to `counts`, files at zero dropped; never raised. A
    renamed file (`moved`, new path to old) carries its line."""
    allowed = follow(allowed, moved or {})
    kept = {path: min(limit, counts.get(path, 0)) for path, limit in allowed.items()}
    return {path: count for path, count in kept.items() if count}
