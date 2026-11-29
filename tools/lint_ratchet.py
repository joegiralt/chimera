# Copyright (C) 2026 Joe Giralt
# SPDX-License-Identifier: GPL-3.0-or-later

"""Per-file ratchets on clippy lints (chimera#3, ADR 0348), built like
idents' (ADR 0342), standard library only.

    python3 -I tools/lint_ratchet.py FIRMWARE_JSON... [--host HOST_JSON...]
    python3 -I tools/lint_ratchet.py --static   # no clippy: bypasses, base check
    python3 -I tools/lint_ratchet.py --flags firmware|host   # the lints, as --force-warn
    cargo clippy --message-format=json-diagnostic-rendered-ansi … | python3 -I tools/lint_ratchet.py --tee FILE

`just clippy-main`, which CI runs on every pull request, adds `--flags`'
lints to its clippy runs as `--force-warn` (so `-D warnings` leaves them
warnings), pipes each run through `--tee` (the ratchets' records to FILE,
every other diagnostic printed as clippy renders it) and counts the lot.
The firmware target's runs (the default build, no default features,
ORBIT, the bank2-gate aid and the jump stub) build no test: a firmware
ratchet counts the code those builds compile, their build scripts
included. The host runs (`--host`) cover every crate's targets, tests
among them. RATCHETS names each list, tools/<name>-baseline.txt, its
lints and the runs that feed it.

A place two of a ratchet's lints flag (`x as u8`) counts once. Each list
holds like idents': no file gains one, a file not listed has none (a new
path on a list fails unless `git diff -M` sees it renamed from a listed
one), a file that lost some lowers its line (`LINTS_LOWER=1 just
clippy-main` lowers and drops, never raises), and the list is held to its
merge-base copy (tools/ratchet.py). `#[allow]` or `#[expect]` of a
ratchet's lint in any .rs file fails: fix the code instead.

`LINTS_RECOUNT=1` writes every list as the code counts, raising lines:
only for a change of the rule itself (a lint added to a ratchet), decided
in an ADR, the rule change and its recount alone in a `baseline: …`
commit, as its own pull request or the first commit of one, approved as
IDENTS_RECOUNT is (ADR 0342): the maintainer checks it with
`CHIMERA_RATCHET_BASE` set to the recount commit.
"""

import enum
import importlib.util
import json
import pathlib
import sys
import typing

ROOT = pathlib.Path(__file__).resolve().parent.parent


def _module(name):
    spec = importlib.util.spec_from_file_location(name, pathlib.Path(__file__).with_name(f"{name}.py"))
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


ratchet = _module("ratchet")
idents = _module("idents")


class Side(enum.Enum):
    """The clippy runs that feed a ratchet."""
    FIRMWARE = "the firmware target's runs"
    HOST = "the host runs, tests included"
    BOTH = "the firmware and host runs"


class Ratchet(typing.NamedTuple):
    side: Side
    codes: frozenset
    what: str
    hint: str


# Burning every list down is chimera#30.
RATCHETS = {
    "panics": Ratchet(Side.FIRMWARE, frozenset({"clippy::unwrap_used", "clippy::expect_used", "clippy::panic", "clippy::indexing_slicing"}),
                      "panics", "a checked access or a typed error instead"),
    "casts": Ratchet(Side.FIRMWARE, frozenset({
        "clippy::as_conversions", "clippy::cast_possible_truncation", "clippy::cast_sign_loss",
        "clippy::cast_lossless", "clippy::cast_precision_loss",
    }), "casts", "a newtype's conversion, `From`, or a checked `try_from` instead"),
    "numbers": Ratchet(Side.FIRMWARE, frozenset({"clippy::default_numeric_fallback"}),
                       "untyped numbers", "give the literal its type (`0.5_f32`, `3_u8`)"),
    "asserts": Ratchet(Side.HOST, frozenset({"clippy::missing_assert_message"}),
                       "bare asserts", "say what broke in the assert's message"),
    "unsafe-ops": Ratchet(Side.BOTH, frozenset({"clippy::multiple_unsafe_ops_per_block"}),
                          "multi-operation unsafe blocks", "one unsafe operation a block, each with its SAFETY comment"),
    "lets": Ratchet(Side.BOTH, frozenset({"clippy::let_underscore_must_use", "clippy::let_underscore_untyped"}),
                    "`let _`s", "handle the result, or name its type (`let _: Result<…> =`) where dropping it is meant"),
    "wildcards": Ratchet(Side.BOTH, frozenset({"clippy::wildcard_enum_match_arm"}),
                         "wildcard enum arms", "name the variants, so a new one fails to compile"),
    "same-arms": Ratchet(Side.BOTH, frozenset({"clippy::match_same_arms"}),
                         "same-bodied arms", "join the patterns into one arm"),
    "float-cmp": Ratchet(Side.FIRMWARE, frozenset({"clippy::float_cmp"}),
                         "float `==`s", "compare within a tolerance, or the bits where exact is meant"),
}
# The groups that would silence a ratchet's lints wholesale.
GROUPS = {"clippy::restriction", "clippy::pedantic", "warnings"}
EVERY = frozenset().union(*(spec.codes for spec in RATCHETS.values()))


def baseline(name):
    return ROOT / "tools" / f"{name}-baseline.txt"


def header(name):
    spec = RATCHETS[name]
    lints = ", ".join(sorted(code.split("::")[1] for code in spec.codes))
    return (
        f"# The {spec.what} ({lints}; {spec.side.value}) that\n"
        "# predate the rule (chimera#3, ADR 0348), a count per file: a ratchet\n"
        "# that only goes down. `just clippy-main` fails if a file gains one, if\n"
        "# a file not listed has any, or if a count fell and its line was not\n"
        "# lowered (`LINTS_LOWER=1 just clippy-main` lowers and drops).\n"
    )


def dump(name, allowed):
    return header(name) + "".join(f"{path} {count}\n" for path, count in sorted(allowed.items()))


def flags(side):
    """The `--force-warn` flags a run on `side` adds."""
    codes = sorted(code for spec in RATCHETS.values() if spec.side in (side, Side.BOTH) for code in spec.codes)
    return " ".join(f"--force-warn {code}" for code in codes)


def tee(lines, kept, shown):
    """Each compiler message among `lines`: a ratchet's to `kept` (a JSON
    line), any other to `shown` as clippy rendered it."""
    for raw in lines:
        record = json.loads(raw) if raw.startswith("{") else {}
        if record.get("reason") != "compiler-message":
            continue
        message = record["message"]
        if (message.get("code") or {}).get("code") in EVERY:
            kept.write(raw if raw.endswith("\n") else raw + "\n")
        elif message.get("rendered"):
            shown.write(message["rendered"])


def static_errors(allowed, check_base):
    """What needs no clippy: the bypasses, and each list in `allowed`
    ({name: {path: count}}) against its merge-base copy when `check_base`."""
    errors = [f"{place}: silences a ratchet's lint: fix the code instead (chimera#3)"
              for place in idents.bypasses(idents.tracked_sources(), EVERY | GROUPS)]
    for name in RATCHETS if check_base else ():
        loosened, note = ratchet.against_base(f"tools/{name}-baseline.txt", allowed[name], ratchet.load, False, f"{name} baseline",
                                              "a new file starts at zero")
        errors += loosened
        if note:
            print(note)
    return errors


def report(errors):
    for error in errors:
        print(f"error: {error}", file=sys.stderr)
    return 1 if errors else 0


def main(argv):
    args = argv[1:]
    if args[:1] == ["--flags"]:
        print(flags(Side[args[1].upper()]))
        return 0
    if args[:1] == ["--tee"]:
        with open(args[1], "w") as kept:
            tee(sys.stdin, kept, sys.stderr)
        return 0
    lists = {name: baseline(name) for name in RATCHETS}
    if args[:1] == ["--baselines"]:
        lists, args = {name: pathlib.Path(args[1]) / f"{name}-baseline.txt" for name in RATCHETS}, args[2:]
    check_base = all(path == baseline(name) for name, path in lists.items())
    allowed = {name: ratchet.load(path.read_text()) if path.exists() else {} for name, path in lists.items()}
    if args == ["--static"]:
        errors = static_errors(allowed, check_base)
        print(f"lint ratchets: {'failed' if errors else 'ok'} without clippy (bypasses, baselines against their base)")
        return report(errors)
    if not args:
        print(__doc__, file=sys.stderr)
        return 2
    split = args.index("--host") if "--host" in args else len(args)
    messages = {Side.FIRMWARE: [], Side.HOST: []}
    for index, path in enumerate(args):
        if index != split:
            with open(path) as records:
                messages[Side.HOST if index > split else Side.FIRMWARE] += records.readlines()
    messages[Side.BOTH] = messages[Side.FIRMWARE] + messages[Side.HOST]
    errors, totals = [], []
    for name, spec in RATCHETS.items():
        counts = ratchet.per_file(ratchet.findings(messages[spec.side], spec.codes))
        if ratchet.switch("LINTS_RECOUNT"):
            allowed[name] = dict(counts)
            lists[name].write_text(dump(name, allowed[name]))
        elif ratchet.switch("LINTS_LOWER"):
            allowed[name] = ratchet.lowered(counts, allowed[name], ratchet.renames(ratchet.merge_base()))
            lists[name].write_text(dump(name, allowed[name]))
        errors += ratchet.judge(counts, allowed[name], spec.what, f"{spec.hint} (chimera#3)")
        totals.append(f"{name} {sum(counts.values())} in {len(counts)} files")
    errors += static_errors(allowed, check_base)
    print(f"lint ratchets: {', '.join(totals)}")
    return report(errors)


if __name__ == "__main__":
    sys.exit(main(sys.argv))
