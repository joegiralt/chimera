# Copyright (C) 2026 Joe Giralt
# SPDX-License-Identifier: GPL-3.0-or-later

"""Host tests for lint_ratchet.py and its baselines (standard library only)."""

import contextlib
import importlib.util
import io
import json
import os
import pathlib
import tempfile
import unittest
from unittest import mock

TOOLS = pathlib.Path(__file__).resolve().parent
_spec = importlib.util.spec_from_file_location("lint_ratchet", TOOLS / "lint_ratchet.py")
lint_ratchet = importlib.util.module_from_spec(_spec)
_spec.loader.exec_module(lint_ratchet)


def clippy_line(path, line_number, column, code):
    span = {"file_name": path, "line_start": line_number, "column_start": column, "is_primary": True}
    return json.dumps({"reason": "compiler-message", "message": {"code": {"code": code}, "spans": [span]}})


class Findings(unittest.TestCase):
    def test_a_cast_two_lints_flag_counts_once(self):
        lines = [
            clippy_line("chimera-board/src/usb.rs", 3, 9, "clippy::as_conversions"),
            clippy_line("chimera-board/src/usb.rs", 3, 9, "clippy::cast_possible_truncation"),
            clippy_line("chimera-board/src/usb.rs", 4, 9, "clippy::cast_lossless"),
        ]
        places = lint_ratchet.ratchet.findings(lines, lint_ratchet.RATCHETS["casts"].codes)
        self.assertEqual(lint_ratchet.ratchet.per_file(places), {"chimera-board/src/usb.rs": 2})

    def test_each_ratchet_counts_its_own_lints_only(self):
        lines = [
            clippy_line("chimera-core/src/a.rs", 1, 1, "clippy::unwrap_used"),
            clippy_line("chimera-core/src/a.rs", 2, 1, "clippy::as_conversions"),
            clippy_line("chimera-core/src/a.rs", 3, 1, "clippy::min_ident_chars"),
        ]
        self.assertEqual(len(lint_ratchet.ratchet.findings(lines, lint_ratchet.RATCHETS["panics"].codes)), 1)
        self.assertEqual(len(lint_ratchet.ratchet.findings(lines, lint_ratchet.RATCHETS["casts"].codes)), 1)

    def test_files_outside_the_workspace_never_count(self):
        lines = [clippy_line("/opt/cargo/registry/src/x.rs", 1, 1, "clippy::panic"), "not json", ""]
        self.assertEqual(lint_ratchet.ratchet.findings(lines, lint_ratchet.RATCHETS["panics"].codes), set())


class Judge(unittest.TestCase):
    def test_a_rise_a_new_file_and_an_unlowered_fall_fail(self):
        errors = lint_ratchet.ratchet.judge({"a.rs": 3, "new.rs": 1, "b.rs": 1}, {"a.rs": 2, "b.rs": 2}, "panics", "hint")
        self.assertEqual(len(errors), 3)
        self.assertTrue(all(error.split(":")[0] in ("a.rs", "new.rs", "b.rs") for error in errors))

    def test_counts_at_their_lines_pass(self):
        self.assertEqual(lint_ratchet.ratchet.judge({"a.rs": 2}, {"a.rs": 2}, "casts", "hint"), [])

    def test_each_ratchet_says_what_to_do(self):
        hints = [spec.hint for spec in lint_ratchet.RATCHETS.values()]
        self.assertEqual(len(set(hints)), len(hints))

    def test_a_move_only_split_carries_its_counts(self):
        base = {"big.rs": 5, "other.rs": 2}
        split = {"big.rs": 3, "big/part.rs": 2, "other.rs": 2}
        self.assertEqual(lint_ratchet.ratchet.compare(base, split, {}, True, "panics baseline"), [])

    def test_a_new_path_without_a_matching_drop_fails(self):
        errors = lint_ratchet.ratchet.compare({"a.rs": 5}, {"a.rs": 5, "b.rs": 1}, {}, True, "panics baseline")
        self.assertTrue(any("needs a matching drop" in error for error in errors))
        self.assertTrue(any("total rose" in error for error in errors))


class Tee(unittest.TestCase):
    def test_ratchet_records_are_kept_and_the_rest_shown(self):
        kept, shown = io.StringIO(), io.StringIO()
        ratchet_line = clippy_line("a.rs", 1, 1, "clippy::unwrap_used")
        other = json.dumps({"reason": "compiler-message", "message": {"code": {"code": "clippy::needless_return"}, "rendered": "warning: return\n", "spans": []}})
        lint_ratchet.tee([ratchet_line + "\n", other + "\n", '{"reason":"build-finished"}\n'], kept, shown)
        self.assertEqual(kept.getvalue(), ratchet_line + "\n")
        self.assertEqual(shown.getvalue(), "warning: return\n")

    def test_flags_force_warn_each_side_its_lints(self):
        firmware = lint_ratchet.flags(lint_ratchet.Side.FIRMWARE)
        host = lint_ratchet.flags(lint_ratchet.Side.HOST)
        self.assertIn("--force-warn clippy::unwrap_used", firmware)
        self.assertNotIn("clippy::missing_assert_message", firmware)
        self.assertIn("--force-warn clippy::missing_assert_message", host)
        self.assertIn("clippy::wildcard_enum_match_arm", firmware)
        self.assertIn("clippy::wildcard_enum_match_arm", host)


class Bypasses(unittest.TestCase):
    def test_an_expect_of_a_ratchet_lint_or_its_group_is_a_bypass(self):
        silences = lint_ratchet.RATCHETS["casts"].codes | lint_ratchet.GROUPS
        sources = {
            "a.rs": '#[expect(clippy::cast_possible_truncation, reason = "fits")]\nfn f() {}\n',
            "b.rs": "#![allow(clippy::pedantic)]\n",
            "c.rs": '// #[allow(clippy::as_conversions)]\nconst S: &str = "#[allow(clippy::as_conversions)]";\n',
            "d.rs": '#[expect(clippy::too_many_lines, reason = "a table")]\nfn g() {}\n',
        }
        self.assertEqual(lint_ratchet.idents.bypasses(sources, silences), ["a.rs:1", "b.rs:1"])


class Main(unittest.TestCase):
    def run_main(self, folder, records, env=None, host=()):
        messages = pathlib.Path(folder) / "fw.json"
        messages.write_text("\n".join(records) + "\n")
        host_messages = pathlib.Path(folder) / "host.json"
        host_messages.write_text("\n".join(host) + "\n")
        environment = {"LINTS_LOWER": "", "LINTS_RECOUNT": "", **(env or {})}
        with mock.patch.dict(os.environ, environment), mock.patch.object(lint_ratchet.idents, "tracked_sources", return_value={}):
            with contextlib.redirect_stdout(io.StringIO()), contextlib.redirect_stderr(io.StringIO()):
                return lint_ratchet.main(["lint_ratchet.py", "--baselines", folder, str(messages), "--host", str(host_messages)])

    def test_lower_drops_a_fallen_count_and_never_raises(self):
        with tempfile.TemporaryDirectory() as folder:
            (pathlib.Path(folder) / "panics-baseline.txt").write_text("a.rs 3\nb.rs 1\n")
            for name in lint_ratchet.RATCHETS:
                if name != "panics":
                    (pathlib.Path(folder) / f"{name}-baseline.txt").write_text("")
            records = [clippy_line("a.rs", 1, 1, "clippy::unwrap_used")]
            self.assertEqual(self.run_main(folder, records), 1)
            self.assertEqual(self.run_main(folder, records, {"LINTS_LOWER": "1"}), 0)
            lowered = lint_ratchet.ratchet.load((pathlib.Path(folder) / "panics-baseline.txt").read_text())
            self.assertEqual(lowered, {"a.rs": 1})
            records.append(clippy_line("a.rs", 2, 1, "clippy::panic"))
            self.assertEqual(self.run_main(folder, records, {"LINTS_LOWER": "1"}), 1)

    def test_asserts_count_from_the_host_runs_only(self):
        with tempfile.TemporaryDirectory() as folder:
            for name in lint_ratchet.RATCHETS:
                (pathlib.Path(folder) / f"{name}-baseline.txt").write_text("")
            bare = clippy_line("chimera-core/tests/a_test.rs", 5, 5, "clippy::missing_assert_message")
            self.assertEqual(self.run_main(folder, [bare]), 0)
            self.assertEqual(self.run_main(folder, [], host=[bare]), 1)

    def test_a_both_ratchet_counts_each_side(self):
        with tempfile.TemporaryDirectory() as folder:
            for name in lint_ratchet.RATCHETS:
                (pathlib.Path(folder) / f"{name}-baseline.txt").write_text("")
            (pathlib.Path(folder) / "wildcards-baseline.txt").write_text("a.rs 1\n")
            arm = clippy_line("a.rs", 9, 9, "clippy::wildcard_enum_match_arm")
            self.assertEqual(self.run_main(folder, [arm]), 0)
            self.assertEqual(self.run_main(folder, [], host=[arm]), 0)
            self.assertEqual(self.run_main(folder, [arm], host=[arm.replace('"line_start": 9', '"line_start": 8')]), 1)

    def test_the_shipped_baselines_parse(self):
        for name in lint_ratchet.RATCHETS:
            path = lint_ratchet.baseline(name)
            if path.exists():
                self.assertTrue(all(count > 0 for count in lint_ratchet.ratchet.load(path.read_text()).values()))


if __name__ == "__main__":
    unittest.main()
