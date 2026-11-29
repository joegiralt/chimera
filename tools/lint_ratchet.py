# Copyright (C) 2026 Joe Giralt
# SPDX-License-Identifier: GPL-3.0-or-later

"""Per-file ratchets on clippy lints (chimera#3), built like idents'
(ADR 0342), standard library only.

    python3 -I tools/lint_ratchet.py FIRMWARE_JSON... [--host HOST_JSON...]
    python3 -I tools/lint_ratchet.py --static   # no clippy: bypasses, base check
    python3 -I tools/lint_ratchet.py --flags firmware|host   # the -W flags

Reads `cargo clippy --message-format=json` output from `just idents`, which
warns each run's lints (`--flags`). The firmware target's runs (ORBIT,
every bench area, the jump stub) build no test, so a firmware ratchet
counts only code the unit runs; the host runs (`--host`) cover every
crate's targets, tests among them. RATCHETS names each list,
tools/<name>-baseline.txt, its lints and the runs that feed it: panics
(unwrap, expect, panic, indexing), casts, untyped numbers and bare
asserts, and six lints chimera#3 meant to deny whose cleaning is bigger
than that change (several unsafe operations in one block, `let _`,
wildcard arms on an enum, same-bodied arms, float `==`, small `Copy`
values by reference).

A place two of a ratchet's lints flag (`x as u8`) counts once. Each list
holds like idents': no file gains one, a file not listed has none, a file
that lost some lowers its line (`LINTS_LOWER=1 just idents` lowers and
drops; a file `git diff -M` sees renamed carries its line), and the list is
held to its merge-base copy (tools/ratchet.py). `#[allow]` or `#[expect]`
of a ratchet's lint in any .rs file fails: fix the code instead.
"""

import importlib.util
import json
import os
import pathlib
import sys

ROOT = pathlib.Path(__file__).resolve().parent.parent


def _module(name):
    spec = importlib.util.spec_from_file_location(name, pathlib.Path(__file__).with_name(f"{name}.py"))
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


ratchet = _module("ratchet")
idents = _module("idents")

# Each ratchet's lints, and the runs that feed it: the firmware's (code
# the unit runs, no test), the host's (every crate's targets, tests too)
# or both. The last six are lints chimera#3 meant to deny that need more
# than this change to clean.
FIRMWARE, HOST, BOTH = "firmware", "host", "both"
RATCHETS = {
    "panics": (FIRMWARE, {"clippy::unwrap_used", "clippy::expect_used", "clippy::panic", "clippy::indexing_slicing"}),
    "casts": (FIRMWARE, {
        "clippy::as_conversions", "clippy::cast_possible_truncation", "clippy::cast_sign_loss",
        "clippy::cast_lossless", "clippy::cast_precision_loss",
    }),
    "numbers": (FIRMWARE, {"clippy::default_numeric_fallback"}),
    "asserts": (HOST, {"clippy::missing_assert_message"}),
    "unsafe-ops": (BOTH, {"clippy::multiple_unsafe_ops_per_block"}),
    "lets": (BOTH, {"clippy::let_underscore_must_use", "clippy::let_underscore_untyped"}),
    "wildcards": (BOTH, {"clippy::wildcard_enum_match_arm"}),
    "same-arms": (BOTH, {"clippy::match_same_arms"}),
    "float-cmp": (FIRMWARE, {"clippy::float_cmp"}),
    "by-ref": (FIRMWARE, {"clippy::trivially_copy_pass_by_ref"}),
}
# The groups that would silence a ratchet's lints wholesale.
GROUPS = {"clippy::restriction", "clippy::pedantic", "warnings"}


def baseline(name):
    return ROOT / "tools" / f"{name}-baseline.txt"


def header(name):
    source, codes = RATCHETS[name]
    lints = ", ".join(sorted(code.split("::")[1] for code in codes))
    return (
        f"# The {name} ({lints}; the {source} runs) that predate the\n"
        "# rule (chimera#3), a count per file: a ratchet that only goes down.\n"
        "# `just idents` fails if a file gains one, if a file not listed has any,\n"
        "# or if a count fell and its line was not lowered (`LINTS_LOWER=1 just\n"
        "# idents` lowers and drops).\n"
    )


def findings(messages, codes):
    """{(path, line, column)} of each place one of `codes` flags in clippy's
    JSON lines, workspace files only, each place once."""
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
            if span["is_primary"] and not os.path.isabs(span["file_name"]):
                places.add((os.path.normpath(span["file_name"]), span["line_start"], span["column_start"]))
    return places


def judge(name, counts, allowed):
    """Why `counts` breaks the ratchet `allowed`, a line a file."""
    errors = []
    for path in sorted(set(counts) | set(allowed)):
        count, limit = counts.get(path, 0), allowed.get(path, 0)
        if count > limit:
            errors.append(f"{path}: {count} {name}, {limit} allowed: a typed conversion or a checked access instead (chimera#3)")
        elif count < limit:
            errors.append(f"{path}: {count} {name}, under its baseline line of {limit}: lower it")
    return errors


def static_errors(allowed, check_base):
    """What needs no clippy: the bypasses, and each list in `allowed`
    ({name: {path: count}}) against its merge-base copy when `check_base`."""
    every = set(GROUPS).union(*(codes for _, codes in RATCHETS.values()))
    errors = [f"{place}: silences a ratchet's lint: fix the code instead (chimera#3)" for place in idents.bypasses(idents.tracked_sources(), every)]
    for name in RATCHETS if check_base else ():
        loosened, note = ratchet.against_base(f"tools/{name}-baseline.txt", allowed[name], idents.load, True, f"{name} baseline")
        errors += loosened
        if note:
            print(note)
    return errors


def main(argv):
    args = argv[1:]
    if args[:1] == ["--flags"]:
        side = args[1]
        print(" ".join(f"-W {code}" for name, (source, codes) in sorted(RATCHETS.items()) if source in (side, BOTH) for code in sorted(codes)))
        return 0
    lists = {name: baseline(name) for name in RATCHETS}
    if args[:1] == ["--baselines"]:
        lists, args = {name: pathlib.Path(args[1]) / f"{name}-baseline.txt" for name in RATCHETS}, args[2:]
    check_base = all(path == baseline(name) for name, path in lists.items())
    allowed = {name: idents.load(path.read_text()) if path.exists() else {} for name, path in lists.items()}
    if args == ["--static"]:
        errors = static_errors(allowed, check_base)
        for error in errors:
            print(f"error: {error}", file=sys.stderr)
        print(f"lint ratchets: {'failed' if errors else 'ok'} without clippy (bypasses, baselines against their base)")
        return 1 if errors else 0
    if not args:
        print(__doc__, file=sys.stderr)
        return 2
    split = args.index("--host") if "--host" in args else len(args)
    messages = {False: [], True: []}
    for index, path in enumerate(args):
        if index != split:
            with open(path) as records:
                messages[index > split] += records.readlines()
    errors, totals = [], []
    for name, (source, codes) in RATCHETS.items():
        fed = {FIRMWARE: messages[False], HOST: messages[True], BOTH: messages[False] + messages[True]}[source]
        counts = idents.per_file(findings(fed, codes))
        if ratchet.switch("LINTS_RECOUNT"):
            allowed[name] = dict(counts)
            lists[name].write_text(header(name) + "".join(f"{path} {count}\n" for path, count in sorted(counts.items())))
        elif ratchet.switch("LINTS_LOWER"):
            allowed[name] = idents.lowered(counts, allowed[name], ratchet.renames(ratchet.merge_base()))
            lists[name].write_text(header(name) + "".join(f"{path} {count}\n" for path, count in sorted(allowed[name].items())))
        errors += judge(name, counts, allowed[name])
        totals.append(f"{name} {sum(counts.values())} in {len(counts)} files")
    errors += static_errors(allowed, check_base)
    for error in errors:
        print(f"error: {error}", file=sys.stderr)
    print(f"lint ratchets: {', '.join(totals)}")
    return 1 if errors else 0


if __name__ == "__main__":
    sys.exit(main(sys.argv))
