# Copyright (C) 2026 Joe Giralt
# SPDX-License-Identifier: GPL-3.0-or-later

"""Host tests for file_size.py and its allowlist (standard library only)."""

import importlib.util
import pathlib
import unittest

TOOLS = pathlib.Path(__file__).resolve().parent
_spec = importlib.util.spec_from_file_location("file_size", TOOLS / "file_size.py")
file_size = importlib.util.module_from_spec(_spec)
_spec.loader.exec_module(file_size)


class Load(unittest.TestCase):
    def test_reads_paths_and_skips_comments(self):
        text = "# head\n\na/big.rs 2500\nb/huge.rs 4000  # why\n"
        self.assertEqual(file_size.load(text), {"a/big.rs": 2500, "b/huge.rs": 4000})

    def test_malformed_and_twice(self):
        with self.assertRaises(ValueError):
            file_size.load("a/big.rs lots\n")
        with self.assertRaisesRegex(ValueError, "twice"):
            file_size.load("a.rs 2001\na.rs 2002\n")

    def test_dump_round_trips(self):
        allowed = {"a.rs": 2500, "b.rs": 4000}
        self.assertEqual(file_size.load(file_size.dump(allowed)), allowed)


class Judge(unittest.TestCase):
    def test_under_soft_is_silent(self):
        self.assertEqual(file_size.judge({"a.rs": 1000}, {}), ([], []))

    def test_over_soft_warns(self):
        warnings, errors = file_size.judge({"a.rs": 1001, "b.rs": 2000}, {})
        self.assertEqual(len(warnings), 2)
        self.assertEqual(errors, [])

    def test_over_hard_unlisted_fails(self):
        _, errors = file_size.judge({"a.rs": 2001}, {})
        self.assertRegex(errors[0], "hard limit")

    def test_listed_at_its_line_warns_but_passes(self):
        warnings, errors = file_size.judge({"a.rs": 2500}, {"a.rs": 2500})
        self.assertRegex(warnings[0], "allowlisted")
        self.assertEqual(errors, [])

    def test_listed_and_grown_fails(self):
        _, errors = file_size.judge({"a.rs": 2501}, {"a.rs": 2500})
        self.assertRegex(errors[0], "grown")

    def test_listed_and_shrunk_must_lower(self):
        _, errors = file_size.judge({"a.rs": 2400}, {"a.rs": 2500})
        self.assertRegex(errors[0], "lower it")

    def test_listed_and_under_hard_is_stale(self):
        _, errors = file_size.judge({"a.rs": 1999}, {"a.rs": 2500})
        self.assertRegex(errors[0], "remove")

    def test_listed_and_gone_is_stale(self):
        _, errors = file_size.judge({}, {"a.rs": 2500})
        self.assertRegex(errors[0], "gone")


class Lowered(unittest.TestCase):
    def test_lowers_and_drops_but_never_raises_or_adds(self):
        counts = {"shrunk.rs": 2400, "grown.rs": 3100, "split.rs": 900, "new.rs": 5000}
        allowed = {"shrunk.rs": 2500, "grown.rs": 3000, "split.rs": 2500, "gone.rs": 2500}
        self.assertEqual(file_size.lowered(counts, allowed), {"shrunk.rs": 2400, "grown.rs": 3000})


class Renames(unittest.TestCase):
    def test_lowered_follows_a_rename(self):
        self.assertEqual(file_size.lowered({"new.rs": 2400}, {"old.rs": 2500}, {"new.rs": "old.rs"}), {"new.rs": 2400})


class TheRepo(unittest.TestCase):
    def test_the_allowlist_holds(self):
        allowed = file_size.load(file_size.ALLOWLIST.read_text())
        counts = {path: file_size.count_lines(path) for path in file_size.tracked_rust_files()}
        _, errors = file_size.judge(counts, allowed)
        self.assertEqual(errors, [])


if __name__ == "__main__":
    unittest.main()
