# Copyright (C) 2026 Joe Giralt
# SPDX-License-Identifier: GPL-3.0-or-later

"""File size limits for Rust (ADR 0342), standard library only.

    python3 -I tools/file_size.py [ALLOWLIST]

Every tracked .rs file, source and test alike: over 1,000 lines is a
warning (the soft limit), over 2,000 fails (the hard limit) unless the file
is on tools/file-size-allowlist.txt. The allowlist is a ratchet: a listed
file may not grow past its line, a listed file that shrank must lower it,
and a listed file back under 2,000 lines (or gone) must leave the list.
`FILE_SIZE_LOWER=1` rewrites the list to match the files as they are, which
lowers and removes lines but never raises one or adds a file; a file `git
diff -M` sees renamed carries its line to the new path. The list is also
held to its merge-base copy (tools/ratchet.py): no line or total rises, and
no path appears but a rename's.
"""

import importlib.util
import pathlib
import subprocess
import sys

ROOT = pathlib.Path(__file__).resolve().parent.parent
_spec = importlib.util.spec_from_file_location("ratchet", pathlib.Path(__file__).with_name("ratchet.py"))
ratchet = importlib.util.module_from_spec(_spec)
_spec.loader.exec_module(ratchet)
ALLOWLIST = ROOT / "tools" / "file-size-allowlist.txt"
SOFT = 1000
HARD = 2000
HEADER = (
    "# Rust files over the 2,000-line hard limit (ADR 0342), each at its line\n"
    "# count: a ratchet that only goes down. `just check` fails if one grows, if\n"
    "# one shrank and its line was not lowered, or if one is back under 2,000\n"
    "# and still listed (`FILE_SIZE_LOWER=1 just file-size` lowers and drops).\n"
    "# Never add a file: split it (CONTRIBUTING.md, Code rules).\n"
)


def load(text):
    """{path: lines} from the allowlist: `<path> <lines>` a line, `#` comments."""
    allowed = {}
    for number, raw in enumerate(text.splitlines(), 1):
        line = raw.partition("#")[0].strip()
        if not line:
            continue
        fields = line.split()
        if len(fields) != 2 or not fields[1].isdigit():
            raise ValueError(f"line {number}: want `<path> <lines>`: {raw!r}")
        if fields[0] in allowed:
            raise ValueError(f"line {number}: {fields[0]} twice")
        allowed[fields[0]] = int(fields[1])
    return allowed


def dump(allowed):
    """The allowlist's text for `allowed`, largest first."""
    rows = sorted(allowed.items(), key=lambda row: (-row[1], row[0]))
    return HEADER + "".join(f"{path} {lines}\n" for path, lines in rows)


def judge(counts, allowed):
    """(warnings, errors) for `counts` ({path: lines}) against `allowed`."""
    warnings, errors = [], []
    for path, lines in sorted(counts.items(), key=lambda row: (-row[1], row[0])):
        limit = allowed.get(path)
        if lines > HARD and limit is None:
            errors.append(f"{path}: {lines} lines, over the {HARD:,}-line hard limit: split it (CONTRIBUTING.md, Code rules)")
        elif limit is not None and lines > limit:
            errors.append(f"{path}: {lines} lines, grown past its allowlist line of {limit}: the count only goes down")
        elif limit is not None and lines <= HARD:
            errors.append(f"{path}: {lines} lines, back under {HARD:,}: remove its allowlist line")
        elif limit is not None and lines < limit:
            errors.append(f"{path}: {lines} lines, under its allowlist line of {limit}: lower it")
        elif limit is not None:
            warnings.append(f"{path}: {lines} lines, allowlisted over the {HARD:,}-line hard limit: split it")
        elif lines > SOFT:
            warnings.append(f"{path}: {lines} lines, over the {SOFT:,}-line soft limit")
    for path in sorted(set(allowed) - set(counts)):
        errors.append(f"{path}: listed but gone: remove its allowlist line (a rename carries it: FILE_SIZE_LOWER=1)")
    return warnings, errors


def lowered(counts, allowed, moved=None):
    """`allowed` with each line lowered to its file's count, files under the
    hard limit or gone dropped; never raised. A renamed file (`moved`, new
    path to old) carries its line."""
    allowed = ratchet.follow(allowed, moved or {})
    return {
        path: min(limit, counts[path])
        for path, limit in allowed.items()
        if path in counts and counts[path] > HARD
    }


def tracked_rust_files():
    listing = subprocess.run(
        ["git", "-C", str(ROOT), "ls-files", "-z", "--", "*.rs"],
        check=True, capture_output=True, text=True,
    ).stdout
    return [path for path in listing.split("\0") if path]


def count_lines(path):
    with open(ROOT / path, "rb") as source:
        return sum(1 for _ in source)


def main(argv):
    if len(argv) > 2:
        print(__doc__, file=sys.stderr)
        return 2
    allowlist = pathlib.Path(argv[1]) if len(argv) == 2 else ALLOWLIST
    allowed = load(allowlist.read_text())
    counts = {path: count_lines(path) for path in tracked_rust_files()}
    if ratchet.switch("FILE_SIZE_LOWER"):
        allowed = lowered(counts, allowed, ratchet.renames(ratchet.merge_base()))
        allowlist.write_text(dump(allowed))
    warnings, errors = judge(counts, allowed)
    if allowlist == ALLOWLIST:
        loosened, note = ratchet.against_base("tools/file-size-allowlist.txt", allowed, load, False, "file-size allowlist")
        errors += loosened
        if note:
            print(note)
    for warning in warnings:
        print(f"warning: {warning}")
    for error in errors:
        print(f"error: {error}", file=sys.stderr)
    soft = sum(1 for lines in counts.values() if SOFT < lines <= HARD)
    print(f"file size: {soft} files over {SOFT:,} lines, {len(allowed)} allowlisted over {HARD:,}")
    return 1 if errors else 0


if __name__ == "__main__":
    sys.exit(main(sys.argv))
