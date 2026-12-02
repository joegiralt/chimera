# Copyright (C) 2026 Joe Giralt
# SPDX-License-Identifier: GPL-3.0-or-later

"""Host tests for file_size.py (standard library only)."""

import unittest

import file_size


class Judge(unittest.TestCase):
    def test_under_soft_is_silent(self):
        self.assertEqual(file_size.judge({"a.rs": 1000}), ([], []))

    def test_over_soft_warns(self):
        warnings, errors = file_size.judge({"a.rs": 1001, "b.rs": 2000})
        self.assertEqual(len(warnings), 2)
        self.assertEqual(errors, [])

    def test_over_hard_fails(self):
        _, errors = file_size.judge({"a.rs": 2001})
        self.assertRegex(errors[0], "hard limit")


if __name__ == "__main__":
    unittest.main()
