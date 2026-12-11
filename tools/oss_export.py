# Copyright (C) 2026 Joe Giralt
# SPDX-License-Identifier: GPL-3.0-or-later

"""The secrets and personal-data scan of this repo (ADR 0349): emails, tokens,
keys, home paths, hostnames, audio and bank data, private paths and the deny
list's words. Any hit fails. Standard library only.

    python3 -I tools/oss_export.py scan <dir> [--no-deny]

In a git checkout it reads every blob of HEAD and of the index, whatever the
worktree holds, then the worktree's own copies and the untracked files git
does not ignore; a directory that is not a checkout, every file under it. A
symlink is its target's text, never followed. File names are scanned too.
Anything listed that cannot be read fails, and so does reading nothing. Not
read: history before HEAD, commit messages and authors, ignored untracked
files, submodules and nested repos.

The deny list is read from outside the tree (`$OSS_DENY_FILE` or
~/.config/chimera/oss-deny.txt). The name is from the export that made this
tree, retired by ADR 0349.
"""

import os
import pathlib
import re
import stat
import subprocess
import sys

# Never published: ledgers, reports, research notes, agent memory, build
# output, private factory data. Keep in step with chimera-tools/src/private.rs
# (the headers check's copy) until the scan is ported too (chimera#81).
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
    file = pathlib.Path(path)
    if not file.is_file():
        return frozenset()
    lines = (line.strip().lower() for line in file.read_text(encoding="utf-8").splitlines())
    return frozenset(line for line in lines if line and not line.startswith("#"))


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
    "private page": re.compile(r"claude\.ai/(?:code/)?artifact/"),
    "private note path": re.compile(r"~/dev/|\.superpowers/ledgers"),
}

# Audio, banks and dumps: never published. WAVs only as tiny fuzz seeds.
DATA_SUFFIXES = (".syx", ".bnk", ".mix", ".aif", ".aiff", ".flac", ".mp3", ".ogg", ".m4a", ".zip", ".7z")
SEED_WAV = re.compile(r"(^|/)fuzz/seeds/[^/]+/[^/]+\.wav$")
SEED_WAV_MAX = 4096


def denied(text, words):
    if not words:
        return False
    for token in TOKEN.findall(text.lower()):
        if token in words or any(piece in words for piece in PIECE.split(token)):
            return True
    return False


STRINGS = re.compile(rb"[\x20-\x7e]{6,}")


def strings(data):
    """A binary's printable runs, as `strings` finds them."""
    return [run.group(0).decode("ascii") for run in STRINGS.finditer(data)]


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
    patterns = {**PATTERNS, **DOC_PATTERNS} if low.endswith(".md") else PATTERNS
    lines = data.decode("utf-8").splitlines() if is_text(data) else strings(data)
    numbered = [(f"{path}:{number}", line) for number, line in enumerate(lines, 1)]
    for where, line in [(path, path), *numbered]:
        for email in EMAIL.findall(line):
            if email.lower() not in EMAIL_OK:
                hits.append(("email", f"{where}: {email}"))
        for rule, pattern in patterns.items():
            match = pattern.search(line)
            if match:
                hits.append((rule, f"{where}: {match.group(0)[:60]}"))
        if denied(line, words):
            hits.append(("denied word", where))
    return hits


def own_env():
    """The environment without git's variables: a hook's or a rebase's
    GIT_DIR or GIT_INDEX_FILE would point git at another tree."""
    return {name: value for name, value in os.environ.items() if not name.startswith("GIT_")}


def git(root, *args, stdin=None):
    """git's output in `root`, or exit saying why there is none. Replace refs
    are ignored: a push sends the object replaced."""
    command = ["git", "--no-replace-objects", "-C", str(root), *args]
    try:
        return subprocess.run(command, input=stdin, env=own_env(), check=True, capture_output=True).stdout
    except FileNotFoundError:
        sys.exit("scan: git is not installed, and this is a checkout")
    except subprocess.CalledProcessError as failed:
        sys.exit(f"scan: git {args[0]} failed: {os.fsdecode(failed.stderr).strip()}")


def records(out):
    return [os.fsdecode(record) for record in out.split(b"\0") if record]


SUBMODULE = "160000"


def unborn(root):
    """Whether HEAD is a branch with no commit yet."""
    status = git(root, "status", "--porcelain=v2", "--branch", "--untracked-files=no")
    return b"# branch.oid (initial)" in status.splitlines()


def listed_blobs(root):
    """(path, object) of every blob in the index, and in HEAD if there is a
    commit; submodules' commits are not blobs."""
    listings = [git(root, "ls-files", "-s", "-z")]
    if not unborn(root):
        listings.append(git(root, "ls-tree", "-r", "-z", "HEAD"))
    found = set()
    for listing in listings:
        for record in records(listing):
            fields, path = record.split("\t", 1)
            mode, *rest = fields.split(" ")
            if mode != SUBMODULE:
                # The index's `mode object stage`, the tree's `mode type object`.
                found.add((path, rest[1] if rest[0] == "blob" else rest[0]))
    return sorted(found)


def read_blobs(root, objects):
    """Each object's bytes, in order; exits on one that is not there whole."""
    out = git(root, "cat-file", "--batch", stdin="".join(f"{name}\n" for name in objects).encode())
    blobs, at = [], 0
    for name in objects:
        header, newline, _ = out[at : at + 200].partition(b"\n")
        fields = header.split()
        if not newline or len(fields) != 3 or fields[1] != b"blob":
            sys.exit(f"scan: object {name} cannot be read")
        at += len(header) + 1
        size = int(fields[2])
        blob = out[at : at + size]
        if len(blob) != size:
            sys.exit(f"scan: object {name} is cut short")
        blobs.append(blob)
        at += size + 1
    return blobs


def read_file(file):
    """A file's bytes, a symlink's target; None for a directory or what is
    not there."""
    try:
        mode = file.lstat().st_mode
        if stat.S_ISLNK(mode):
            return os.fsencode(os.readlink(file))
        return file.read_bytes() if stat.S_ISREG(mode) else None
    except (FileNotFoundError, NotADirectoryError):
        return None
    except OSError as failed:
        sys.exit(f"scan: {file} cannot be read: {failed.strerror}")


def walk_checkout(root):
    """(path, bytes) of what HEAD and the index hold, then of each worktree
    file that differs or that git would add."""
    blobs = listed_blobs(root)
    contents = read_blobs(root, [name for _, name in blobs])
    seen = {(path, data) for (path, _), data in zip(blobs, contents)}
    yield from sorted(seen)
    tracked = {path for path, _ in blobs}
    # A nested repo is listed as `dir/`: git publishes none of it.
    others = [path for path in records(git(root, "ls-files", "-z", "--others", "--exclude-standard")) if not path.endswith("/")]
    for path in sorted(tracked.union(others)):
        data = read_file(root / path)
        if data is None and path not in tracked:
            sys.exit(f"scan: {path} cannot be read")
        if data is not None and (path, data) not in seen:
            yield path, data


def walk_plain(root):
    """(path, bytes) of every file under `root`."""

    def refuse(failed):
        sys.exit(f"scan: {failed.filename} cannot be read: {failed.strerror}")

    for folder, folders, names in os.walk(root, onerror=refuse):
        folders.sort()
        for name in sorted(names + folders):
            file = pathlib.Path(folder, name)
            data = read_file(file)
            if data is not None:
                yield file.relative_to(root).as_posix(), data
            elif name in names:
                sys.exit(f"scan: {file} cannot be read")


def walk(root):
    """(path, bytes) to scan under `root`; a path comes once for each
    content it has."""
    root = pathlib.Path(root)
    if not root.is_dir():
        sys.exit(f"scan: {root} is not a directory")
    read = list(walk_checkout(root) if (root / ".git").exists() else walk_plain(root))
    if not read:
        sys.exit(f"scan: no file read under {root}")
    return read


def scan(root, words=None):
    """Every hit in the tree at `root`."""
    words = require_deny_words(os.environ.get("OSS_DENY_FILE"), DENY_FILE, True) if words is None else words
    return [hit for path, data in walk(root) for hit in scan_file(path, data, words)]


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
