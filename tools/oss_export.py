# Copyright (C) 2026 Joe Giralt
# SPDX-License-Identifier: GPL-3.0-or-later

"""The secrets and personal-data scan of this repo (ADR 0349): emails, tokens,
keys, home paths, hostnames, audio and bank data, private paths and the deny
list's words. Any hit fails. Standard library only.

    python3 -I tools/oss_export.py scan <dir> [--no-deny]

In a git checkout it reads the tracked files and the untracked ones git does
not ignore, else every file under <dir>. The deny list is read from outside the tree
(`$OSS_DENY_FILE` or ~/.config/chimera/oss-deny.txt). The name is from the
export that made this tree, retired by ADR 0349.
"""

import os
import pathlib
import re
import subprocess
import sys

# Never published: ledgers, reports, research notes, agent memory, build
# output, private factory data.
EXCLUDE_PREFIXES = (
    "reports/",
    "research_notes/",
    "target/",
    "tools/factory-sounds/private/",
)
EXCLUDE_DIRS = {".claude", ".superpowers"}
# Build output, and the private audit against stock (it grades someone else's firmware).
EXCLUDE_FILES = {"chimera.bin", "chimera.bk2", "chimera.map", "docs/parity.md"}
EXCLUDE_SUFFIXES = (".elf", ".bk2")


def private(path):
    """Whether `path` (repo-relative, '/'-separated) stays out."""
    parts = path.split("/")
    return (
        path.startswith(EXCLUDE_PREFIXES)
        or any(part in EXCLUDE_DIRS for part in parts)
        or path in EXCLUDE_FILES
        or path.endswith(EXCLUDE_SUFFIXES)
    )


def is_text(data):
    if b"\0" in data:
        return False
    try:
        data.decode("utf-8")
    except UnicodeDecodeError:
        return False
    return True


# Addresses that may appear: upstream authors' notices and package metadata.
EMAIL_OK = {
    "emilie.o.gillet@gmail.com",
    "oneill@pcg-random.org",
    "i@izs.me",
    "ian@cygnus.com",
    "noreply@anthropic.com",
}
EMAIL = re.compile(r"\b[A-Za-z0-9._%+-]+@[A-Za-z0-9-]+(?:\.[A-Za-z0-9-]+)*\.[A-Za-z]{2,}\b")

# Words that must never appear, one a line, from a file kept outside the
# tree: $OSS_DENY_FILE, else ~/.config/chimera/oss-deny.txt. Without one
# the scan fails unless --no-deny is given. Matched against every
# lowercased token and its pieces.
DENY_FILE = pathlib.Path.home() / ".config/chimera/oss-deny.txt"


def deny_words(path):
    p = pathlib.Path(path)
    if not p.is_file():
        return frozenset()
    lines = (l.strip().lower() for l in p.read_text(encoding="utf-8").splitlines())
    return frozenset(l for l in lines if l and not l.startswith("#"))


def require_deny_words(env=None, default=DENY_FILE, allow_none=False):
    """The deny list, or exit naming the path tried: `$OSS_DENY_FILE` (`env`)
    must exist when set; with no list at all only `allow_none` (`--no-deny`)
    goes on, and says so."""
    if env:
        if not pathlib.Path(env).is_file():
            sys.exit(f"scan: OSS_DENY_FILE={env} does not exist")
        return deny_words(env)
    if pathlib.Path(default).is_file():
        return deny_words(default)
    if not allow_none:
        sys.exit(f"scan: no deny list at {default} (set OSS_DENY_FILE, or pass --no-deny to skip that rule)")
    print(f"scan: --no-deny: no deny list at {default}, that rule skipped", file=sys.stderr)
    return frozenset()


TOKEN = re.compile(r"[a-z0-9][a-z0-9._%+@-]*")
PIECE = re.compile(r"[._%+@-]")

PATTERNS = {
    "home path": re.compile(r"/home/[A-Za-z0-9._-]+|/Users/[A-Za-z][A-Za-z0-9._-]*/|[Cc]:\\\\?Users\\\\?[A-Za-z]"),
    "private key": re.compile(r"-{5}BEGIN [A-Z0-9 ]*PRIVATE KEY-{5}"),
    "GitHub token": re.compile(r"\b(?:gh[pousr]_[A-Za-z0-9]{36,}|github_pat_[A-Za-z0-9_]{22,})"),
    "AWS key": re.compile(r"\b(?:AKIA|ASIA)[0-9A-Z]{16}\b"),
    "Slack token": re.compile(r"\bxox[abprs]-[A-Za-z0-9-]{10,}"),
    "API key": re.compile(r"\bsk-(?:ant-)?[A-Za-z0-9_-]{24,}|\bAIza[0-9A-Za-z_-]{35}\b"),
    "secret assignment": re.compile(
        r"(?i)\b(?:api[_-]?key|secret|passw(?:or)?d|auth[_-]?token|access[_-]?token)\b\s*[:=]\s*[\"'][^\"'\s]{12,}[\"']"
    ),
    "private address": re.compile(r"\b(?:192\.168|10\.\d{1,3}|172\.(?:1[6-9]|2\d|3[01]))\.\d{1,3}\.\d{1,3}\b"),
    "local hostname": re.compile(r"(?:@|//)[A-Za-z0-9-]+\.(?:local|lan|home\.arpa)\b"),
    "agent path": re.compile(r"/tmp/claude[-]"),
    "flattened home path": re.compile(r"-home-[a-z]"),
}

# In the docs (.md) only: pages on claude.ai (private artifacts) and paths
# into private notes. Code and the tools' tests say these in their own words.
DOC_PATTERNS = {
    "private page": re.compile(r"claude\.ai/artifact/"),
    "private note path": re.compile(r"~/dev/|\.superpowers/ledgers"),
}

# Audio, banks and dumps: never published. WAVs only as tiny fuzz seeds.
DATA_SUFFIXES = (".syx", ".bnk", ".mix", ".aif", ".aiff", ".flac", ".mp3", ".ogg", ".m4a", ".zip", ".7z")
SEED_WAV = re.compile(r"(^|/)fuzz/seeds/[^/]+/[^/]+\.wav$")
SEED_WAV_MAX = 4096


def denied(text, words):
    if not words:
        return False
    for tok in TOKEN.findall(text.lower()):
        if tok in words or any(w in words for w in PIECE.split(tok)):
            return True
    return False


STRINGS = re.compile(rb"[\x20-\x7e]{6,}")


def strings(data):
    """A binary's printable runs, as `strings` finds them."""
    return [m.group(0).decode("ascii") for m in STRINGS.finditer(data)]


def scan_file(path, data, words=frozenset()):
    """The hits in one file: (rule, detail) pairs."""
    hits = []
    low = path.lower()
    if low.endswith(DATA_SUFFIXES):
        hits.append(("audio or bank data", path))
    if low.endswith(".wav") and not (SEED_WAV.search(path) and len(data) <= SEED_WAV_MAX):
        hits.append(("audio", path))
    if len(data) >= 2 and data[0] == 0xF0 and data.rstrip(b"\0")[-1:] == b"\xf7":
        hits.append(("sysex dump", path))
    if private(path):
        hits.append(("private path", path))
    if denied(path, words):
        hits.append(("denied word", path))
    patterns = {**PATTERNS, **DOC_PATTERNS} if low.endswith(".md") else PATTERNS
    lines = data.decode("utf-8").splitlines() if is_text(data) else strings(data)
    for n, line in enumerate(lines, 1):
        for e in EMAIL.findall(line):
            if e.lower() not in EMAIL_OK:
                hits.append(("email", f"{path}:{n}: {e}"))
        for rule, rx in patterns.items():
            m = rx.search(line)
            if m:
                hits.append((rule, f"{path}:{n}: {m.group(0)[:60]}"))
        if denied(line, words):
            hits.append(("denied word", f"{path}:{n}"))
    return hits


def walk(root):
    """Each file to scan under `root`: in a checkout, what git tracks or
    would add; else every file."""
    root = pathlib.Path(root)
    if not root.is_dir():
        sys.exit(f"scan: {root} is not a directory")
    if (root / ".git").exists():
        listing = ["git", "-C", str(root), "ls-files", "-z", "--cached", "--others", "--exclude-standard"]
        out = subprocess.run(listing, check=True, capture_output=True).stdout
        files = [root / name for name in out.decode().split("\0") if name]
    else:
        files = sorted(root.rglob("*"))
    for file in files:
        if file.is_file():
            yield file.relative_to(root).as_posix(), file.read_bytes()


def scan(root, words=None):
    """Every hit in the tree at `root`."""
    words = require_deny_words(os.environ.get("OSS_DENY_FILE"), DENY_FILE, True) if words is None else words
    return [h for path, data in walk(root) for h in scan_file(path, data, words)]


def main(argv):
    if len(argv) < 2 or argv[0] != "scan":
        sys.exit(__doc__)
    words = require_deny_words(os.environ.get("OSS_DENY_FILE"), DENY_FILE, "--no-deny" in argv)
    if words:
        print(f"scan: deny list {len(words)} words", file=sys.stderr)
    hits = scan(argv[1], words)
    for rule, where in hits:
        print(f"scan: {rule}: {where}", file=sys.stderr)
    if hits:
        print(f"scan: {len(hits)} hits: not publishable", file=sys.stderr)
        return 1
    print("scan: clean")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
