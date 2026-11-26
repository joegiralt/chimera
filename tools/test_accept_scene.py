# Copyright (C) 2026 Joe Giralt
# SPDX-License-Identifier: GPL-3.0-or-later

"""Host tests for accept_scene.py's pure parts (standard library only)."""

import importlib.util
import pathlib
import unittest

TOOLS = pathlib.Path(__file__).resolve().parent
_spec = importlib.util.spec_from_file_location("accept_scene", TOOLS / "accept_scene.py")
scene = importlib.util.module_from_spec(_spec)
_spec.loader.exec_module(scene)

STATS = """load_pct 61
peak_pct 87
peak_boot_pct 90
overruns 0
load_sheds 2
drops 0 1 3
desyncs 0
stream_underruns 0
voices 11 12 of 12
cost_pct 96
loop_avg_us 900
loop_peak_us 4100
"""


class Scene(unittest.TestCase):
    def test_stats_parse(self):
        read = scene.parse_stats(STATS)
        self.assertEqual(read["peak_pct"], 87)
        self.assertEqual(read["voices"], 12)
        self.assertEqual(read["drops"], 4)
        self.assertEqual(read["load_sheds"], 2)
        self.assertEqual(read["loop_peak_us"], 4100)

    def test_summary_takes_peaks_and_counter_deltas(self):
        reads = [{"peak_pct": 70, "load_sheds": 2, "voices": 8}, {"peak_pct": 88, "load_sheds": 3, "voices": 12}]
        total = scene.summarise(reads)
        self.assertEqual((total["peak_pct"], total["load_sheds"], total["voices"]), (88, 1, 12))
        self.assertEqual(scene.verdict(total, 90), ["load_sheds 1"])
        self.assertEqual(scene.verdict({"peak_pct": 91}, 90), ["peak_pct 91 over 90"])

    def test_events_are_sorted_and_end_silent(self):
        ev = scene.events(20, scene.PROGRAMS)
        times = [when for when, _ in ev]
        self.assertEqual(times, sorted(times))
        held = set()
        for _, data in ev:
            status, kind = data[0] & 0x0F, data[0] & 0xF0
            if kind == 0x90 and data[2]:
                held.add((status, data[1]))
            elif kind == 0x80:
                held.discard((status, data[1]))
        self.assertEqual(held, set())
        self.assertGreater(len([1 for _, data in ev if data[0] & 0xF0 == 0x90]), 24)

    def test_a_scene_with_no_stats_errors_drops_or_no_orbit_fails(self):
        self.assertEqual(scene.verdict({}, 90), ["no stats read"])
        ok = {"peak_pct": 80}
        self.assertEqual(scene.verdict(ok, 90), [])
        self.assertEqual(scene.verdict(ok, 90, ["ed set X 1: ERR"]), ["console: ed set X 1: ERR"])
        self.assertEqual(scene.verdict(ok, 90, orbit_played=False), ["ORBIT never played"])
        self.assertEqual(scene.verdict({"peak_pct": 80, "drops": 2, "stream_underruns": 1}, 90), ["drops 2", "stream_underruns 1"])

    def test_24_keys_are_held(self):
        held = set()
        most = 0
        for _, data in scene.events(20, scene.PROGRAMS):
            status, kind = data[0] & 0x0F, data[0] & 0xF0
            if kind == 0x90 and data[2]:
                held.add((status, data[1]))
            elif kind == 0x80:
                held.discard((status, data[1]))
            most = max(most, len(held))
        self.assertEqual(most, 24)

    def test_the_heavy_set_loads_inits_then_sets_them(self):
        plain = scene.loads(scene.PROGRAMS, False)
        self.assertTrue(all(lines == [] for _, lines in plain))
        heavy = scene.loads(scene.PROGRAMS, True)
        self.assertEqual(heavy[0][0][-2:], bytes((0xC0, 1)))
        self.assertEqual(heavy[0][1][:2], ["ed part 1", "ed set MODAL.MODE BANK"])
        self.assertIn("ed set ALGO.ALG_B A17", heavy[2][1])
        self.assertEqual(heavy[3][1], [])

    def test_part_six_is_the_upper_zone_master(self):
        self.assertEqual(scene.CHANNELS[-1], 15)
        self.assertIn("ed set PART6.CH 15", scene.setup_lines())


if __name__ == "__main__":
    unittest.main()
