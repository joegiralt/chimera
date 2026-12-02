# Copyright (C) 2026 Joe Giralt
# SPDX-License-Identifier: GPL-3.0-or-later

"""File size limits for Rust (ADR 0342), standard library only.

    python3 -I tools/file_size.py

Every tracked .rs file, source and test alike: over 1,000 lines is a
warning (the soft limit), over 2,000 fails (the hard limit): split it.
"""

import pathlib
import subprocess
import sys

ROOT = pathlib.Path(__file__).resolve().parent.parent
SOFT = 1000
HARD = 2000


def judge(counts):
    """(warnings, errors) for `counts` ({path: lines})."""
    warnings, errors = [], []
    for path, lines in sorted(counts.items(), key=lambda row: (-row[1], row[0])):
        if lines > HARD:
            errors.append(f"{path}: {lines} lines, over the {HARD:,}-line hard limit: split it (CONTRIBUTING.md, Code rules)")
        elif lines > SOFT:
            warnings.append(f"{path}: {lines} lines, over the {SOFT:,}-line soft limit")
    return warnings, errors


def main():
    listing = subprocess.run(
        ["git", "-C", str(ROOT), "ls-files", "-z", "--", "*.rs"],
        check=True, capture_output=True, text=True,
    ).stdout
    counts = {}
    for path in filter(None, listing.split("\0")):
        with open(ROOT / path, "rb") as source:
            counts[path] = sum(1 for _ in source)
    warnings, errors = judge(counts)
    for warning in warnings:
        print(f"warning: {warning}")
    for error in errors:
        print(f"error: {error}", file=sys.stderr)
    print(f"file size: {len(warnings)} files over {SOFT:,} lines")
    return 1 if errors else 0


if __name__ == "__main__":
    sys.exit(main())
