# Copyright (C) 2026 Joe Giralt
# SPDX-License-Identifier: GPL-3.0-or-later

"""No single-letter names in Rust (ADR 0342), standard library only.

    python3 -I tools/idents.py [--baseline FILE] CLIPPY_JSON... (`-` for stdin)
    python3 -I tools/idents.py --static   # no clippy: bypasses, base check

Reads `cargo clippy --message-format=json -- -W clippy::min_ident_chars`
output (`just idents` runs it over every crate and the shipping feature
sets) and counts each file's single-letter names. Allowed: `x` and `y`
for screen coordinates and DSP samples only (clippy.toml; review holds
that scope; indices are named, never `i` or `j`), `_`, generic and lifetime parameters (clippy never flags
them), and a closure's parameters when its body sits on the same line
(`.map(|v| v * 2)`); anything else names what it holds.

tools/idents-baseline.txt is a ratchet over the names that predate the
rule: a file may not gain one, a file not listed may have none, and a file
that lost some must lower its line (`IDENTS_LOWER=1 just idents` lowers and
drops lines, never raises or adds one; a file `git diff -M` sees renamed
carries its line). A move-only split may carry a file's count to the new
file by hand; the baseline is held to its merge-base copy
(tools/ratchet.py), so no line or the total rises and a new path needs a
matching drop. `#[allow]` or `#[expect]` of the lint in any .rs file fails.

`IDENTS_RECOUNT=1` writes every file's count as it is, raising lines: only
for a change of the rule itself (an allowed name taken away), decided in an
ADR, the rule change and its recount alone in a `baseline: …` commit, as
its own pull request or the first commit of one (ADR 0342). The merge-base check fails the rise on any
branch whose base has the list; the maintainer approves it by checking
that pull request with `CHIMERA_RATCHET_BASE` set to the recount commit,
after reading its diff, so every later commit is still held.
"""

import importlib.util
import json
import os
import pathlib
import re
import subprocess
import sys

ROOT = pathlib.Path(__file__).resolve().parent.parent
_spec = importlib.util.spec_from_file_location("ratchet", pathlib.Path(__file__).with_name("ratchet.py"))
ratchet = importlib.util.module_from_spec(_spec)
_spec.loader.exec_module(ratchet)
BASELINE = ROOT / "tools" / "idents-baseline.txt"
LINT = "clippy::min_ident_chars"
HEADER = (
    "# Single-letter names that predate the rule (ADR 0342), a count per file:\n"
    "# a ratchet that only goes down. `just idents` fails if a file gains one,\n"
    "# if a file not listed has any, or if a count fell and its line was not\n"
    "# lowered (`IDENTS_LOWER=1 just idents` lowers and drops).\n"
)
# A closure's head: `|params|` opened after `(`, `,`, `=`, `{`, `=>`, `:`
# or `return` (an or-pattern's `|` follows a pattern instead), optionally
# `async` and `move`.
CLOSURE = re.compile(r"(?:^|[(,={:]|=>|\breturn\b)\s*(?:async\s+)?(?:move\s+)?\|([^|]*)\|")
# Silencing the lint instead of naming the thing: the lint itself, its
# group, or every warning, in `allow` or `expect` lists and `cfg_attr`.
SILENCES = {"clippy::min_ident_chars", "clippy::restriction", "warnings"}
LINT_LIST = re.compile(r"\b(?:allow|expect)\s*\(")
OPEN, CLOSE = "([{", ")]}"


def skip_literal(text, start):
    """The index just past the string or char literal at `text[start]`, or
    `start` if none starts there (a lifetime, a lone quote)."""
    raw = re.match(r'b?r(#*)"', text[start:])
    if raw:
        end = text.find('"' + raw.group(1), start + raw.end())
        return len(text) if end < 0 else end + 1 + len(raw.group(1))
    char = text[start]
    if char == '"':
        index = start + 1
        while index < len(text):
            if text[index] == "\\":
                index += 2
                continue
            if text[index] == '"':
                return index + 1
            index += 1
        return len(text)
    if char == "'":
        quoted = re.match(r"'(?:\\(?:x[0-9a-fA-F]{2}|u\{[0-9a-fA-F]+\}|.)|[^\\'])'", text[start:])
        return start + quoted.end() if quoted else start
    return start


def one_line_body(body):
    """True if a closure body that starts at `body` ends on its line: the
    enclosing delimiter closes (depth under 0), a `,` or `;` at depth 0
    ends it, or the line ends level (depth 0). An empty body, one only a comment, or one left open
    (depth over 0) runs on to the next line."""
    if not body.strip() or body.lstrip().startswith("//"):
        return False
    depth, index = 0, 0
    while index < len(body):
        char = body[index]
        if body.startswith("//", index):
            break
        if char in "\"'" or (char in "br" and re.match(r'b?r#*"', body[index:])):
            after = skip_literal(body, index)
            if after > index:
                index = after
                continue
        if char in OPEN:
            depth += 1
        elif char in CLOSE:
            depth -= 1
            if depth < 0:
                return True
        elif char in ",;" and depth == 0:
            return True
        index += 1
    return depth == 0


def one_line_closure_param(line, column):
    """True if the 1-based `column` of `line` falls in the parameters of a
    closure whose body ends on that line (`one_line_body`)."""
    for head in CLOSURE.finditer(line):
        if head.start(1) < column <= head.end(1):
            return one_line_body(line[head.end():])
    return False


def lint_list(text, start):
    """The items of the `(…)` list opening at `text[start]`, whitespace
    dropped, string literals (a `reason`) skipped, and where it ends."""
    items, current, depth, index = [], "", 0, start
    while index < len(text):
        char = text[index]
        if char == '"' or (char in "br" and re.match(r'b?r#*"', text[index:])):
            index = skip_literal(text, index)
            current += '""'
            continue
        if char in OPEN:
            depth += 1
            if depth == 1:
                index += 1
                continue
        elif char in CLOSE:
            depth -= 1
            if depth == 0:
                items.append(current)
                return items, index
        elif char == "," and depth == 1:
            items.append(current)
            current = ""
            index += 1
            continue
        if not char.isspace():
            current += char
        index += 1
    items.append(current)
    return items, index


def code_only(text):
    """`text` with comments and string and char literals blanked, newlines
    kept, so a doc example or a message never counts as an attribute."""
    out, index = [], 0
    while index < len(text):
        char = text[index]
        starts_raw = char in "br" and re.match(r'b?r#*"', text[index:index + 70]) and (
            index == 0 or not (text[index - 1].isalnum() or text[index - 1] == "_"))
        if text.startswith("//", index):
            end = text.find("\n", index)
            end = len(text) if end < 0 else end
        elif text.startswith("/*", index):
            end = text.find("*/", index + 2)
            end = len(text) if end < 0 else end + 2
        elif char in "\"'" or starts_raw:
            end = skip_literal(text, index)
        else:
            end = index
        if end == index:
            out.append(char)
            index += 1
            continue
        out.append(re.sub(r"[^\n]", " ", text[index:end]))
        index = end
    return "".join(out)


def bypasses(sources, silences=SILENCES):
    """`path:line` of each `allow`/`expect` in `sources` ({path: text}) that
    names one of `silences` (the lint, `clippy::restriction` or `warnings`);
    comments and literals never count."""
    found = []
    for path, source in sorted(sources.items()):
        text = code_only(source)
        for hit in LINT_LIST.finditer(text):
            items, _ = lint_list(text, hit.end() - 1)
            if silences & set(items):
                found.append(f"{path}:{text.count(chr(10), 0, hit.start()) + 1}")
    return found


def tracked_sources():
    listing = subprocess.run(
        ["git", "-C", str(ROOT), "ls-files", "-z", "--", "*.rs"],
        check=True, capture_output=True, text=True,
    ).stdout
    return {path: (ROOT / path).read_text(errors="replace") for path in listing.split("\0") if path}


def findings(messages):
    """{(path, line, column)} of each flagged name in clippy's JSON lines,
    one-line closure parameters left out, each place once."""
    places = set()
    for raw in messages:
        raw = raw.strip()
        if not raw.startswith("{"):
            continue
        record = json.loads(raw)
        message = record.get("message") if record.get("reason") == "compiler-message" else None
        if not message or (message.get("code") or {}).get("code") != LINT:
            continue
        for span in message["spans"]:
            if not span["is_primary"] or os.path.isabs(span["file_name"]):
                continue
            text = span["text"][0]
            if one_line_closure_param(text["text"], text["highlight_start"]):
                continue
            places.add((os.path.normpath(span["file_name"]), span["line_start"], span["column_start"]))
    return places


def per_file(places):
    counts = {}
    for path, _, _ in places:
        counts[path] = counts.get(path, 0) + 1
    return counts


def load(text):
    """{path: count} from the baseline: `<path> <count>` a line, `#` comments."""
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


def dump(allowed):
    return HEADER + "".join(f"{path} {count}\n" for path, count in sorted(allowed.items()))


def judge(counts, allowed):
    """Why `counts` breaks the ratchet `allowed`, a line a file."""
    errors = []
    for path in sorted(set(counts) | set(allowed)):
        count, limit = counts.get(path, 0), allowed.get(path, 0)
        if count > limit:
            errors.append(f"{path}: {count} single-letter names, {limit} allowed: name what it holds (ADR 0342)")
        elif count < limit:
            errors.append(f"{path}: {count} single-letter names, under its baseline line of {limit}: lower it")
    return errors


def lowered(counts, allowed, moved=None):
    """`allowed` lowered to `counts`, files at zero dropped; never raised. A
    renamed file (`moved`, new path to old) carries its line."""
    allowed = ratchet.follow(allowed, moved or {})
    kept = {path: min(limit, counts.get(path, 0)) for path, limit in allowed.items()}
    return {path: count for path, count in kept.items() if count}


def by_crate(counts):
    crates = {}
    for path, count in counts.items():
        crate = path.split("/", 1)[0]
        crates[crate] = crates.get(crate, 0) + count
    return crates


def static_errors(allowed, check_base):
    """What needs no clippy: the bypasses, and `allowed` against the merge
    base's baseline when `check_base`."""
    errors = [f"{place}: silences clippy::min_ident_chars: name the thing instead (ADR 0342)" for place in bypasses(tracked_sources())]
    if check_base:
        loosened, note = ratchet.against_base("tools/idents-baseline.txt", allowed, load, True, "idents baseline")
        errors += loosened
        if note:
            print(note)
    return errors


def main(argv):
    args = argv[1:]
    baseline = BASELINE
    if args[:1] == ["--baseline"]:
        baseline, args = pathlib.Path(args[1]), args[2:]
    if args == ["--static"]:
        # CI's cargo-free job: the bypasses and the baseline against its base.
        errors = static_errors(load(baseline.read_text()), baseline == BASELINE)
        for error in errors:
            print(f"error: {error}", file=sys.stderr)
        print(f"idents: {'failed' if errors else 'ok'} without clippy (bypasses, baseline against its base)")
        return 1 if errors else 0
    if not args:
        print(__doc__, file=sys.stderr)
        return 2
    places = set()
    for path in args:
        if path == "-":
            places |= findings(sys.stdin)
            continue
        with open(path) as messages:
            places |= findings(messages)
    counts = per_file(places)
    allowed = load(baseline.read_text())
    if ratchet.switch("IDENTS_RECOUNT"):
        allowed = dict(counts)
        baseline.write_text(dump(allowed))
        print("idents: baseline recounted as it is (a rule change: commit it alone, named in its ADR)")
    elif ratchet.switch("IDENTS_LOWER"):
        allowed = lowered(counts, allowed, ratchet.renames(ratchet.merge_base()))
        baseline.write_text(dump(allowed))
    errors = judge(counts, allowed) + static_errors(allowed, baseline == BASELINE)
    for error in errors:
        print(f"error: {error}", file=sys.stderr)
    crates = ", ".join(f"{crate} {count}" for crate, count in sorted(by_crate(counts).items()))
    print(f"single-letter names: {sum(counts.values())} in {len(counts)} files ({crates or 'none'})")
    return 1 if errors else 0


if __name__ == "__main__":
    sys.exit(main(sys.argv))
