# Copyright (C) 2026 Joe Giralt
# SPDX-License-Identifier: GPL-3.0-or-later

"""`chimera-usb.py update` through the unit's own flasher (ADR 0344): the
.bin onto the card, `bank1 install`, the unit back. Once the install line
has gone out the unit may be writing its flash, so nothing after it ever
falls back to DFU."""

import contextlib
import io
import pathlib
import sys
import unittest
import zlib

sys.path.insert(0, str(pathlib.Path(__file__).parent))
import test_chimera_usb as base  # noqa: E402

tool = base.tool
PutUnit = base.PutUnit


class SelfUpdate(unittest.TestCase):
    # The update tests' fixture, borrowed whole (not inherited: those
    # tests run in their own file).
    setUp = base.Update.setUp
    package = base.Update.package
    status = base.Update.status
    open_line = base.Update.open_line
    update = base.Update.update
    sent = base.Update.sent

    def answers(self, install_answer=None):
        crc = zlib.crc32(self.bin) & 0xFFFFFFFF
        install = b"bank1 install %d %08x" % (len(self.bin), crc)
        status = self.status(self.open_line() + b"\nselfupdate 1\nunit 002f004a3439511238373935")
        answers = {b"status": status}
        if install_answer is not None:
            answers[install] = install_answer
        return answers, install

    def staged(self):
        return dict(after=b"OK staged: needs firmware 0.2.0 02e440e2\n", after_once=True)

    def test_a_unit_that_updates_itself_takes_the_bin_on_its_card(self):
        answers, install = self.answers(b"OK bank1 verified %d %08x, restarting\n" % (len(self.bin), zlib.crc32(self.bin) & 0xFFFFFFFF))
        with PutUnit(answers=answers, **self.staged()) as unit:
            rc, out, err = self.update(unit, self.package())
            requests = list(unit.requests)
        self.assertEqual(rc, 0, err)
        self.assertIn("OK updated 0.2.0 02e440e2", out)
        self.assertEqual(self.sent("dfu-util") + self.sent("to-dfu"), [], self.events)
        puts = [r for r in requests if r.startswith(b"put ")]
        self.assertEqual([p.split()[1] for p in puts], [b"/CHIMERA/SYSTEM/BANK2.BK2", b"/CHIMERA.BIN"])
        self.assertIn(install, requests)
        self.assertLess(requests.index(puts[1]), requests.index(install))

    def test_a_lost_reply_to_the_install_waits_for_the_unit_never_dfu(self):
        # The unit may already be writing bank 1: DFU's re-plug would cut it.
        answers, install = self.answers(install_answer=None)
        backs = []
        back = tool.back_after_flash
        tool.back_after_flash = lambda t, env, secs, serial=None: backs.append(secs) or back(t, env, secs, serial)
        self.addCleanup(setattr, tool, "back_after_flash", back)
        wait = tool.BANK1_WAIT_S
        tool.BANK1_WAIT_S = 0.3
        self.addCleanup(setattr, tool, "BANK1_WAIT_S", wait)
        with PutUnit(answers=answers, **self.staged()) as unit:
            rc, out, err = self.update(unit, self.package())
            requests = list(unit.requests)
        self.assertIn(install, requests)
        self.assertEqual(self.sent("dfu-util") + self.sent("to-dfu"), [], self.events)
        self.assertEqual(backs, [tool.SELF_UPDATE_WAIT_S])
        self.assertIn("don't power it off", err)
        self.assertEqual(rc, 0, err)

    def test_already_installed_is_a_no_op(self):
        answers, install = self.answers(b"OK already installed\n")
        backs = []
        back = tool.back_after_flash
        tool.back_after_flash = lambda *args, **kw: backs.append(args) or back(*args, **kw)
        self.addCleanup(setattr, tool, "back_after_flash", back)
        with PutUnit(answers=answers, **self.staged()) as unit:
            rc, out, err = self.update(unit, self.package())
        self.assertEqual(rc, 0, err)
        self.assertEqual(backs, [], "no wait for a restart that never comes")
        self.assertNotIn("installing", err)
        self.assertEqual(self.sent("dfu-util"), [], self.events)

    def test_a_refused_install_goes_by_dfu(self):
        answers, install = self.answers(b"ERR bank1: unsaved changes, save first\n")
        with PutUnit(answers=answers, **self.staged()) as unit:
            rc, out, err = self.update(unit, self.package())
        self.assertEqual(rc, 0, err)
        self.assertEqual(len(self.sent("dfu-util")), 1, self.events)
        self.assertIn("by DFU instead", err)

    def test_no_selfupdate_line_or_the_override_goes_by_dfu(self):
        answers, install = self.answers()
        for extra, status in (({"CHIMERA_NO_SELFUPDATE": "1"}, answers[b"status"]), ({}, self.status(self.open_line()))):
            self.events.clear()
            with PutUnit(answers={b"status": status}) as unit:
                out = io.TextIOWrapper(io.BytesIO(), encoding="utf-8")
                with contextlib.redirect_stdout(out), contextlib.redirect_stderr(io.StringIO()) as err:
                    rc = tool.main(["update", *self.package()], {"CHIMERA_USB": unit.target, **extra})
                requests = list(unit.requests)
            self.assertEqual(rc, 0, err.getvalue())
            self.assertEqual(len(self.sent("dfu-util")), 1, extra)
            self.assertNotIn(install, requests)

    def test_a_unit_not_back_after_writing_itself_is_recovered_from_the_card(self):
        pkg = tool.Package("chimera-0.2.0", self.bin, self.bk2)
        gone = tool.NotBack(tool.Cause.OFF_BUS, None)
        said = tool.not_back(pkg, gone, tool.SELF_UPDATE_WAIT_S, itself=True)
        self.assertIn("FLASH", said)
        self.assertIn("CHIMERA.BIN", said)
        self.assertNotIn("plug it back in", said)
        self.assertIn("DON'T POWER OFF", said)
        # The red bar's steps come before the wait: that screen no longer
        # says DON'T POWER OFF, and waiting never ends it.
        self.assertLess(said.index("A red bar"), said.index("- DON'T POWER OFF"))


if __name__ == "__main__":
    unittest.main()
