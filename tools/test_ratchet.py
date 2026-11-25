# Copyright (C) 2026 Joe Giralt
# SPDX-License-Identifier: GPL-3.0-or-later

"""Host tests for ratchet.py, the lists against their merge base
(standard library only)."""

import importlib.util
import os
import pathlib
import unittest
from unittest import mock

TOOLS = pathlib.Path(__file__).resolve().parent
_spec = importlib.util.spec_from_file_location("ratchet", TOOLS / "ratchet.py")
ratchet = importlib.util.module_from_spec(_spec)
_spec.loader.exec_module(ratchet)


class Compare(unittest.TestCase):
    BASE = {"a.rs": 10, "b.rs": 5}

    def errors(self, head, moved=None, allow_new=True):
        return ratchet.compare(self.BASE, head, moved or {}, allow_new, "list")

    def test_same_or_lower_passes(self):
        self.assertEqual(self.errors({"a.rs": 10, "b.rs": 5}), [])
        self.assertEqual(self.errors({"a.rs": 7}), [])

    def test_a_rise_fails(self):
        self.assertTrue(any("rose from 5 to 6" in error for error in self.errors({"a.rs": 10, "b.rs": 6})))

    def test_a_new_path_needs_a_matching_drop(self):
        self.assertEqual(self.errors({"a.rs": 6, "b.rs": 5, "a_split.rs": 4}), [])
        errors = self.errors({"a.rs": 10, "b.rs": 5, "c.rs": 1})
        self.assertTrue(any("matching drop" in error for error in errors))
        self.assertTrue(any("total rose" in error for error in errors))

    def test_a_rename_carries_its_line(self):
        self.assertEqual(self.errors({"z.rs": 10, "b.rs": 5}, {"z.rs": "a.rs"}, allow_new=False), [])
        self.assertTrue(self.errors({"z.rs": 11, "b.rs": 5}, {"z.rs": "a.rs"}, allow_new=False))

    def test_without_allow_new_any_new_path_fails(self):
        errors = self.errors({"a.rs": 5, "b.rs": 5, "c.rs": 2001}, allow_new=False)
        self.assertTrue(any("new on the list" in error for error in errors))

    def test_follow(self):
        self.assertEqual(ratchet.follow({"a.rs": 1, "b.rs": 2}, {"z.rs": "a.rs"}), {"z.rs": 1, "b.rs": 2})


class Switch(unittest.TestCase):
    def test_only_one_or_true_is_on(self):
        for value, on in (("1", True), ("true", True), ("TRUE", True), ("0", False), ("no", False), ("", False), ("yes", False)):
            with mock.patch.dict(os.environ, {"RATCHET_TEST": value}):
                self.assertEqual(ratchet.switch("RATCHET_TEST"), on, value)
        with mock.patch.dict(os.environ, {}, clear=False):
            os.environ.pop("RATCHET_TEST", None)
            self.assertFalse(ratchet.switch("RATCHET_TEST"))


class NoBase(unittest.TestCase):
    def test_no_base_ref_skips_with_a_note(self):
        with mock.patch.dict(os.environ, {"CHIMERA_RATCHET_BASE": "refs/heads/no-such-ref-here"}):
            os.environ.pop("CI", None)
            errors, note = ratchet.against_base("tools/idents-baseline.txt", {}, lambda text: {}, True, "list")
        self.assertEqual(errors, [])
        self.assertIn("skipped", note)

    def test_no_base_ref_fails_under_ci(self):
        with mock.patch.dict(os.environ, {"CHIMERA_RATCHET_BASE": "refs/heads/no-such-ref-here", "CI": "true"}):
            errors, _ = ratchet.against_base("tools/idents-baseline.txt", {}, lambda text: {}, True, "list")
        self.assertRegex(errors[0], "CI must compare")

    def test_the_env_wins_then_config_then_origin_head(self):
        with mock.patch.dict(os.environ, {"CHIMERA_RATCHET_BASE": "origin/feature"}):
            self.assertEqual(ratchet.base_ref(), "origin/feature")
        with mock.patch.dict(os.environ, {}):
            os.environ.pop("CHIMERA_RATCHET_BASE", None)
            with mock.patch.object(ratchet, "git", lambda *args: None):
                self.assertEqual(ratchet.base_ref(), "origin/HEAD")


if __name__ == "__main__":
    unittest.main()
