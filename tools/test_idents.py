# Copyright (C) 2026 Joe Giralt
# SPDX-License-Identifier: GPL-3.0-or-later

"""Host tests for idents.py and its baseline (standard library only)."""

import importlib.util
import json
import pathlib
import unittest

TOOLS = pathlib.Path(__file__).resolve().parent
_spec = importlib.util.spec_from_file_location("idents", TOOLS / "idents.py")
idents = importlib.util.module_from_spec(_spec)
_spec.loader.exec_module(idents)


def clippy_line(path, line_number, column, text, code=idents.LINT):
    """One `--message-format=json` record flagging `text`'s name at `column`."""
    span = {
        "file_name": path, "line_start": line_number, "column_start": column, "is_primary": True,
        "text": [{"text": text, "highlight_start": column, "highlight_end": column + 1}],
    }
    message = {"code": {"code": code}, "spans": [span]}
    return json.dumps({"reason": "compiler-message", "message": message})


class OneLineClosure(unittest.TestCase):
    def test_a_one_line_closure_param_is_allowed(self):
        line = "    let total = values.iter().map(|v| v * 2).sum();"
        self.assertTrue(idents.one_line_closure_param(line, line.index("|v") + 2))

    def test_patterns_and_move_are_heads_too(self):
        line = "    .filter(move |&(k, _)| k > 0)"
        self.assertTrue(idents.one_line_closure_param(line, line.index("k,") + 1))

    def test_a_block_body_is_not(self):
        line = "        .map(|v| {"
        self.assertFalse(idents.one_line_closure_param(line, line.index("|v") + 2))

    def test_a_let_or_an_or_pattern_is_not(self):
        let = "    let x = 3;"
        self.assertFalse(idents.one_line_closure_param(let, let.index("x") + 1))
        arm = "        Some(a) | None => 0,"
        self.assertFalse(idents.one_line_closure_param(arm, arm.index("a") + 1))


class ReviewCases(unittest.TestCase):
    """#1152's review: the body after the head decides, not the line's end."""

    def param(self, line, name):
        return idents.one_line_closure_param(line, line.index(f"|{name}") + 2)

    def test_a_closure_in_a_condition_or_loop_head_is_exempt(self):
        self.assertTrue(self.param("    if xs.iter().any(|v| *v > 0) {", "v"))
        self.assertTrue(self.param("    for s in xs.iter().filter(|s| s.ok()) {", "s"))

    def test_after_an_arrow_or_a_field_colon_is_a_head(self):
        self.assertTrue(self.param("        Kind::A => |v| v + 1,", "v"))
        self.assertTrue(self.param("    let foo = Foo { cb: |v| v * 2 };", "v"))

    def test_a_body_on_the_next_line_is_flagged(self):
        self.assertFalse(self.param("    let total = xs.iter().map(|v|", "v"))
        line = "        .fold(0, |acc, s|"
        self.assertFalse(idents.one_line_closure_param(line, line.index(" s|") + 2))

    def test_a_block_closed_on_the_line_is_exempt(self):
        self.assertTrue(self.param("    xs.iter().for_each(|v| { total += v });", "v"))


class DepthWalk(unittest.TestCase):
    """#1152's re-review: the depth after the head decides."""

    def param(self, line, name):
        return idents.one_line_closure_param(line, line.index(f"|{name}") + 2)

    def test_multi_line_bodies_are_flagged(self):
        for line, name in (
            ("    let f = |v| -> u32 {", "v"),
            ("    errors.iter().map(|e| match e {", "e"),
            ("    words.for_each(|w| unsafe {", "w"),
            ("    let g = |v| // the gain", "v"),
            ("    let g = |v|   ", "v"),
            ('    xs.iter().map(|v| { out.push("}");', "v"),
        ):
            self.assertFalse(self.param(line, name), line)

    def test_the_outer_of_two_heads_runs_on(self):
        line = "    xs.iter().map(|a| ys.iter().map(|b| {"
        self.assertFalse(self.param(line, "a"))
        self.assertFalse(self.param(line, "b"))

    def test_strings_chars_and_comments_do_not_count(self):
        self.assertTrue(self.param('    xs.iter().for_each(|v| { out.push("}"); });', "v"))
        self.assertTrue(self.param("    xs.iter().filter(|c| **c != '{').count()", "c"))
        self.assertTrue(self.param('    let f = |s| s == r#"{"#; // {', "s"))
        self.assertTrue(self.param("    let f = |v| v + 1; // {", "v"))

    def test_lifetimes_are_not_chars(self):
        self.assertTrue(self.param("    let f = |v: &'static str| v.len();", "v"))

    def test_a_top_level_comma_or_semicolon_ends_the_body(self):
        line = "    foo(|v| v, |w| {"
        self.assertTrue(self.param(line, "v"))
        self.assertFalse(self.param(line, "w"))
        self.assertTrue(self.param("    let f = |v| v + 1; let g = 2 * {", "v"))

    def test_async_and_return_heads(self):
        self.assertTrue(self.param("    spawn(async |v| v + 1);", "v"))
        self.assertTrue(self.param("    return |v| v * 2;", "v"))
        self.assertTrue(self.param("    spawn(async move |v| v + 1);", "v"))


class Bypass(unittest.TestCase):
    def test_allow_and_expect_are_found_with_their_lines(self):
        sources = {
            "a.rs": "fn ok() {}\n#[allow(clippy::min_ident_chars)]\nfn f() {}\n",
            "b.rs": "#![expect(\n    dead_code,\n    clippy::min_ident_chars,\n)]\n",
            "c.rs": "#[cfg_attr(test, allow(clippy::min_ident_chars))]\n",
            "d.rs": "// clippy::min_ident_chars is on in `just idents`\n#[allow(dead_code)]\n",
            "e.rs": "#[expect(reason = \"(a) and (b), allow(x)\", clippy :: min_ident_chars)]\n",
            "f.rs": "#![allow(clippy::restriction)]\n",
            "g.rs": "#[allow(warnings)]\n",
            "h.rs": "#[allow(clippy::many_single_char_names, reason = \"clippy::min_ident_chars\")]\n",
        }
        self.assertEqual(idents.bypasses(sources), ["a.rs:2", "b.rs:1", "c.rs:1", "e.rs:1", "f.rs:1", "g.rs:1"])

    def test_comments_and_strings_never_count(self):
        sources = {
            "doc.rs": "/// Never `#[allow(clippy::min_ident_chars)]`.\nfn f() {}\n",
            "block.rs": "/* #[allow(warnings)] */\nfn f() {}\n",
            "text.rs": "const HINT: &str = \"#[expect(clippy::restriction)]\";\n",
            "real.rs": "// a note\nconst C: char = '\"';\n#[allow(clippy::min_ident_chars)]\nfn f() {}\n",
        }
        self.assertEqual(idents.bypasses(sources), ["real.rs:3"])

    def test_clippy_toml_allows_x_and_y_only(self):
        import tomllib
        config = tomllib.loads((TOOLS.parent / "clippy.toml").read_text())
        self.assertEqual(config.get("allowed-idents-below-min-chars"), ["x", "y"])
        self.assertIn(config.get("min-ident-chars-threshold", 1), (1,))

    def test_the_repo_has_none(self):
        self.assertEqual(idents.bypasses(idents.tracked_sources()), [])


class Findings(unittest.TestCase):
    def test_counts_each_place_once_and_skips_the_rest(self):
        flagged = clippy_line("chimera-core/src/a.rs", 3, 9, "    let x = 3;")
        closure = "    let total = it.map(|v| v + 1);"
        lines = [
            flagged, flagged,  # a lib and its test target report it twice
            clippy_line("chimera-core/src/a.rs", 4, 5, "    let y = 4;"),
            clippy_line("chimera-core/src/a.rs", 5, closure.index("|v") + 2, closure),
            clippy_line("chimera-core/src/a.rs", 6, 9, "    let z = 3;", code="clippy::other"),
            clippy_line("/usr/local/cargo/registry/x.rs", 1, 9, "    let q = 1;"),
            '{"reason":"build-finished","success":true}',
            "not json",
        ]
        self.assertEqual(idents.per_file(idents.findings(lines)), {"chimera-core/src/a.rs": 2})


class Ratchet(unittest.TestCase):
    def test_at_the_baseline_passes(self):
        self.assertEqual(idents.judge({"a.rs": 3}, {"a.rs": 3}), [])

    def test_a_gain_or_a_new_file_fails(self):
        self.assertRegex(idents.judge({"a.rs": 4}, {"a.rs": 3})[0], "3 allowed")
        self.assertRegex(idents.judge({"new.rs": 1}, {})[0], "0 allowed")

    def test_a_drop_must_lower(self):
        self.assertRegex(idents.judge({"a.rs": 2}, {"a.rs": 3})[0], "lower it")
        self.assertRegex(idents.judge({}, {"a.rs": 3})[0], "lower it")

    def test_lowered_follows_a_rename(self):
        self.assertEqual(idents.lowered({"new.rs": 2}, {"old.rs": 3}, {"new.rs": "old.rs"}), {"new.rs": 2})

    def test_lowered_never_raises_or_adds(self):
        counts = {"a.rs": 2, "b.rs": 9, "new.rs": 1}
        self.assertEqual(idents.lowered(counts, {"a.rs": 3, "b.rs": 5, "gone.rs": 4}), {"a.rs": 2, "b.rs": 5})

    def test_baseline_round_trips_and_loads(self):
        allowed = {"chimera-core/src/a.rs": 3, "chimera-hal/src/b.rs": 1}
        self.assertEqual(idents.load(idents.dump(allowed)), allowed)
        self.assertEqual(idents.by_crate(allowed), {"chimera-core": 3, "chimera-hal": 1})
        idents.load(idents.BASELINE.read_text())


if __name__ == "__main__":
    unittest.main()
