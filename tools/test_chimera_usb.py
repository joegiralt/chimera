# Copyright (C) 2026 Joe Giralt
# SPDX-License-Identifier: GPL-3.0-or-later

"""Host tests for chimera-usb.py against a fake unit (standard library only).

Run: python3 -m unittest discover -s tools -p 'test_*.py'
"""

import base64
import contextlib
import datetime
import hashlib
import importlib.util
import io
import os
import pathlib
import re
import shutil
import socket
import struct
import subprocess
import sys
import tempfile
import threading
import time
import types
import unittest
import zlib

ROOT = pathlib.Path(__file__).resolve().parent.parent
TOOL = ROOT / "tools/chimera-usb.py"

_spec = importlib.util.spec_from_file_location("chimera_usb", TOOL)
tool = importlib.util.module_from_spec(_spec)
_spec.loader.exec_module(tool)


HANG_UP = object()


class FakeUnit:
    """A console on 127.0.0.1:<free port> that answers canned lines.

    `preamble` goes out as soon as a client connects, as a stalled answer's
    tail would sit in the port. A request with no canned answer gets
    silence; one whose answer is `HANG_UP` drops the connection, as a unit
    resetting would. `on_answer` runs after each answer, a hang-up's too
    (a timer started there runs from the answer, not from the test's start:
    #1109)."""

    def __init__(self, answers, preamble=b"", on_answer=None):
        self.answers = answers
        self.preamble = preamble
        self.on_answer = on_answer
        self.requests = []
        self.server = socket.create_server(("127.0.0.1", 0))
        self.server.settimeout(0.1)
        self.target = "tcp:127.0.0.1:%d" % self.server.getsockname()[1]
        self.stop = threading.Event()
        self.thread = threading.Thread(target=self._serve, daemon=True)

    def _serve(self):
        while not self.stop.is_set():
            try:
                conn, _ = self.server.accept()
            except TimeoutError:
                continue
            with conn:
                conn.settimeout(0.1)
                conn.sendall(self.preamble)
                buf = b""
                while not self.stop.is_set():
                    try:
                        data = conn.recv(4096)
                    except TimeoutError:
                        continue
                    if not data:
                        break
                    buf += data
                    while b"\n" in buf:
                        line, buf = buf.split(b"\n", 1)
                        line += b"\n"
                        self.requests.append(line)
                        if line in self.answers:
                            if self.answers[line] is HANG_UP:
                                if self.on_answer:
                                    self.on_answer()
                                return
                            conn.sendall(self.answers[line])
                            if self.on_answer:
                                self.on_answer()

    def __enter__(self):
        self.thread.start()
        return self

    def __exit__(self, *exc):
        self.stop.set()
        self.thread.join()
        self.server.close()


class FakeSysfs:
    """`bus/usb/devices/<n>/idVendor` and `idProduct` under a temp dir,
    lowercase hex as the kernel writes them."""

    def __init__(self, ids):
        self.tmp = tempfile.TemporaryDirectory()
        self.root = self.tmp.name
        self.timers = []
        self._write(ids)

    def _write(self, ids):
        devices = pathlib.Path(self.root, "bus/usb/devices")
        if devices.exists():
            for d in devices.iterdir():
                for f in d.iterdir():
                    f.unlink()
                d.rmdir()
        for n, (vid, pid) in enumerate(sorted(ids)):
            d = devices / ("1-%d" % (n + 1))
            d.mkdir(parents=True)
            (d / "idVendor").write_text("%04x\n" % vid)
            (d / "idProduct").write_text("%04x\n" % pid)
        devices.mkdir(parents=True, exist_ok=True)

    def replace(self, ids, after):
        """The device leaves and `ids` arrive, `after` seconds from now."""
        t = threading.Timer(after, self._write, (ids,))
        self.timers.append(t)
        t.start()

    def __enter__(self):
        return self

    def __exit__(self, *exc):
        for t in self.timers:
            t.cancel()
            if t.is_alive():
                t.join()
        self.tmp.cleanup()


class FakePorts:
    """No /sys: a fake `serial.tools.list_ports` on PYTHONPATH reading
    `ports` (the console) and a fake `dfu-util -l` reading `dfu`, both
    JSON-ish id lists in files so a test can change them mid-run."""

    def __init__(self, ports, dfu=(), pyserial=True, names=None):
        self.names = names or []
        self.tmp = tempfile.TemporaryDirectory()
        r = pathlib.Path(self.tmp.name)
        self.timers = []
        self.ports_file, self.dfu_file = r / "ports", r / "dfu"
        self.set(ports, dfu)
        if pyserial:
            pkg = r / "py/serial/tools"
            pkg.mkdir(parents=True)
            (r / "py/serial/__init__.py").write_text("")
            (pkg / "__init__.py").write_text("")
            (pkg / "list_ports.py").write_text(
                "import collections\nP = collections.namedtuple('P', 'vid pid device')\n"
                "def comports():\n"
                "    out = [P(None, None, 'BT')]  # a Bluetooth port without ids\n"
                "    names = %r\n"
                "    for i, ln in enumerate(open(%r).read().split()):\n"
                "        v, p = ln.split(':')\n"
                "        out.append(P(int(v, 16), int(p, 16), names[i] if i < len(names) else 'X%%d' %% i))\n"
                "    return out\n" % (self.names, str(self.ports_file)))
        else:  # shadow any real pyserial
            (r / "py/serial").mkdir(parents=True)
            (r / "py/serial/__init__.py").write_text("raise ImportError('no pyserial')\n")
        bindir = r / "bin"
        bindir.mkdir()
        fake = bindir / "dfu-util"
        fake.write_text("#!/bin/sh\nfor i in $(cat %s); do echo \"Found DFU: [$i] ver=2200, devnum=3, cfg=1, intf=0, path=\\\"1-2\\\", alt=1, name=\\\"x\\\", serial=\\\"S1\\\"\"; echo \"Found DFU: [$i] ver=2200, devnum=3, cfg=1, intf=0, path=\\\"1-2\\\", alt=0, name=\\\"y\\\", serial=\\\"S1\\\"\"; done\n" % self.dfu_file)
        fake.chmod(0o755)
        self.env = {
            "CHIMERA_SYSFS": str(r / "no-sysfs"),
            "PYTHONPATH": str(r / "py"),
            "PATH": "%s:%s" % (bindir, os.environ["PATH"]),
        }

    def set(self, ports, dfu=()):
        self.ports_file.write_text(" ".join(ports))
        self.dfu_file.write_text(" ".join(dfu))

    def replace(self, ports, dfu, after):
        t = threading.Timer(after, self.set, (ports, dfu))
        self.timers.append(t)
        t.start()

    def __enter__(self):
        return self

    def __exit__(self, *exc):
        for t in self.timers:
            t.cancel()
            if t.is_alive():
                t.join()
        self.tmp.cleanup()


def run_tool(args, target, cwd=None, sysfs=None, env=None):
    e = dict(os.environ)
    e["CHIMERA_USB"] = target
    # Shots land in the test's temp dir, never the repo's target/shots.
    e["CHIMERA_SHOTS"] = cwd or tempfile.gettempdir()
    if sysfs is not None:
        e["CHIMERA_SYSFS"] = sysfs
    e.update(env or {})
    return subprocess.run(
        [sys.executable, str(TOOL), *args], cwd=cwd, env=e, capture_output=True, timeout=30
    )


def read_png(path):
    """(width, height, RGB bytes) of an 8-bit RGB PNG with filter 0 rows."""
    data = path.read_bytes()
    assert data[:8] == b"\x89PNG\r\n\x1a\n"
    pos, idat, w, h = 8, b"", None, None
    while pos < len(data):
        (n,) = struct.unpack(">I", data[pos : pos + 4])
        kind, body = data[pos + 4 : pos + 8], data[pos + 8 : pos + 8 + n]
        (crc,) = struct.unpack(">I", data[pos + 8 + n : pos + 12 + n])
        assert crc == zlib.crc32(kind + body), kind
        if kind == b"IHDR":
            w, h, depth, colour = struct.unpack(">IIBB", body[:10])
            assert (depth, colour) == (8, 2)
        elif kind == b"IDAT":
            idat += body
        pos += 12 + n
    raw = zlib.decompress(idat)
    stride = 1 + 3 * w
    assert len(raw) == stride * h
    assert all(raw[y * stride] == 0 for y in range(h))
    return w, h, b"".join(raw[y * stride + 1 : (y + 1) * stride] for y in range(h))


def rgb_at(rgb, w, x, y):
    i = 3 * (y * w + x)
    return tuple(rgb[i : i + 3])


def widen(v):
    r, g, b = v >> 11, (v >> 5) & 0x3F, v & 0x1F
    return (r << 3 | r >> 2, g << 2 | g >> 4, b << 3 | b >> 2)


DFU1 = 'Found DFU: [0483:df11] ver=2200, devnum=3, cfg=1, intf=0, path="1-2", alt=0, name="@Internal", serial="S1"\n'


class Tool(unittest.TestCase):
    def test_status_prints_the_body_and_exits_0(self):
        with FakeUnit({b"status\n": b"firmware 0.1.0 release\nOK\n"}) as u:
            r = run_tool(["status"], u.target)
        self.assertEqual((r.returncode, r.stdout), (0, b"firmware 0.1.0 release\n"))

    def test_flash_prints_the_registers(self):
        body = b"acr 00000037 latency 7 wrhighfreq 3\npeek 08100000 ffffffff erased\n"
        with FakeUnit({b"flash\n": body + b"OK\n"}) as u:
            r = run_tool(["flash"], u.target)
        self.assertEqual((r.returncode, r.stdout), (0, body))

    def test_help_names_flash(self):
        self.assertIn("chimera-usb.py flash ", tool.__doc__)

    def test_err_goes_to_stderr_and_exits_1(self):
        with FakeUnit({b"stats\n": b"ERR stats is not in this build\n"}) as u:
            r = run_tool(["stats"], u.target)
        self.assertEqual(r.returncode, 1)
        self.assertEqual(r.stdout, b"")
        self.assertIn(b"ERR stats is not in this build", r.stderr)

    def test_silence_fails_in_about_two_seconds(self):
        with FakeUnit({}) as u:  # never answers
            t = time.monotonic()
            r = run_tool(["status"], u.target)
            took = time.monotonic() - t
        self.assertEqual(r.returncode, 1)
        self.assertIn(b"no answer from", r.stderr)
        self.assertTrue(1.8 < took < 4.0, took)

    def test_card_waits_longer_for_its_first_line_only(self):
        class Scripted:
            def __init__(self, chunks):
                self.chunks, self.waits = list(chunks), []

            def read(self, timeout):
                self.waits.append(timeout)
                return self.chunks.pop(0) if self.chunks else b""

        c = Scripted([b"streams 12\n", b"OK\n"])
        self.assertEqual(tool.answer(c, tool.first_wait("card")), (tool.Status.OK, b"streams 12\n"))
        self.assertEqual(c.waits, [tool.CARD_WAIT_S, tool.SILENCE_S])
        self.assertEqual(tool.first_wait("stats"), tool.SILENCE_S)
        self.assertGreaterEqual(tool.CARD_WAIT_S, 30)

    def test_an_ok_with_words_ends_the_answer_and_prints(self):
        # private #1065: protocol 4's queued acts and `ed since` end on `OK <words>`.
        answers = {
            b"ed set MIDI.SYNC INT\n": b"OK queued\n",
            b"ed since 0\n": b"chg 3 MIDI.SYNC 0\nOK 6 more\n",
        }
        with FakeUnit(answers) as u:
            queued = run_tool(["ed", "set", "MIDI.SYNC", "INT"], u.target)
            since = run_tool(["ed", "since", "0"], u.target)
        self.assertEqual((queued.returncode, queued.stdout), (0, b"OK queued\n"), queued.stderr)
        self.assertEqual((since.returncode, since.stdout), (0, b"chg 3 MIDI.SYNC 0\nOK 6 more\n"), since.stderr)

    def tty_sysfs(self, root, ttys):
        r = pathlib.Path(root)
        for dev, vid, pid, tty_, *product in ttys:
            d = r / "devices" / dev
            (d / (dev + ":1.0")).mkdir(parents=True)
            (d / "idVendor").write_text(vid + "\n")
            (d / "idProduct").write_text(pid + "\n")
            if product:
                (d / "product").write_text(product[0] + "\n")
            (r / "class/tty" / tty_).mkdir(parents=True)
            (r / "class/tty" / tty_ / "device").symlink_to(d / (dev + ":1.0"))
        (r / "bus/usb/devices").mkdir(parents=True)

    def pick(self, root, link=None, answers=True):
        """`target` with no CHIMERA_USB: the udev link `link` (absent if
        None), and a `status` check that answers as Chimera or not."""
        saved = tool.UDEV_LINK, tool.is_chimera
        self.addCleanup(lambda: setattr(tool, "UDEV_LINK", saved[0]) or setattr(tool, "is_chimera", saved[1]))
        tool.UDEV_LINK = link or os.path.join(root, "no-such-link")
        self.asked = []
        tool.is_chimera = lambda t: self.asked.append(t) or answers
        return tool.target({"CHIMERA_SYSFS": root})

    def test_the_default_port_is_the_consoles_by_usb_id(self):
        # private #314: /dev/ttyACM0 is another CDC device's; never guess it.
        with tempfile.TemporaryDirectory() as root:
            self.tty_sysfs(root, (("1-3", "1a86", "7523", "ttyACM0"), ("1-2", "0483", "5740", "ttyACM3")))
            self.assertEqual(self.pick(root), tool.Tty("tty", "/dev/ttyACM3"))
            self.assertEqual(self.asked, [tool.Tty("tty", "/dev/ttyACM3")], "one match: status confirms it")
        with tempfile.TemporaryDirectory() as root:
            self.tty_sysfs(root, (("1-3", "1a86", "7523", "ttyACM0"),))
            self.assertNotEqual(self.pick(root), tool.Tty("tty", "/dev/ttyACM0"))

    def test_the_udev_link_comes_first(self):
        with tempfile.TemporaryDirectory() as root:
            self.tty_sysfs(root, (("1-2", "0483", "5740", "ttyACM3"),))
            link = os.path.join(root, "chimera")
            pathlib.Path(link).touch()
            self.assertEqual(self.pick(root, link), tool.Tty("tty", link))
            self.assertEqual(self.asked, [])

    def test_among_several_the_one_named_chimera(self):
        # A stock PreenFM3 shares 0483:5740; its product string isn't ours.
        with tempfile.TemporaryDirectory() as root:
            self.tty_sysfs(root, (("1-2", "0483", "5740", "ttyACM1", "PreenFM3"), ("1-3", "0483", "5740", "ttyACM2", "Chimera")))
            self.assertEqual(self.pick(root), tool.Tty("tty", "/dev/ttyACM2"))
            self.assertEqual(self.asked, [], "the name says so")

    def test_one_match_that_doesnt_answer_as_chimera_fails_clearly(self):
        with tempfile.TemporaryDirectory() as root:
            self.tty_sysfs(root, (("1-2", "0483", "5740", "ttyACM3", "PreenFM3"),))
            err = io.StringIO()
            with contextlib.redirect_stderr(err), self.assertRaises(SystemExit) as e:
                self.pick(root, answers=False)
        self.assertEqual(e.exception.code, 1)
        self.assertIn("/dev/ttyACM3", err.getvalue())
        self.assertIn("doesn't answer as Chimera", err.getvalue())

    def test_a_card_stopped_short_prints_what_it_measured(self):
        with FakeUnit({b"card seed=7\n": b"seed 7\noverruns 0\nERR card: timeout\n"}) as u:
            r = run_tool(["card", "seed=7"], u.target)
        self.assertEqual((r.returncode, r.stdout), (1, b"seed 7\noverruns 0\n"))
        self.assertIn(b"ERR card: timeout", r.stderr)

    def test_card_prints_its_body(self):
        with FakeUnit({b"card\n": b"streams 12\nOK\n"}) as u:
            r = run_tool(["card"], u.target)
        self.assertEqual((r.returncode, r.stdout), (0, b"streams 12\n"))

    def test_card_wait_polls_until_result(self):
        replies = {
            b"card dma sustain 8\n": [b"OK started sustain 8\n"],
            b"card dma report\n": [b"running 10\nOK\n", b"running 90\nOK\n", b"n 3\nempties 0\nOK\n"],
        }

        asked = []

        class Script:
            def __contains__(self, line):
                return bool(replies.get(line))

            def __getitem__(self, line):
                asked.append(line)
                return replies[line][0]

        with FakeUnit(Script(), on_answer=lambda: replies[asked[-1]].pop(0)) as u:
            r = run_tool(["card-wait", "sustain", "8"], u.target, env={"CHIMERA_POLL_S": "0"})
        self.assertEqual((r.returncode, r.stdout), (0, b"n 3\nempties 0\n"), r.stderr)
        self.assertEqual(u.requests, [b"card dma sustain 8\n"] + [b"card dma report\n"] * 3)
        self.assertIn(b"running 90", r.stderr)
        self.assertEqual(tool.CARD_POLL_S, 10.0)

    def test_card_wait_gives_a_slow_report_the_card_wait(self):
        replies = {b"card dma ui 8\n": [b"OK started ui 8\n"], b"card dma report\n": [b"n 1\nOK\n"]}
        asked = []

        class Slow:
            def __contains__(self, line):
                return bool(replies.get(line))

            def __getitem__(self, line):
                if line == b"card dma report\n" and line not in asked:
                    time.sleep(tool.SILENCE_S + 0.5)  # a B6 save mid-pass
                asked.append(line)
                return replies[line][0]

        with FakeUnit(Slow(), on_answer=lambda: replies[asked[-1]].pop(0)) as u:
            r = run_tool(["card-wait", "ui", "8"], u.target, env={"CHIMERA_POLL_S": "0"})
        self.assertEqual((r.returncode, r.stdout), (0, b"n 1\n"), r.stderr)

    def test_card_wait_stops_at_a_refused_start(self):
        with FakeUnit({b"card dma burst\n": b"ERR beds\n"}) as u:
            r = run_tool(["card-wait", "burst"], u.target, env={"CHIMERA_POLL_S": "0"})
        self.assertEqual(r.returncode, 1)
        self.assertIn(b"ERR beds", r.stderr)
        self.assertEqual(u.requests, [b"card dma burst\n"])

    def test_shot_writes_a_png_of_the_pixels(self):
        px = bytes(range(256)) * 600  # 153 600 bytes
        with FakeUnit({b"shot\n": b"SHOT 240 320 rgb565be 153600\n" + px + b"OK\n"}) as u, tempfile.TemporaryDirectory() as d:
            r = run_tool(["shot"], u.target, cwd=d)
            path = pathlib.Path(d, r.stdout.decode().strip())
            self.assertEqual(path.parent, pathlib.Path(d))
            w, h, rgb = read_png(path)
        self.assertEqual((w, h), (480, 640))
        self.assertEqual(rgb_at(rgb, w, 0, 0), widen(px[0] << 8 | px[1]))
        self.assertEqual(rgb_at(rgb, w, 1, 1), widen(px[0] << 8 | px[1]), "2x nearest")
        self.assertEqual(rgb_at(rgb, w, 2, 0), widen(px[2] << 8 | px[3]))
        self.assertEqual(rgb_at(rgb, w, 0, 2), widen(px[480] << 8 | px[481]))
        self.assertEqual(widen(0xFFFF), (255, 255, 255))
        self.assertTrue(path.name.startswith("shot-") and not path.name.startswith("shot-raw-"))

    def test_shot_raw_asks_for_raw_and_names_it(self):
        px = bytes(153600)
        with FakeUnit({b"shot raw\n": b"SHOT 240 320 rgb565be 153600\n" + px + b"OK\n"}) as u, tempfile.TemporaryDirectory() as d:
            r = run_tool(["shot", "raw"], u.target, cwd=d)
        self.assertEqual(r.returncode, 0)
        self.assertIn(b"shot-raw-", r.stdout)

    def test_a_bad_shot_header_is_refused(self):
        with FakeUnit({b"shot\n": b"SHOT 240 320 rgb565be 999\n" + bytes(999) + b"OK\n"}) as u, tempfile.TemporaryDirectory() as d:
            r = run_tool(["shot"], u.target, cwd=d)
            self.assertEqual(os.listdir(d), [], "nothing written")
        self.assertEqual(r.returncode, 1)

    def test_a_shot_over_the_cap_is_refused_before_its_body(self):
        # 1024 x 513 x 2 is consistent but over 1 MiB; no body follows.
        with FakeUnit({b"shot\n": b"SHOT 1024 513 rgb565be 1050624\n"}) as u:
            r = run_tool(["shot"], u.target)
        self.assertEqual(r.returncode, 1)
        self.assertIn(b"is not a screen", r.stderr)

    def test_an_empty_shot_is_refused(self):
        with FakeUnit({b"shot\n": b"SHOT 0 320 rgb565be 0\nOK\n"}) as u, tempfile.TemporaryDirectory() as d:
            r = run_tool(["shot"], u.target, cwd=d)
            self.assertEqual(os.listdir(d), [])
        self.assertEqual(r.returncode, 1)

    def test_a_stalled_tail_is_drained_before_the_next_request(self):
        # The unit first sends the tail of an earlier, stalled shot, then answers.
        with FakeUnit({b"status\n": b"firmware x\nOK\n"}, preamble=b"\x00" * 5000) as u:
            r = run_tool(["status"], u.target)
        self.assertEqual((r.returncode, r.stdout), (0, b"firmware x\n"))

    def test_sim_target_is_the_desktop_console_address(self):
        src = (ROOT / "chimera-desktop/src/console.rs").read_text()
        self.assertIn('pub const ADDR: &str = "127.0.0.1:7341";', src)
        self.assertEqual(tool.target({"CHIMERA_USB": "sim"}), ("tcp", "127.0.0.1", 7341))

    def test_targets(self):
        self.assertEqual(tool.target({"CHIMERA_USB": "tcp:h:9"}), ("tcp", "h", 9))
        self.assertEqual(tool.target({"CHIMERA_USB": "/dev/x"}), ("tty", "/dev/x"))
        self.assertIn(tool.target({}), [("tty", "/dev/chimera"), ("tty", "/dev/ttyACM0")])

    def test_shot_path_names_the_kind_and_time(self):
        now = datetime.datetime(2026, 10, 2, 9, 5, 7)
        self.assertEqual(tool.shot_path(False, now).name, "shot-20261002-090507.png")
        self.assertEqual(tool.shot_path(True, now).name, "shot-raw-20261002-090507.png")

    def test_a_tty_without_permission_names_the_udev_rule(self):
        with tempfile.TemporaryDirectory() as d:
            tty = pathlib.Path(d, "ttyACM9")
            tty.write_bytes(b"")
            tty.chmod(0)
            if os.access(tty, os.R_OK):
                self.skipTest("running as root")
            r = run_tool(["status"], str(tty))
        self.assertEqual(r.returncode, 1)
        self.assertEqual(r.stderr.count(b"\n"), 1, r.stderr)
        self.assertIn(b"dialout", r.stderr)
        self.assertIn(b"/etc/udev/rules.d/70-chimera.rules", r.stderr)

    def test_udev_rule_matches_the_firmware_identity(self):
        rule = (ROOT / "tools/70-chimera.rules").read_text()
        usb = (ROOT / "chimera-board/src/usb.rs").read_text()
        self.assertIn("VID_PID: (u16, u16) = (0x0483, 0x5740)", usb)
        for want in (
            'ATTRS{idVendor}=="0483"',
            'ATTRS{idProduct}=="5740"',
            'ENV{ID_MM_DEVICE_IGNORE}="1"',
            'TAG+="uaccess"',
            'SYMLINK+="chimera"',
        ):
            self.assertIn(want, rule)

    def test_to_dfu_sends_dfu_and_waits_for_the_rom(self):
        with FakeSysfs({(0x0483, 0x5740)}) as fs, FakeUnit(
            {b"dfu\n": b"OK\n"}, on_answer=lambda: fs.replace({(0x0483, 0xDF11)}, after=0.3)
        ) as u:
            r = run_tool(["to-dfu"], u.target, sysfs=fs.root)
        self.assertEqual(r.returncode, 0, r.stderr)
        self.assertEqual(u.requests, [b"dfu\n"])

    def test_to_dfu_counts_a_lost_ok_when_the_rom_comes(self):
        # The port vanishes before OK arrives; DF11 then appears.
        with FakeSysfs({(0x0483, 0x5740)}) as fs, FakeUnit(
            {b"dfu\n": HANG_UP}, on_answer=lambda: fs.replace({(0x0483, 0xDF11)}, after=0.5)
        ) as u:
            r = run_tool(["to-dfu"], u.target, sysfs=fs.root)
        self.assertEqual(r.returncode, 0, r.stderr)

    def test_to_dfu_refused_stops_the_flash(self):
        with FakeSysfs({(0x0483, 0x5740)}) as fs, FakeUnit({b"dfu\n": b"ERR dfu is not in this build\n"}) as u:
            r = run_tool(["to-dfu"], u.target, sysfs=fs.root)
        self.assertEqual(r.returncode, 1)
        self.assertIn(b"ERR dfu is not in this build", r.stderr)

    def test_to_dfu_times_out_when_the_rom_never_comes(self):
        with FakeSysfs({(0x0483, 0x5740)}) as fs, FakeUnit({b"dfu\n": b"OK\n"}) as u:
            r = run_tool(["to-dfu"], u.target, sysfs=fs.root, env={"CHIMERA_DFU_WAIT": "1"})
        self.assertEqual(r.returncode, 1)
        self.assertIn(b"marker clobbered", r.stderr)
        self.assertIn(b"If the screen is blank", r.stderr)
        self.assertIn(b"dfu-util -a0 -d 0x0483:0xdf11 -s 0x8020000:leave -D '<file.bin>'", r.stderr)

    def test_to_dfu_with_the_jumper_sends_nothing(self):
        with FakeSysfs({(0x0483, 0xDF11)}) as fs, FakeUnit({}) as u:
            r = run_tool(["to-dfu"], u.target, sysfs=fs.root)
        self.assertEqual((r.returncode, u.requests), (0, []))

    def test_to_dfu_with_both_ids_sends_nothing(self):
        with FakeSysfs({(0x0483, 0x5740), (0x0483, 0xDF11)}) as fs, FakeUnit({b"dfu\n": b"OK\n"}) as u:
            r = run_tool(["to-dfu"], u.target, sysfs=fs.root)
        self.assertEqual((r.returncode, u.requests), (0, []))

    def test_to_dfu_fails_at_once_when_the_listed_console_wont_open(self):
        with FakeSysfs({(0x0483, 0x5740)}) as fs:
            t = time.monotonic()
            r = run_tool(["to-dfu"], "tcp:127.0.0.1:9", sysfs=fs.root)
            took = time.monotonic() - t
        self.assertEqual(r.returncode, 1)
        self.assertIn(b"no console at 127.0.0.1:9", r.stderr)
        self.assertLess(took, 1.5)

    def test_to_dfu_silence_after_dfu_is_no_answer(self):
        with FakeSysfs({(0x0483, 0x5740)}) as fs, FakeUnit({}) as u:
            r = run_tool(["to-dfu"], u.target, sysfs=fs.root)
        self.assertEqual(r.returncode, 1)
        self.assertIn(b"no answer from", r.stderr)
        self.assertNotIn(b"marker clobbered", r.stderr)

    def test_wait_console_sees_it_come_back(self):
        with FakeSysfs(set()) as fs:
            fs.replace({(0x0483, 0x5740)}, after=0.3)
            r = run_tool(["wait-console", "5"], "tcp:127.0.0.1:9", sysfs=fs.root)
        self.assertEqual(r.returncode, 0, r.stderr)

    def test_wait_console_gives_up(self):
        with FakeSysfs({(0x0483, 0xDF11)}) as fs:
            r = run_tool(["wait-console", "0.3"], "tcp:127.0.0.1:9", sysfs=fs.root)
        self.assertEqual(r.returncode, 1)
        self.assertIn(b"console not back", r.stderr)

    def test_to_dfu_without_a_console_prints_the_jumper(self):
        with FakeSysfs(set()) as fs:
            r = run_tool(["to-dfu"], "tcp:127.0.0.1:9", sysfs=fs.root)
        self.assertEqual(r.returncode, 0)
        self.assertIn(b"bridge BOOT0", r.stdout + r.stderr)

    def test_to_dfu_matches_the_firmware_identity(self):
        self.assertEqual(tool.CONSOLE_ID, (0x0483, 0x5740))
        self.assertEqual(tool.ROM_DFU_ID, (0x0483, 0xDF11))
        just = (ROOT / "Justfile").read_text()
        # `flash` and `flash-fault` go through `update` (its DFU is the tool's).
        for recipe in ("flash-bench area",):
            body = just.split("\n" + recipe, 1)[1].split("\n\n", 1)[0]
            self.assertLess(body.index("to-dfu"), body.index("dfu-util"), recipe)
            self.assertIn("-s 0x8020000:leave", body, recipe)
            self.assertIn("set -euo pipefail", body, recipe)
            self.assertIn('"$rc" -eq 74', body, recipe)
            self.assertIn("File downloaded successfully", body, recipe)
        fault = just.split("\nflash-fault:", 1)[1].split("\n\n", 1)[0]
        self.assertIn("chimera-usb.py update target/chimera-fault.bin target/chimera-fault.bk2", fault)

    def test_the_justfile_never_touches_the_option_bytes(self):
        just = (ROOT / "Justfile").read_text()
        self.assertEqual(re.findall(r"-a\s*1\b|--alt[ =]1\b", just), [])
        alts = re.findall(r"^\s+(?:rc=0 && )?dfu-util (\S+)", just, re.M)
        self.assertGreaterEqual(len(alts), 3)
        self.assertEqual(set(alts), {"-a0"})

    def test_backup_bootloader_refuses_to_overwrite(self):
        just = shutil.which("just")
        if not just:
            self.skipTest("no just")
        with tempfile.TemporaryDirectory() as home, FakeSysfs(set()) as fs:
            bindir = pathlib.Path(home, "bin")
            bindir.mkdir()
            ran = pathlib.Path(home, "dfu-util-ran")
            fake = bindir / "dfu-util"  # never the real one, whatever happens
            fake.write_text("#!/bin/sh\ntouch %s\nexit 99\n" % ran)
            fake.chmod(0o755)
            backups = pathlib.Path(home, "chimera-backups")
            backups.mkdir()
            old = backups / ("preenfm3-bootloader-%s.bin" % datetime.date.today().isoformat())
            old.write_bytes(b"keep me")
            env = dict(os.environ, HOME=home, CHIMERA_SYSFS=fs.root, PATH="%s:%s" % (bindir, os.environ["PATH"]))
            r = subprocess.run(
                [just, "--justfile", str(ROOT / "Justfile"), "--working-directory", str(ROOT), "backup-bootloader"],
                env=env, capture_output=True, timeout=30,
            )
            self.assertNotEqual(r.returncode, 0)
            self.assertIn(b"not overwriting", r.stderr)
            self.assertEqual(old.read_bytes(), b"keep me")
            self.assertFalse(ran.exists())


class NoSysfs(unittest.TestCase):
    """macOS/Windows: the unit is found by pyserial and dfu-util -l."""

    def test_wait_console_sees_it_come_back(self):
        with FakePorts([]) as fp:
            fp.replace(["0483:5740"], [], after=0.3)
            r = run_tool(["wait-console", "5"], "tcp:127.0.0.1:9", env=fp.env)
        self.assertEqual(r.returncode, 0, r.stderr)

    def test_wait_console_gives_up(self):
        with FakePorts([], ["0483:df11"]) as fp:
            r = run_tool(["wait-console", "0.3"], "tcp:127.0.0.1:9", env=fp.env)
        self.assertEqual(r.returncode, 1)
        self.assertIn(b"console not back", r.stderr)

    def test_to_dfu_sends_dfu_and_waits_for_the_rom(self):
        with FakePorts(["0483:5740"]) as fp, FakeUnit(
            {b"dfu\n": b"OK\n"}, on_answer=lambda: fp.replace([], ["0483:df11"], after=0.3)
        ) as u:
            r = run_tool(["to-dfu"], u.target, env=fp.env)
        self.assertEqual((r.returncode, u.requests), (0, [b"dfu\n"]))

    def test_to_dfu_with_the_rom_listed_sends_nothing(self):
        with FakePorts([], ["0483:df11"]) as fp, FakeUnit({}) as u:
            r = run_tool(["to-dfu"], u.target, env=fp.env)
        self.assertEqual((r.returncode, u.requests), (0, []))

    def test_to_dfu_without_a_console_prints_the_jumper(self):
        with FakePorts(["10c4:ea60"]) as fp:  # someone else's serial port
            r = run_tool(["to-dfu"], "tcp:127.0.0.1:9", env=fp.env)
        self.assertEqual(r.returncode, 0)
        self.assertIn(b"bridge BOOT0", r.stdout + r.stderr)

    def test_dfu_listing_counts_a_device_once_whatever_its_alt_settings(self):
        with FakePorts([], ["0483:df11"]) as fp:
            saved = os.environ["PATH"]
            os.environ["PATH"] = fp.env["PATH"]
            try:
                self.assertEqual(len(tool.dfu_listing()), 1)
            finally:
                os.environ["PATH"] = saved

    def test_target_takes_the_only_listed_console(self):
        with FakePorts(["0483:5740", "10c4:ea60"], names=["COM7", "COM9"]) as fp:
            r = run_tool(["wait-console", "0.1"], "tcp:127.0.0.1:9", env=fp.env)
            self.assertEqual(r.returncode, 0)
            t = self.target(fp.env)
        self.assertEqual(t, tool.Tty("tty", "COM7"))

    def test_target_refuses_several_consoles_and_lists_them(self):
        with FakePorts(["0483:5740", "0483:5740"], names=["COM7", "COM8"]) as fp:
            with self.assertRaises(SystemExit) as cm, contextlib.redirect_stderr(io.StringIO()) as err:
                self.target(fp.env)
        self.assertEqual(cm.exception.code, 1)
        self.assertIn("COM7, COM8", err.getvalue())
        self.assertIn("CHIMERA_USB", err.getvalue())

    def test_target_with_no_console_keeps_the_default(self):
        with FakePorts(["10c4:ea60"], names=["COM9"]) as fp:
            self.assertEqual(self.target(fp.env).kind, "tty")

    def test_chimera_usb_still_overrides(self):
        with FakePorts(["0483:5740"], names=["COM7"]) as fp:
            self.assertEqual(self.target(dict(fp.env, CHIMERA_USB="COM3")), tool.Tty("tty", "COM3"))

    def target(self, env):
        saved = sys.path[:]
        sys.path.insert(0, env["PYTHONPATH"])
        for m in [m for m in sys.modules if m == "serial" or m.startswith("serial.")]:
            del sys.modules[m]
        try:
            return tool.target(env)
        finally:
            sys.path[:] = saved
            for m in [m for m in sys.modules if m == "serial" or m.startswith("serial.")]:
                del sys.modules[m]

    def test_conn_over_pyserial_where_there_is_no_tty(self):
        class Serial:  # a pyserial look-alike over a socket to the FakeUnit
            def __init__(self, path, timeout=None):
                host, port = path.split(":")
                self.s = socket.create_connection((host, int(port)))
                self.timeout = timeout
                self.in_waiting = 0

            def read(self, n):
                self.s.settimeout(self.timeout)
                try:
                    return self.s.recv(n)
                except socket.timeout:
                    return b""

            def write(self, d):
                self.s.sendall(d)

            def close(self):
                self.s.close()

        mod = types.ModuleType("serial")
        mod.Serial = Serial
        saved = tool.tty, sys.modules.get("serial")
        tool.tty, sys.modules["serial"] = None, mod
        try:
            with FakeUnit({b"dfu\n": b"OK\n"}) as u:
                conn = tool.Conn(tool.Tty("tty", u.target[4:]))
                try:
                    tool.send(conn, "dfu")
                    self.assertEqual(tool.answer(conn), (tool.Status.OK, b""))
                    self.assertEqual(conn.read(0.05), b"")
                finally:
                    conn.close()
        finally:
            tool.tty = saved[0]
            if saved[1] is None:
                del sys.modules["serial"]
            else:
                sys.modules["serial"] = saved[1]


    def test_missing_pyserial_names_it(self):
        with FakePorts([], pyserial=False) as fp:
            r = run_tool(["wait-console", "0.3"], "tcp:127.0.0.1:9", env=fp.env)
        self.assertEqual(r.returncode, 1)
        self.assertIn(b"pip install pyserial", r.stderr)


class PutUnit:
    """A console that speaks `put` as the unit does: `READY` (or `refuse`
    first), base64 lines until the size is in, then `OK` if the CRC
    matches, else `ERR put: CRC mismatch`; `after` replaces that answer.
    `silent` says nothing after READY. Also answers `ls` with `listing`.
    A TAPES path takes its data in chunks, each ended by `end <crc32>` and
    answered `ACK <bytes so far>`, or `ERR put: chunk` at the chunk
    `bad_chunk` names; `present` answers `OK PRESENT` before any data.
    The first `busy` puts answer `ERR busy`; `answers` maps other request
    lines to their answers. `refuse_once`: only the first put is refused;
    `after_once`: only the first put's answer is `after`."""

    def __init__(self, refuse=None, after=None, silent=False, listing=b"OK\n", present=False, bad_chunk=None, busy=0, answers=None, refuse_once=False, after_once=False):
        self.answers = answers or {}
        self.refuse, self.after, self.silent, self.listing = refuse, after, silent, listing
        self.refuse_once, self.after_once = refuse_once, after_once
        self.busy = busy
        self.present, self.bad_chunk = present, bad_chunk
        self.requests, self.data, self.ends = [], b"", []
        self.server = socket.create_server(("127.0.0.1", 0))
        self.server.settimeout(0.1)
        self.target = "tcp:127.0.0.1:%d" % self.server.getsockname()[1]
        self.stop = threading.Event()
        self.thread = threading.Thread(target=self._serve, daemon=True)

    def _lines(self, conn):
        buf = b""
        while not self.stop.is_set():
            while b"\n" in buf:
                line, buf = buf.split(b"\n", 1)
                yield line
            try:
                data = conn.recv(65536)
            except TimeoutError:
                continue
            if not data:
                return
            buf += data

    def _serve(self):
        while not self.stop.is_set():
            try:
                conn, _ = self.server.accept()
            except TimeoutError:
                continue
            with conn:
                conn.settimeout(0.1)
                lines = self._lines(conn)
                for line in lines:
                    self.requests.append(line)
                    words = line.split()
                    if words[:1] == [b"ls"]:
                        conn.sendall(self.listing)
                    if line in self.answers:
                        conn.sendall(self.answers[line])
                    if words[:1] != [b"put"]:
                        continue
                    if self.busy:
                        self.busy -= 1
                        conn.sendall(b"ERR busy\n")
                        continue
                    if self.refuse:
                        conn.sendall(self.refuse)
                        if self.refuse_once:
                            self.refuse = None
                        continue
                    size, crc = int(words[2]), int(words[3], 16)
                    if self.present:
                        conn.sendall(b"OK PRESENT\n")
                        continue
                    conn.sendall(b"READY\n")
                    chunk = tool.PUT_CHUNK if words[1].upper().startswith(b"/CHIMERA/TAPES/") else size
                    # `data` keeps every put's bytes in turn; this one's from `base`.
                    base = len(self.data)
                    bad = False
                    while len(self.data) - base < size and not bad:
                        start = len(self.data)
                        end = min(start + chunk, base + size)
                        while len(self.data) < end:
                            ln = next(lines)
                            assert len(ln) <= 64 and len(ln) % 4 == 0, ln
                            self.data += base64.b64decode(ln, validate=True)
                        if chunk == size:
                            break
                        ln = next(lines)
                        self.ends.append(ln)
                        if len(self.ends) == self.bad_chunk or ln != b"end %08x" % zlib.crc32(self.data[start:end]):
                            conn.sendall(b"ERR put: chunk\n")
                            bad = True
                        else:
                            conn.sendall(b"ACK %d\n" % (end - base))
                    if self.silent or bad:
                        continue
                    mine = self.data[base:]
                    ok = zlib.crc32(mine) == crc and len(mine) == size
                    conn.sendall(self.after or (b"OK\n" if ok else b"ERR put: CRC mismatch\n"))
                    if self.after_once:
                        self.after = None

    def __enter__(self):
        self.thread.start()
        return self

    def __exit__(self, *exc):
        self.stop.set()
        self.thread.join()
        self.server.close()


class Put(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.addCleanup(self.tmp.cleanup)

    def local(self, name, data):
        p = pathlib.Path(self.tmp.name, name)
        p.write_bytes(data)
        return str(p)

    def test_put_sends_size_crc_and_the_data_once(self):
        data = bytes((i * 7) % 251 for i in range(130_000))
        f = self.local("AVRIL14.A", data)
        with PutUnit() as u:
            r = run_tool(["put", f, "/CHIMERA/PROJECTS/P0000014.A"], u.target)
        self.assertEqual(r.returncode, 0, r.stderr)
        self.assertEqual(u.data, data)
        self.assertEqual(u.requests[0], b"put /CHIMERA/PROJECTS/P0000014.A 130000 %08x" % zlib.crc32(data))
        self.assertEqual(sum(1 for x in u.requests if x.startswith(b"put ")), 1)
        self.assertEqual(r.stdout, b"/CHIMERA/PROJECTS/P0000014.A 130000\n")
        self.assertIn(b"100% 130000 of 130000 bytes", r.stderr)

    def test_a_remote_directory_takes_the_local_name(self):
        f = self.local("avril14.a", b"abc")
        with PutUnit() as u:
            r = run_tool(["put", f, "/CHIMERA/PROJECTS/"], u.target)
        self.assertEqual(r.returncode, 0, r.stderr)
        self.assertTrue(u.requests[0].startswith(b"put /CHIMERA/PROJECTS/AVRIL14.A 3 "))

    def map_file(self, name):
        head = b"CHIM\x01\x00\x07\x00\x01\x00\x00\x00" + name.ljust(16, b"\0")
        return head + b"\0\0\0\0"

    def test_a_map_goes_under_its_name_s_stem(self):
        # The unit's stem for these names (controller_map_test).
        for name, stem in ((b"FADERFOX EC4", b"FADE3C04"), (b"-", b"MBC34")):
            f = self.local("my.map", self.map_file(name))
            with PutUnit() as u:
                r = run_tool(["put", f, "/CHIMERA/MAPS/"], u.target)
            self.assertEqual(r.returncode, 0, r.stderr)
            self.assertTrue(u.requests[0].startswith(b"put /CHIMERA/MAPS/%s.A 32 " % stem), u.requests)

    def test_a_file_that_is_no_map_is_refused_here(self):
        sound = bytearray(self.map_file(b"PAD"))
        sound[6] = 1
        for data in (bytes(sound), b"CHIM"):
            f = self.local("x.map", data)
            with PutUnit() as u:
                r = run_tool(["put", f, "/CHIMERA/MAPS/"], u.target)
            self.assertEqual(r.returncode, 1)
            self.assertIn(b"not a controller map", r.stderr)
            self.assertEqual(u.requests, [])

    def test_a_map_over_4_kib_is_refused_here(self):
        f = self.local("BIG.A", bytes(tool.PUT_TUNING_MAX + 1))
        with PutUnit() as u:
            r = run_tool(["put", f, "/CHIMERA/MAPS/BIG.A"], u.target)
        self.assertEqual(r.returncode, 1)
        self.assertEqual(u.requests, [])

    def get_answer(self, data, crc=None):
        lines = b"".join(base64.b64encode(data[i : i + 48]) + b"\n" for i in range(0, len(data), 48))
        crc = zlib.crc32(data) if crc is None else crc
        return b"GET %d\n%sCRC %08x\nOK\n" % (len(data), lines, crc)

    def test_get_writes_the_file_checked(self):
        data = self.map_file(b"FADERFOX EC4") + os.urandom(100)
        out = pathlib.Path(self.tmp.name, "ec4.map")
        with FakeUnit({b"get /CHIMERA/MAPS/FADE3C04\n": self.get_answer(data)}) as u:
            r = run_tool(["get", "/CHIMERA/MAPS/FADE3C04", str(out)], u.target)
        self.assertEqual(r.returncode, 0, r.stderr)
        self.assertEqual(out.read_bytes(), data)
        # Never over a file already there.
        with FakeUnit({b"get /CHIMERA/MAPS/FADE3C04\n": self.get_answer(data)}) as u:
            r = run_tool(["get", "/CHIMERA/MAPS/FADE3C04", str(out)], u.target)
        self.assertEqual(r.returncode, 1)

    def test_get_refuses_a_damaged_file_and_passes_an_err(self):
        out = pathlib.Path(self.tmp.name, "bad.map")
        bad = self.get_answer(b"x" * 60, crc=1)
        with FakeUnit({b"get /CHIMERA/MAPS/A\n": bad, b"get /CHIMERA/MAPS/B\n": b"ERR get: not found\n"}) as u:
            r = run_tool(["get", "/CHIMERA/MAPS/A", str(out)], u.target)
            self.assertEqual(r.returncode, 1)
            self.assertIn(b"damaged", r.stderr)
            r = run_tool(["get", "/CHIMERA/MAPS/B", str(out)], u.target)
            self.assertEqual(r.returncode, 1)
            self.assertIn(b"ERR get: not found", r.stderr)
        self.assertFalse(out.exists())

    def test_an_empty_file_puts(self):
        f = self.local("E.A", b"")
        with PutUnit() as u:
            r = run_tool(["put", f, "/CHIMERA/PROJECTS/E.A"], u.target)
        self.assertEqual(r.returncode, 0, r.stderr)
        self.assertEqual(u.requests, [b"put /CHIMERA/PROJECTS/E.A 0 00000000"])

    def test_a_refusal_before_ready_sends_no_data(self):
        f = self.local("S.A", b"x" * 1000)
        refusal = b"ERR put: would leave under 1 MiB free\n"
        with PutUnit(refuse=refusal) as u:
            r = run_tool(["put", f, "/CHIMERA/SOUNDS/S.A"], u.target)
        self.assertEqual(r.returncode, 1)
        self.assertIn(b"ERR put: would leave under 1 MiB free", r.stderr)
        self.assertEqual(len(u.requests), 1, "no data, no retry")

    def test_an_err_after_the_data_fails_without_retry(self):
        f = self.local("S.A", b"y" * 5000)
        with PutUnit(after=b"ERR put: CARD TIMEOUT\n") as u:
            r = run_tool(["put", f, "/CHIMERA/SOUNDS/S.A"], u.target)
        self.assertEqual(r.returncode, 1)
        self.assertTrue(r.stderr.endswith(b"ERR put: CARD TIMEOUT\n"), r.stderr)
        self.assertEqual(sum(1 for x in u.requests if x.startswith(b"put ")), 1)

    def test_a_file_over_the_limit_is_refused_here(self):
        f = self.local("BIG.A", bytes(tool.PUT_MAX + 1))
        with PutUnit() as u:
            r = run_tool(["put", f, "/CHIMERA/SOUNDS/BIG.A"], u.target)
        self.assertEqual(r.returncode, 1)
        self.assertIn(b"put takes at most 1048576", r.stderr)
        self.assertEqual(u.requests, [])

    def test_a_missing_local_file_fails(self):
        r = run_tool(["put", str(pathlib.Path(self.tmp.name, "NOPE.A")), "/CHIMERA/SOUNDS/"], "tcp:127.0.0.1:9")
        self.assertEqual(r.returncode, 1)
        self.assertIn(b"put: ", r.stderr)

    def test_silence_after_the_data_is_no_answer(self):
        with PutUnit(silent=True) as u:
            conn = tool.Conn(tool.target({"CHIMERA_USB": u.target}))
            saved = tool.PUT_WAIT_S
            tool.PUT_WAIT_S = 0.3
            try:
                with self.assertRaises(tool.NoAnswer):
                    tool.put(conn, b"z" * 100, "/CHIMERA/SOUNDS/Z.A")
            finally:
                tool.PUT_WAIT_S = saved
                conn.close()

    def test_lines_carry_48_bytes_in_base64(self):
        data = os.urandom(1000)
        lines = list(tool.put_lines(data))
        self.assertTrue(all(len(x) <= 65 and x.endswith(b"\n") for x in lines))
        self.assertEqual(b"".join(base64.b64decode(x) for x in lines), data)

    def test_a_source_goes_in_chunks_each_ended_and_acked(self):
        data = bytes((i * 13) % 251 for i in range(600_000))
        f = self.local("0BADF00D.SRC", data)
        with PutUnit() as u:
            r = run_tool(["put", f, "/CHIMERA/TAPES/"], u.target)
        self.assertEqual(r.returncode, 0, r.stderr)
        self.assertEqual(u.data, data)
        self.assertEqual(u.requests[0], b"put /CHIMERA/TAPES/0BADF00D.SRC 600000 %08x" % zlib.crc32(data))
        c = tool.PUT_CHUNK
        self.assertEqual(u.ends, [b"end %08x" % zlib.crc32(data[i : i + c]) for i in range(0, len(data), c)])
        self.assertEqual(len(u.ends), 3)
        self.assertEqual(r.stdout, b"/CHIMERA/TAPES/0BADF00D.SRC 600000\n")
        self.assertIn(b"100% 600000 of 600000 bytes", r.stderr)

    def test_put_beds_path(self):
        data = bytes((i * 11) % 251 for i in range(5_000))
        f = self.local("BEDS.CHK", data)
        with PutUnit() as u:
            r = run_tool(["put", f, "/CHIMERA/BENCH/"], u.target)
        self.assertEqual(r.returncode, 0, r.stderr)
        self.assertEqual(u.data, data)
        self.assertEqual(u.requests[0], b"put /CHIMERA/BENCH/BEDS.CHK 5000 %08x" % zlib.crc32(data))
        self.assertEqual(u.ends, [], "a whole file, not chunks")
        self.assertEqual(r.stdout, b"/CHIMERA/BENCH/BEDS.CHK 5000\n")

    def test_tuning_puts_a_scala_file_and_its_map_under_the_scales_stem(self):
        scl = b"! pelog\nPelog\n2\n120.\n2/1\n"
        kbm = b"0\n0\n127\n60\n69\n432.0\n2\n"
        f, k = self.local("pelog.scl", scl), self.local("java432.kbm", kbm)
        with PutUnit() as u:
            r = run_tool(["tuning", f, k], u.target)
        self.assertEqual(r.returncode, 0, r.stderr)
        self.assertEqual(u.requests[0], b"put /CHIMERA/TUNINGS/PELOG.SCL %d %08x" % (len(scl), zlib.crc32(scl)))
        self.assertEqual(u.requests[1], b"put /CHIMERA/TUNINGS/PELOG.KBM %d %08x" % (len(kbm), zlib.crc32(kbm)))
        self.assertEqual(u.data, scl + kbm)
        self.assertEqual(r.stdout, b"/CHIMERA/TUNINGS/PELOG.SCL %d\n/CHIMERA/TUNINGS/PELOG.KBM %d\n" % (len(scl), len(kbm)))

    def test_rm_takes_a_tuning_file_off_the_card(self):
        self.assertIn("rm also /CHIMERA/TUNINGS/<NAME>.SCL|KBM", tool.__doc__)
        line = b"rm /CHIMERA/TUNINGS/PELOG.SCL"
        self.assertEqual(tool.first_wait(line.decode()), tool.LS_WAIT_S)
        with PutUnit(answers={line: b"OK\n"}) as u:
            r = run_tool(["rm", "/CHIMERA/TUNINGS/PELOG.SCL"], u.target)
        self.assertEqual(r.returncode, 0, r.stderr)
        self.assertEqual(u.requests, [line])

    def test_tuning_refuses_a_name_past_8_3_and_a_file_past_4_kib(self):
        f = self.local("big.scl", bytes(4 * 1024 + 1))
        long = self.local("bohlen-pierce.scl", b"x\n1\n2/1\n")
        txt = self.local("ok.txt", b"x\n1\n2/1\n")
        with PutUnit() as u:
            big = run_tool(["tuning", f], u.target)
            named = run_tool(["tuning", long], u.target)
            other = run_tool(["tuning", txt], u.target)
            none = run_tool(["tuning"], u.target)
        self.assertEqual(big.returncode, 1)
        self.assertIn(b"put takes at most 4096", big.stderr)
        self.assertEqual(named.returncode, 1)
        self.assertIn(b"BOHLEN-PIERCE is not an 8.3 name: rename it to 1-8 of A-Z and 0-9", named.stderr)
        self.assertEqual(other.returncode, 1)
        self.assertIn(b"tuning takes <file.scl> [<file.kbm>]", other.stderr)
        self.assertIn(b"tuning takes <file.scl> [<file.kbm>]", none.stderr)
        self.assertEqual(u.requests, [])

    def test_a_beds_table_over_9_kib_is_refused_before_sending(self):
        f = self.local("BEDS.CHK", bytes(9 * 1024 + 1))
        with PutUnit() as u:
            r = run_tool(["put", f, "/CHIMERA/BENCH/BEDS.CHK"], u.target)
        self.assertEqual(r.returncode, 1)
        self.assertIn(b"put takes at most 9216", r.stderr)
        self.assertEqual(u.requests, [])

    def test_a_project_never_takes_the_source_protocol(self):
        data = bytes(300_000)
        f = self.local("P.A", data)
        with PutUnit() as u:
            r = run_tool(["put", f, "/CHIMERA/PROJECTS/P0000001.A"], u.target)
        self.assertEqual(r.returncode, 0, r.stderr)
        self.assertEqual(u.ends, [])
        self.assertFalse(any(x.startswith(b"end ") for x in u.requests))

    def test_a_source_on_the_card_answers_present_and_sends_nothing(self):
        f = self.local("0BADF00D.SRC", b"s" * 5000)
        with PutUnit(present=True) as u:
            r = run_tool(["put", f, "/CHIMERA/TAPES/"], u.target)
        self.assertEqual(r.returncode, 0, r.stderr)
        self.assertEqual(r.stdout, b"/CHIMERA/TAPES/0BADF00D.SRC 5000 PRESENT\n")
        self.assertEqual(len(u.requests), 1, "no data")

    def test_a_refused_chunk_stops_the_put_without_retry(self):
        data = bytes(600_000)
        f = self.local("0BADF00D.SRC", data)
        with PutUnit(bad_chunk=2) as u:
            r = run_tool(["put", f, "/CHIMERA/TAPES/"], u.target)
        self.assertEqual(r.returncode, 1)
        self.assertTrue(r.stderr.endswith(b"ERR put: chunk\n"), r.stderr)
        self.assertEqual(len(u.ends), 2, "no third chunk")
        self.assertEqual(sum(1 for x in u.requests if x.startswith(b"put ")), 1)

    def test_ls_prints_the_listing_and_waits_for_the_card(self):
        self.assertEqual(tool.first_wait("ls"), tool.LS_WAIT_S)
        self.assertEqual(tool.first_wait("sweep"), tool.SWEEP_WAIT_S)
        self.assertEqual(tool.first_wait("rm /CHIMERA/SOUNDS/S0000001"), tool.LS_WAIT_S)
        self.assertEqual(tool.first_wait("get /chimera/sounds/s0000001"), tool.LS_WAIT_S)
        self.assertGreaterEqual(tool.SWEEP_WAIT_S, 1.5 + 10)
        self.assertEqual(tool.first_wait("status"), tool.SILENCE_S)
        with PutUnit(listing=b"P0000014.A 130000\nOK\n") as u:
            r = run_tool(["ls"], u.target)
        self.assertEqual(r.returncode, 0, r.stderr)
        self.assertEqual(r.stdout, b"P0000014.A 130000\n")
        self.assertEqual(u.requests, [b"ls"])

    def test_busy_is_retried(self):
        f = self.local("S.A", b"q" * 300)
        with PutUnit(busy=2) as u:
            start = time.monotonic()
            r = run_tool(["put", f, "/CHIMERA/SOUNDS/S0000003.A"], u.target)
        self.assertEqual(r.returncode, 0, r.stderr)
        self.assertEqual(sum(1 for x in u.requests if x.startswith(b"put ")), 3)
        self.assertEqual(u.data, b"q" * 300)
        self.assertGreaterEqual(time.monotonic() - start, 0.2 + 0.4, "200 ms, doubling")

    def test_busy_gives_up_after_five_tries(self):
        f = self.local("S.A", b"q" * 30)
        saved = tool.BUSY_WAIT_S
        tool.BUSY_WAIT_S = 0.01
        try:
            with PutUnit(busy=9) as u:
                conn = tool.Conn(tool.target({"CHIMERA_USB": u.target}))
                try:
                    status, body = tool.retry_busy(lambda: tool.put(conn, b"q" * 30, "/CHIMERA/SOUNDS/S0000003.A"))
                finally:
                    conn.close()
        finally:
            tool.BUSY_WAIT_S = saved
        self.assertIs(status, tool.Status.ERR)
        self.assertEqual(body, b"ERR busy")
        self.assertEqual(sum(1 for x in u.requests if x.startswith(b"put ")), tool.BUSY_TRIES)
        self.assertEqual(tool.BUSY_TRIES, 5)

    def test_a_request_is_retried_while_busy(self):
        replies = [b"ERR busy\n", b"S0000001.A 120\nOK\n"]

        class Next:
            def __contains__(self, _):
                return bool(replies)

            def __getitem__(self, _):
                return replies[0]

        with FakeUnit(Next(), on_answer=lambda: replies.pop(0)) as u:
            r = run_tool(["ls", "sounds"], u.target)
        self.assertEqual(r.returncode, 0, r.stderr)
        self.assertEqual(r.stdout, b"S0000001.A 120\n")
        self.assertEqual(u.requests, [b"ls sounds\n"] * 2)

    def test_a_sound_takes_the_top_user_id_plus_one(self):
        f = self.local("bass.snd", b"s" * 200)
        listing = b"S0000002.A 200\nS0000007.B 200\nS0000007.A 200\nS9000001.A 200\nREADME 2\nOK\n"
        with PutUnit(listing=listing) as u:
            r = run_tool(["put", f, "/chimera/sounds/"], u.target)
        self.assertEqual(r.returncode, 0, r.stderr)
        self.assertEqual(u.requests[0], b"ls sounds")
        self.assertTrue(u.requests[1].startswith(b"put /CHIMERA/SOUNDS/S0000008.A 200 "), u.requests)
        self.assertEqual(r.stdout, b"/CHIMERA/SOUNDS/S0000008.A 200\n")

    def test_a_sound_onto_an_empty_card_is_the_first_id(self):
        f = self.local("bass.snd", b"s" * 20)
        with PutUnit(listing=b"ERR ls: FILE NOT FOUND\n") as u:
            r = run_tool(["put", f, "/CHIMERA/SOUNDS/"], u.target)
        self.assertEqual(r.returncode, 0, r.stderr)
        self.assertTrue(u.requests[1].startswith(b"put /CHIMERA/SOUNDS/S0000001.A 20 "), u.requests)




SEAL = bytes(range(1, 9))
CONSOLE = {(0x0483, 0x5740)}


class Bank2(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.addCleanup(self.tmp.cleanup)
        self.bk2 = bytearray(b"CHIMERA2" + bytes(16) + SEAL + bytes(224) + b"body" * 100)

    def local(self, name="chimera.bk2", data=None):
        p = pathlib.Path(self.tmp.name, name)
        p.write_bytes(self.bk2 if data is None else data)
        return str(p)

    def run_bank2(self, unit, name="chimera.bk2"):
        with FakeSysfs(CONSOLE) as fs:
            return run_tool(["bank2", self.local(name)], unit.target, sysfs=fs.root)

    def status(self, seal=SEAL, state="open"):
        return {b"bank2": b"bank2 %s 0.2.0 02e440e2 seal=%s\nOK\n" % (state.encode(), seal.hex().encode())}

    def test_refuses_a_name_not_ending_bk2(self):
        with PutUnit() as u:
            r = self.run_bank2(u, "chimera.bin")
        self.assertEqual(r.returncode, 1)
        self.assertIn(b".bk2", r.stderr)
        self.assertEqual(u.requests, [])

    def test_an_open_matching_seal_sends_no_put(self):
        with PutUnit(answers=self.status()) as u:
            r = self.run_bank2(u)
        self.assertEqual(r.returncode, 0, r.stderr)
        self.assertEqual(r.stdout, b"OK already installed\n")
        self.assertEqual(u.requests, [b"bank2"])

    def test_puts_then_installs_and_exits_0_on_open(self):
        answers = self.status(bytes(8), "empty")
        answers[b"bank2 install"] = b"audio overruns 0 -> 0 blocks +40\nOK bank2 open 0.2.0 02e440e2\n"
        answers[b"status"] = b"bank2 open 0.2.0 02e440e2\nOK\n"
        with PutUnit(answers=answers) as u:
            r = self.run_bank2(u)
        self.assertEqual(r.returncode, 0, r.stderr)
        self.assertEqual(u.requests[0], b"bank2")
        self.assertTrue(u.requests[1].startswith(b"put /CHIMERA/SYSTEM/BANK2.BK2 %d " % len(self.bk2)))
        self.assertEqual(u.requests[-2:], [b"bank2 install", b"status"])
        self.assertEqual(u.data, bytes(self.bk2))
        self.assertEqual(r.stdout, b"audio overruns 0 -> 0 blocks +40\nOK bank2 open 0.2.0 02e440e2\n")

    def test_an_install_that_opens_waits_for_the_restart(self):
        # private #1064: the unit restarts once its install opens the door; the
        # tool says so and returns once the console answers again.
        answers = self.status(bytes(8), "empty")
        answers[b"bank2 install"] = b"OK bank2 open 0.2.0 02e440e2\n"
        answers[b"status"] = b"bank2 open 0.2.0 02e440e2\nOK\n"
        with PutUnit(answers=answers) as u:
            r = self.run_bank2(u)
        self.assertEqual(r.returncode, 0, r.stderr)
        self.assertEqual(u.requests[-2:], [b"bank2 install", b"status"])
        self.assertIn(b"restarting", r.stderr)

    def test_unsaved_changes_refuse_plainly(self):
        answers = self.status(bytes(8), "empty")
        answers[b"bank2 install"] = b"ERR bank2: unsaved changes, save first\n"
        with PutUnit(answers=answers) as u:
            r = self.run_bank2(u)
        self.assertEqual(r.returncode, 1)
        self.assertEqual(r.stderr.strip().splitlines()[-1], b"ERR bank2: unsaved changes, save first")
        self.assertNotIn(b"status", u.requests)

    def test_a_seal_that_differs_installs(self):
        answers = self.status(bytes(range(9, 17)))
        answers[b"bank2 install"] = b"OK bank2 open v\n"
        answers[b"status"] = b"bank2 open v\nOK\n"
        with PutUnit(answers=answers) as u:
            r = self.run_bank2(u)
        self.assertEqual(r.returncode, 0, r.stderr)
        self.assertIn(b"bank2 install", u.requests)

    def test_a_file_for_another_firmware_exits_2_at_put(self):
        with PutUnit(answers=self.status(bytes(8), "empty"), after=b"OK staged: needs firmware 0.3.0\n") as u:
            r = self.run_bank2(u)
        self.assertEqual(r.returncode, 2, r.stderr)
        self.assertIn(b"staged: needs firmware 0.3.0", r.stderr)
        self.assertNotIn(b"bank2 install", u.requests)

    def test_a_file_for_another_firmware_exits_2_at_install(self):
        answers = self.status(bytes(8), "empty")
        answers[b"bank2 install"] = b"ERR bank2: staged: needs firmware 0.3.0\n"
        with PutUnit(answers=answers) as u:
            r = self.run_bank2(u)
        self.assertEqual(r.returncode, 2, r.stderr)
        self.assertIn(b"staged: needs firmware 0.3.0", r.stderr)

    def test_an_install_err_exits_1(self):
        answers = self.status(bytes(8), "empty")
        answers[b"bank2 install"] = b"audio overruns 0 -> 0 blocks +40\nERR bank2: flash timeout at S0\n"
        with PutUnit(answers=answers) as u:
            r = self.run_bank2(u)
        self.assertEqual(r.returncode, 1)
        self.assertIn(b"ERR bank2: flash timeout at S0", r.stderr)

    def test_erase_sends_it_alone(self):
        with PutUnit(answers={b"bank2 erase": b"OK bank2 erased\n"}) as u:
            r = run_tool(["bank2", "erase"], u.target)
        self.assertEqual(r.returncode, 0, r.stderr)
        self.assertEqual(r.stdout, b"OK bank2 erased\n")
        self.assertEqual(u.requests, [b"bank2 erase"])

    def test_an_erase_err_exits_1(self):
        with PutUnit(answers={b"bank2 erase": b"ERR bank2: flash timeout\n"}) as u:
            r = run_tool(["bank2", "erase"], u.target)
        self.assertEqual(r.returncode, 1)
        self.assertIn(b"ERR bank2: flash timeout", r.stderr)

    def test_a_foreign_slot_exits_2_with_its_address(self):
        for name, addr in ((b"mixer", "0x08180000"), (b"edit", "0x081C0000")):
            answers = self.status(bytes(8), "empty")
            answers[b"bank2 install"] = b"ERR bank2 slot foreign " + name + b"\n"
            with PutUnit(answers=answers) as u:
                r = self.run_bank2(u)
            self.assertEqual(r.returncode, 2, r.stderr)
            self.assertIn(addr.encode(), r.stderr)
            self.assertIn(b"holds other code", r.stderr)

    def test_the_waits_are_two_minutes_and_the_put_five_seconds_over(self):
        self.assertEqual(tool.BANK2_WAIT_S, 120.0)
        self.assertEqual(tool.UPDATE_BOOT_WAIT_S, 120.0)
        self.assertEqual(tool.PUT_WAIT_S, 125.0)

    def test_a_missing_console_fails(self):
        with PutUnit() as u, FakeSysfs(set()) as fs:
            r = run_tool(["bank2", self.local()], u.target, sysfs=fs.root, env={"CHIMERA_DFU_WAIT": "0.2"})
        self.assertEqual(r.returncode, 1)
        self.assertEqual(u.requests, [])

    def test_a_plain_put_of_a_stale_bk2_prints_the_line(self):
        f = self.local("old.bk2")
        with PutUnit(after=b"OK staged: needs firmware 0.3.0\n") as u:
            r = run_tool(["put", f, "/CHIMERA/SYSTEM/BANK2.BK2"], u.target)
        self.assertEqual(r.returncode, 0, r.stderr)
        self.assertIn(b"staged: needs firmware 0.3.0", r.stdout)

    def test_the_flashing_dfu_util_has_no_timeout(self):
        seen = {}

        def run(cmd, **kw):
            if cmd[:2] == ["dfu-util", "-l"]:
                return subprocess.CompletedProcess(cmd, 0, DFU1, "")
            seen.update(kw)
            return subprocess.CompletedProcess(cmd, 0, "", "")

        saved = tool.to_dfu, tool.wait_console, tool.subprocess.run
        tool.to_dfu, tool.wait_console, tool.subprocess.run = (lambda target, env, *rest: 0), (lambda e, s: 0), run
        try:
            tool.dfu_flash(None, {}, self.local("x.bin", b"fw"))
        finally:
            tool.to_dfu, tool.wait_console, tool.subprocess.run = saved
        self.assertIn("capture_output", seen)
        self.assertNotIn("timeout", seen)

    def test_dfu_flash_wants_exactly_one_rom_device(self):
        for listing, want in [("", "shows 0"), (DFU1 + DFU1.replace("S1", "S2"), "shows 2")]:
            calls = []

            def run(cmd, **kw):
                calls.append(cmd)
                return subprocess.CompletedProcess(cmd, 0, listing, "")

            saved = tool.to_dfu, tool.subprocess.run
            tool.to_dfu, tool.subprocess.run = (lambda target, env, *rest: 0), run
            err = io.StringIO()
            try:
                with contextlib.redirect_stderr(err):
                    rc = tool.dfu_flash(None, {}, self.local("x.bin", b"fw"))
            finally:
                tool.to_dfu, tool.subprocess.run = saved
            self.assertEqual(rc, 1)
            self.assertIn(want, err.getvalue())
            self.assertTrue(all(c[:2] == ["dfu-util", "-l"] for c in calls), calls)

    def test_dfu_runs_dfu_util_on_the_firmware_area(self):
        argv = []

        def run(cmd, **kw):
            if cmd[:2] == ["dfu-util", "-l"]:
                return subprocess.CompletedProcess(cmd, 0, DFU1, "")
            argv.extend(cmd)
            return subprocess.CompletedProcess(cmd, 74, "File downloaded successfully\n", "")

        saved = tool.to_dfu, tool.wait_console, tool.subprocess.run
        tool.to_dfu, tool.wait_console, tool.subprocess.run = (lambda target, env, *rest: 0), (lambda e, s: 0), run
        try:
            f = self.local("x.bin", b"fw")
            self.assertEqual(tool.dfu_flash(None, {}, f), 0)
        finally:
            tool.to_dfu, tool.wait_console, tool.subprocess.run = saved
        self.assertEqual(argv[0], "dfu-util")
        self.assertEqual(argv[-2:], ["-s", "0x8020000:leave"])

    def flash_with(self, results, env=None, shown="CHIMERA.BIN", clock=None, one_stream=False):
        """dfu_flash against flashing dfu-util runs answering `results` in
        turn: its exit code, the flashing calls and stderr (with stdout
        too, in the order written, if `one_stream`). `clock` stands in for
        time.monotonic."""
        flashes = []

        def run(cmd, **kw):
            if cmd[:2] == ["dfu-util", "-l"]:
                return subprocess.CompletedProcess(cmd, 0, DFU1, "")
            flashes.append(cmd)
            return results[min(len(flashes), len(results)) - 1]

        saved = tool.to_dfu, tool.subprocess.run, tool.time.sleep, tool.time.monotonic
        tool.to_dfu, tool.subprocess.run, tool.time.sleep = (lambda target, env, *rest: 0), run, (lambda secs: None)
        if clock is not None:
            tool.time.monotonic = clock
        err = io.StringIO()
        out = err if one_stream else io.StringIO()
        try:
            with contextlib.redirect_stderr(err), contextlib.redirect_stdout(out):
                rc = tool.dfu_flash(None, {} if env is None else env, self.local("x.bin", b"fw"), shown)
        finally:
            tool.to_dfu, tool.subprocess.run, tool.time.sleep, tool.time.monotonic = saved
        return rc, flashes, err.getvalue()

    BUSY = subprocess.CompletedProcess(
        [], 74, "Opening DFU capable USB device...\nClaiming USB DFU Interface...\n", "dfu-util: Cannot claim interface - LIBUSB_ERROR_BUSY\n"
    )
    FLASHED = subprocess.CompletedProcess([], 74, "Claiming USB DFU Interface...\nFile downloaded successfully\n", "")

    def test_a_claim_taken_for_a_moment_is_tried_again(self):
        # fwupd's DFU plugin claims a new 0483:df11 as it probes it (private #1153)
        rc, flashes, err = self.flash_with([self.BUSY, self.BUSY, self.FLASHED])
        self.assertEqual(rc, 0, err)
        self.assertEqual(len(flashes), 3)

    def test_a_claim_refused_on_a_merged_stream_is_tried_again(self):
        merged = subprocess.CompletedProcess([], 74, self.BUSY.stdout + self.BUSY.stderr, "")
        rc, flashes, err = self.flash_with([merged, self.FLASHED])
        self.assertEqual(rc, 0, err)
        self.assertEqual(len(flashes), 2)

    def test_a_claim_never_freed_stops_with_the_recovery_line(self):
        rc, flashes, err = self.flash_with([self.BUSY], env={"CHIMERA_DFU_WAIT": "0"})
        self.assertEqual(rc, 1)
        self.assertEqual(len(flashes), 1)
        self.assertIn("LIBUSB_ERROR_BUSY", err)
        self.assertIn("dfu-util -a0 -d 0x0483:0xdf11 -s 0x8020000:leave -D CHIMERA.BIN", err)

    def test_the_retries_stop_at_the_deadline(self):
        ticks = iter([0.0, 3.0, 6.0, 9.0, 10.5])
        rc, flashes, err = self.flash_with([self.BUSY], env={"CHIMERA_DFU_WAIT": "10"}, clock=lambda: next(ticks))
        self.assertEqual(rc, 1)
        self.assertEqual(len(flashes), 4)
        self.assertIn("LIBUSB_ERROR_BUSY for 10 s", err)

    def test_a_claim_message_with_exit_0_is_not_tried_again(self):
        odd = subprocess.CompletedProcess([], 0, "Cannot claim interface 1: busy\nFile downloaded successfully\n", "")
        rc, flashes, err = self.flash_with([odd, self.FLASHED])
        self.assertEqual(rc, 0, err)
        self.assertEqual(len(flashes), 1)

    def test_dfu_util_stdout_comes_before_its_stderr_and_the_failure_last(self):
        broke = subprocess.CompletedProcess([], 74, "Claiming USB DFU Interface...\nErase\n", "dfu-util: Error during download\n")
        rc, flashes, both = self.flash_with([broke], one_stream=True)
        self.assertEqual(rc, 1)
        self.assertLess(both.index("Erase"), both.index("dfu-util: Error during download"))
        self.assertLess(both.index("dfu-util: Error during download"), both.index("update: dfu-util failed"))

    def test_the_recovery_line_quotes_the_path(self):
        rc, flashes, err = self.flash_with([self.BUSY], env={"CHIMERA_DFU_WAIT": "0"}, shown="my unit/CHIMERA.BIN")
        self.assertIn("-D 'my unit/CHIMERA.BIN'", err)

    def test_no_dfu_device_listed_says_loader_only_if_the_screen_is_blank(self):
        def run(cmd, **kw):
            return subprocess.CompletedProcess(cmd, 0, "", "")

        saved = tool.to_dfu, tool.subprocess.run
        tool.to_dfu, tool.subprocess.run = (lambda target, env, *rest: 0), run
        err = io.StringIO()
        try:
            with contextlib.redirect_stderr(err):
                rc = tool.dfu_flash(None, {}, self.local("x.bin", b"fw"), "CHIMERA.BIN")
        finally:
            tool.to_dfu, tool.subprocess.run = saved
        self.assertEqual(rc, 1)
        self.assertIn("If the screen is blank", err.getvalue())
        self.assertNotIn("The unit is waiting", err.getvalue())

    def test_a_failure_after_the_claim_is_never_run_again(self):
        broke = subprocess.CompletedProcess([], 74, "Claiming USB DFU Interface...\nErase\n", "dfu-util: Error during download\n")
        rc, flashes, err = self.flash_with([broke, self.FLASHED])
        self.assertEqual(rc, 1)
        self.assertEqual(len(flashes), 1)
        self.assertIn("Error during download", err)
        self.assertIn("dfu-util -a0 -d 0x0483:0xdf11 -s 0x8020000:leave -D CHIMERA.BIN", err)

    def test_the_public_tool_names_nothing_private(self):
        leak = re.compile(r"/home/|/Users/|https?://|ADR|docs/|chimera-(core|board|engine|desktop|stm32)|\.rs\b|joegiralt")
        self.assertIsNone(leak.search(TOOL.read_text()))


VERSION = b"0.2.0 02e440e2"
OLD_PUT = (
    b"ERR put takes /CHIMERA/PROJECTS/P#######.A, /CHIMERA/SOUNDS/S#######.A [--over] "
    b"or /CHIMERA/TAPES/<CRC>.SRC, its size and CRC-32 in hex\n"
)


def make_pair(body=b"door" * 64, version=VERSION, fmt=1):
    """A .bin and its .bk2 as `bank2-split` makes them: the .bk2's header
    seals its body (SHA-256 prefix, CRC-32), the .bin holds the seal once."""
    seal = hashlib.sha256(body).digest()[:8]
    h = bytearray(256)
    h[0:8] = b"CHIMERA2"
    h[8:10] = fmt.to_bytes(2, "little")
    h[0x0C:0x10] = len(body).to_bytes(4, "little")
    h[0x10:0x14] = zlib.crc32(body).to_bytes(4, "little")
    h[0x14:0x18] = (0x100).to_bytes(4, "little")
    h[0x18:0x20] = seal
    h[0x20 : 0x20 + len(version)] = version
    h[0xE0:0x100] = (0xB2C0FFEE).to_bytes(4, "little") * 8
    return b"\x7fFW" + seal + b"rest of bank 1" * 50, bytes(h) + body, seal


class Update(unittest.TestCase):
    """`update <file.bin> <file.bk2>`: check the pair, stage the .bk2 under
    the running firmware, flash the .bin, let the boot install, read status."""

    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.addCleanup(self.tmp.cleanup)
        self.bin, self.bk2, self.seal = make_pair()
        self.events = []
        self.waits = []
        saved = tool.to_dfu, tool.subprocess.run, tool.wait_console, tool.send
        self.addCleanup(lambda: setattr(tool, "to_dfu", saved[0]) or setattr(tool.subprocess, "run", saved[1]) or setattr(tool, "wait_console", saved[2]) or setattr(tool, "send", saved[3]))
        send = tool.send

        def record_send(conn, line):
            self.events.append(line if isinstance(line, str) else line.decode())
            return send(conn, line)

        def run(cmd, **kw):
            if cmd[:2] == ["dfu-util", "-l"]:
                return subprocess.CompletedProcess(cmd, 0, DFU1, "")
            self.events.append("dfu-util")
            return subprocess.CompletedProcess(cmd, 74, "File downloaded successfully\n", "")

        def wait(env, secs):
            self.waits.append(secs)
            return 0

        tool.send = record_send
        tool.to_dfu = lambda target, env, *rest: self.events.append("to-dfu") or 0
        tool.subprocess.run = run
        tool.wait_console = wait
        # The wait's clock is fake: no test sleeps through it. A fixture
        # without a status answer still costs real silence, so its wait is short.
        self.clock = FakeClock()
        clock, sleep, boot = tool._clock, tool._sleep, tool.UPDATE_BOOT_WAIT_S
        tool._clock, tool._sleep, tool.UPDATE_BOOT_WAIT_S = self.clock, self.clock.sleep, 3.0
        self.addCleanup(lambda: setattr(tool, "_clock", clock) or setattr(tool, "_sleep", sleep) or setattr(tool, "UPDATE_BOOT_WAIT_S", boot))

    def package(self, bin_data=None, bk2=None, name="chimera-0.2.0"):
        b, k = pathlib.Path(self.tmp.name, name + ".bin"), pathlib.Path(self.tmp.name, name + ".bk2")
        b.write_bytes(self.bin if bin_data is None else bin_data)
        k.write_bytes(self.bk2 if bk2 is None else bk2)
        return [str(b), str(k)]

    def status(self, line, build=VERSION):
        return b"firmware 0.2.0 release\nbuild " + build + b"\nprotocol 1\n" + line + b"\nOK\n"

    def open_line(self, seal=None):
        return b"bank2 open " + VERSION + b" seal=" + (seal or self.seal).hex().encode()

    def update(self, unit, args):
        out = io.TextIOWrapper(io.BytesIO(), encoding="utf-8")
        with contextlib.redirect_stdout(out), contextlib.redirect_stderr(io.StringIO()) as err:
            rc = tool.main(["update", *args], {"CHIMERA_USB": unit.target})
        out.flush()
        return rc, out.buffer.getvalue().decode(), err.getvalue()

    def sent(self, prefix):
        return [i for i, e in enumerate(self.events) if e.startswith(prefix)]

    def test_stages_then_flashes_then_reads_status(self):
        answers = {b"status": self.status(self.open_line())}
        back, backs = tool.back_after_flash, []
        tool.back_after_flash = lambda t, env, secs, serial=None: backs.append(secs) or back(t, env, secs, serial)
        self.addCleanup(setattr, tool, "back_after_flash", back)
        with PutUnit(answers=answers, after=b"OK staged: needs firmware 0.2.0 02e440e2\n") as u:
            rc, out, err = self.update(u, self.package())
        self.assertEqual(rc, 0, err)
        self.assertIn("OK updated 0.2.0 02e440e2", out)
        put, dfu, status = self.sent("put /CHIMERA/SYSTEM/BANK2.BK2 "), self.sent("dfu-util"), self.sent("status")
        # One status before (unsaved changes?), one after the flash.
        self.assertEqual((len(put), len(dfu), len(status)), (1, 1, 2), self.events)
        self.assertLess(status[0], put[0])
        self.assertLess(put[0], dfu[0])
        self.assertLess(dfu[0], status[1])
        self.assertEqual(u.data, self.bk2)
        self.assertEqual(self.sent("bank2"), [], "the boot installs it, not the console")
        self.assertEqual(backs, [tool.UPDATE_BOOT_WAIT_S], "the first boot installs before the console comes up")

    def self_update_answers(self):
        crc = zlib.crc32(self.bin) & 0xFFFFFFFF
        install = b"bank1 install %d %08x" % (len(self.bin), crc)
        status = self.status(self.open_line() + b"\nselfupdate 1\nunit 002f004a3439511238373935")
        return {b"status": status, install: b"OK bank1 verified %d %08x, restarting\n" % (len(self.bin), crc)}, install

    def test_a_unit_that_updates_itself_takes_the_bin_on_its_card(self):
        # `selfupdate 1`: the .bk2 staged, the .bin put as /CHIMERA.BIN,
        # `bank1 install`, the unit back; no DFU at all.
        answers, install = self.self_update_answers()
        with PutUnit(answers=answers, after=b"OK staged: needs firmware 0.2.0 02e440e2\n", after_once=True) as u:
            rc, out, err = self.update(u, self.package())
            requests = list(u.requests)
        self.assertEqual(rc, 0, err)
        self.assertIn("OK updated 0.2.0 02e440e2", out)
        self.assertEqual(self.sent("dfu-util") + self.sent("to-dfu"), [], self.events)
        puts = [r for r in requests if r.startswith(b"put ")]
        self.assertEqual([p.split()[1] for p in puts], [b"/CHIMERA/SYSTEM/BANK2.BK2", b"/CHIMERA.BIN"])
        self.assertIn(install, requests)
        self.assertLess(requests.index(puts[1]), requests.index(install))

    def test_no_selfupdate_line_or_the_override_goes_by_dfu(self):
        answers, install = self.self_update_answers()
        for env_extra, status in (({"CHIMERA_NO_SELFUPDATE": "1"}, answers[b"status"]), ({}, self.status(self.open_line()))):
            self.events.clear()
            with PutUnit(answers={b"status": status}) as u:
                out = io.TextIOWrapper(io.BytesIO(), encoding="utf-8")
                with contextlib.redirect_stdout(out), contextlib.redirect_stderr(io.StringIO()) as err:
                    rc = tool.main(["update", *self.package()], {"CHIMERA_USB": u.target, **env_extra})
                requests = list(u.requests)
            self.assertEqual(rc, 0, err.getvalue())
            self.assertEqual(len(self.sent("dfu-util")), 1, env_extra)
            self.assertNotIn(install, requests)

    def test_a_boot_refused_for_a_foreign_slot_exits_2_with_its_address(self):
        # chimera-core's own words: `Bank2Status::SlotForeign`'s status line.
        for word, name, addr in ((b"mixer", "MIXER", "0x08180000"), (b"edit", "EDIT", "0x081C0000")):
            answers = {b"status": self.status(b"bank2 slot foreign " + word)}
            with PutUnit(answers=answers, after=b"OK staged: needs firmware 0.2.0 02e440e2\n") as u:
                rc, out, err = self.update(u, self.package())
            self.assertEqual(rc, 2, err)
            self.assertIn("flashed, but the unit's %s slot (%s) holds other code" % (name, addr), err)
            self.assertNotIn("OK updated", out)

    def test_unsaved_changes_stop_the_update_before_anything(self):
        # The flash restarts the unit (and an install after it would refuse
        # them): `update` says so first, nothing staged or flashed.
        answers = {b"status": self.status(self.open_line()).replace(b"protocol 1\n", b"protocol 1\nstate MODIFIED\n")}
        with PutUnit(answers=answers) as u:
            rc, out, err = self.update(u, self.package())
        self.assertEqual(rc, 1, err)
        self.assertIn("unsaved changes", err)
        self.assertIn("nothing flashed", err)
        self.assertEqual(self.sent("put ") + self.sent("to-dfu") + self.sent("dfu-util"), [], self.events)

    def test_a_plain_ok_stages_too(self):
        with PutUnit(answers={b"status": self.status(self.open_line())}) as u:
            rc, out, err = self.update(u, self.package())
        self.assertEqual(rc, 0, err)
        self.assertEqual(len(self.sent("dfu-util")), 1)

    def test_a_staging_failure_stops_before_any_flash(self):
        # This format's .bk2: a refusal is the package's fault, not the firmware's age.
        self.bin, self.bk2, self.seal = make_pair(fmt=tool.BK2_FORMAT_NOW)
        for refusal in (b"ERR put: CARD FULL\n", b"ERR put: firmware unsealed\n", b"ERR put: not a bank-2 image\n"):
            self.events.clear()
            with PutUnit(refuse=refusal) as u:
                rc, out, err = self.update(u, self.package())
            self.assertEqual(rc, 1, refusal)
            self.assertIn(refusal.strip().decode(), err)
            self.assertEqual(self.sent("to-dfu") + self.sent("dfu-util"), [], refusal)

    def test_an_older_format_package_on_newer_firmware_flashes_first(self):
        # 0.4 judges 0.3's format-1 .bk2 not a bank-2 image: the downgrade
        # (the documented recovery) still runs as one command, ending flashed.
        self.bin, self.bk2, self.seal = make_pair(fmt=1)
        answers = {
            b"bank2": b"bank2 open 0.4.0 x seal=0000000000000000\nOK\n",
            b"bank2 install": b"audio overruns 0 -> 0 blocks +40\nOK bank2 open 0.2.0 02e440e2\n",
            b"status": self.status(self.open_line()),
        }
        with PutUnit(answers=answers, after=b"ERR put: not a bank-2 image\n", after_once=True) as u:
            rc, out, err = self.update(u, self.package())
        self.assertEqual(rc, 0, err)
        self.assertIn("OK updated 0.2.0 02e440e2", out)
        puts, dfu = self.sent("put "), self.sent("dfu-util")
        install, status = self.sent("bank2 install"), self.sent("status")
        self.assertEqual((len(puts), len(dfu)), (2, 1), self.events)
        self.assertLess(puts[0], dfu[0])
        self.assertLess(dfu[0], puts[1])
        self.assertLess(puts[1], install[0])
        self.assertLess(install[0], status[-1])

    def test_old_firmware_flashes_first_then_puts_and_installs(self):
        answers = {
            b"bank2": b"bank2 empty\nOK\n",
            b"bank2 install": b"audio overruns 0 -> 0 blocks +40\nOK bank2 open 0.2.0 02e440e2\n",
            b"status": self.status(self.open_line()),
        }
        with PutUnit(answers=answers, refuse=OLD_PUT, refuse_once=True) as u:
            rc, out, err = self.update(u, self.package())
        self.assertEqual(rc, 0, err)
        puts, dfu = self.sent("put "), self.sent("dfu-util")
        install, status = self.sent("bank2 install"), self.sent("status")
        self.assertEqual(len(puts), 2, self.events)
        self.assertLess(puts[0], dfu[0])
        self.assertLess(dfu[0], puts[1])
        self.assertLess(puts[1], install[0])
        self.assertLess(install[0], status[-1])
        self.assertEqual(u.data, self.bk2)

    def test_an_install_after_the_flash_waits_for_the_restart(self):
        # private #1064: the firmware restarts once its install opens the door (USB's
        # MIDI and audio are a boot's layout): status is read after it.
        answers = {
            b"bank2": b"bank2 empty\nOK\n",
            b"bank2 install": b"OK bank2 open 0.2.0 02e440e2\n",
            b"status": self.status(self.open_line()),
        }
        back, backs = tool.back_after_flash, []
        tool.back_after_flash = lambda t, env, secs, serial=None: backs.append(secs) or back(t, env, secs, serial)
        self.addCleanup(setattr, tool, "back_after_flash", back)
        with PutUnit(answers=answers, refuse=OLD_PUT, refuse_once=True) as u:
            rc, out, err = self.update(u, self.package())
        self.assertEqual(rc, 0, err)
        self.assertEqual(backs, [tool.UPDATE_BOOT_WAIT_S, tool.RESTART_WAIT_S])
        install, status = self.sent("bank2 install"), self.sent("status")
        self.assertLess(install[0], status[-1])

    def flash_first(self, line, bk2=None):
        if bk2 is not None:
            self.bk2 = bk2
        answers = {b"bank2": b"bank2 empty\nOK\n", b"bank2 install": b"OK bank2 open 0.2.0 02e440e2\n", b"status": self.status(self.open_line())}
        with PutUnit(answers=answers, refuse=line, refuse_once=True) as u:
            return u, self.update(u, self.package())

    def test_a_1mb_package_passes_check_pair(self):
        _, bk2, _ = make_pair(bytes(1 << 20)[: (1 << 20) - 256])
        self.assertEqual(len(bk2), 1 << 20)
        self.assertEqual(tool.check_pair("x", b"\x7fFW" + bk2[0x18:0x20], bk2).bk2, bk2)

    def test_old_03_and_02_firmware_take_flash_first(self):
        lines = (
            b"ERR put takes /CHIMERA/PROJECTS/P#######.A, /CHIMERA/SOUNDS/S#######.A [--over], /CHIMERA/TAPES/<CRC>.SRC, "
            b"/CHIMERA/BENCH/BEDS.CHK, /CHIMERA/TUNINGS/<stem>.SCL|KBM, /CHIMERA/MAPS/<stem>.A, or /CHIMERA/SYSTEM/BANK2.BK2, its size and CRC-32 in hex\n",
            b"ERR put takes /CHIMERA/PROJECTS/P#######.A, /CHIMERA/SOUNDS/S#######.A [--over], /CHIMERA/TAPES/<CRC>.SRC, "
            b"/CHIMERA/BENCH/BEDS.CHK or /CHIMERA/SYSTEM/BANK2.BK2, its size and CRC-32 in hex\n",
        )
        for line in lines:
            self.events.clear()
            self.bin, self.bk2, self.seal = make_pair(bytes((1 << 20) - 256))
            u, (rc, out, err) = self.flash_first(line)
            self.assertEqual(rc, 0, err)
            puts, dfu = self.sent("put "), self.sent("dfu-util")
            self.assertEqual(len(puts), 2, self.events)
            self.assertLess(puts[0], dfu[0])
            self.assertLess(dfu[0], puts[1])
            self.assertLess(puts[1], self.sent("bank2 install")[0])
            self.assertLess(self.sent("bank2 install")[0], self.sent("status")[-1])

    def test_a_usage_refusal_of_a_small_bk2_is_an_error(self):
        line = b"ERR put takes /CHIMERA/PROJECTS/P#######.A or /CHIMERA/SYSTEM/BANK2.BK2, its size and CRC-32 in hex\n"
        u, (rc, out, err) = self.flash_first(line)
        self.assertEqual(rc, 1)
        self.assertIn("ERR put takes", err)
        self.assertEqual(len(self.sent("put ")), 1)
        self.assertEqual(self.sent("dfu-util"), [])

    def test_a_usage_refusal_of_exactly_512k_is_an_error(self):
        self.bin, self.bk2, self.seal = make_pair(bytes(512 * 1024 - 256))
        self.assertEqual(len(self.bk2), 512 * 1024)
        line = b"ERR put takes /CHIMERA/PROJECTS/P#######.A or /CHIMERA/SYSTEM/BANK2.BK2, its size and CRC-32 in hex\n"
        u, (rc, out, err) = self.flash_first(line)
        self.assertEqual(rc, 1)
        self.assertEqual(self.sent("dfu-util"), [])

    def flashed_then(self, install, answers=None):
        answers = {b"bank2": b"bank2 empty\nOK\n", b"bank2 install": install, b"status": self.status(b"bank2 empty"), **(answers or {})}
        with PutUnit(answers=answers, refuse=OLD_PUT, refuse_once=True) as u:
            rc, out, err = self.update(u, self.package())
        self.assertEqual(len(self.sent("dfu-util")), 1)
        return rc, err

    def test_flash_first_foreign_slot_exits_2_flashed_but(self):
        rc, err = self.flashed_then(b"ERR bank2 slot foreign mixer\n")
        self.assertEqual(rc, 2, err)
        self.assertIn("flashed, but", err)
        self.assertIn("0x08180000", err)

    def test_flash_first_put_err_says_flashed_but(self):
        with PutUnit(answers={b"bank2": b"bank2 empty\nOK\n", b"status": self.status(b"bank2 empty")}, refuse=OLD_PUT, refuse_once=True, after=b"ERR put: CARD FULL\n") as u:
            rc, out, err = self.update(u, self.package())
        self.assertEqual(rc, 1)
        self.assertIn("flashed, but", err)
        self.assertIn("CARD FULL", err)

    def test_flash_first_unknown_slot_is_rc_1(self):
        rc, err = self.flashed_then(b"ERR bank2 slot foreign other\n")
        self.assertEqual(rc, 1, err)
        self.assertIn("flashed, but", err)

    def test_old_firmware_without_source_puts_is_deferred_too(self):
        old = b"ERR put takes /CHIMERA/PROJECTS/P#######.A or /CHIMERA/SOUNDS/S#######.A [--over], its size and CRC-32 in hex\n"
        answers = {b"bank2": b"bank2 empty\nOK\n", b"bank2 install": b"OK bank2 open 0.2.0 02e440e2\n", b"status": self.status(self.open_line())}
        with PutUnit(answers=answers, refuse=old, refuse_once=True) as u:
            rc, out, err = self.update(u, self.package())
        self.assertEqual(rc, 0, err)

    def test_a_bad_pair_touches_nothing(self):
        _, other_bk2, _ = make_pair(b"another build" * 20)
        cases = {
            "bk2 posing as bin": (self.bk2, None),
            "too big for the bootloader": (self.bin + bytes(917_504), None),
            "pair from two builds": (None, other_bk2),
            "corrupt bk2 body": (None, self.bk2[:-1] + b"X"),
            "not a bk2": (None, b"PK no"),
        }
        for what, (bin_data, bk2) in cases.items():
            self.events.clear()
            with PutUnit() as u:
                rc, out, err = self.update(u, self.package(bin_data, bk2))
            self.assertEqual(rc, 1, what)
            self.assertEqual(self.events, [], what)
            self.assertEqual(u.requests, [], what)
            self.assertEqual(self.waits, [], what)
        with PutUnit() as u:
            rc, out, err = self.update(u, self.package()[:1])
        self.assertEqual((rc, u.requests), (1, []))

    def test_exit_1_unless_status_is_open_with_the_package_seal(self):
        for line in (b"bank2 stale have 0.1.0", self.open_line(bytes(8)), b"bank2 empty", b"bank2 torn"):
            self.events.clear()
            with PutUnit(answers={b"status": self.status(line)}) as u:
                rc, out, err = self.update(u, self.package())
            self.assertEqual(rc, 1, line)
            self.assertIn(line.decode(), out + err)
            self.assertNotIn("OK updated", out)

    def test_an_unchanged_bk2_keeps_its_older_version(self):
        # Same seal, installed by an earlier release: nothing to install.
        older = b"bank2 open 0.1.0 11111111 seal=" + self.seal.hex().encode()
        with PutUnit(answers={b"status": self.status(older)}) as u:
            rc, out, err = self.update(u, self.package())
        self.assertEqual(rc, 0, err)
        self.assertIn("OK updated", out)

    def test_exit_1_unless_the_new_firmware_runs(self):
        for build in (b"0.1.0 11111111", b"", b"0.2.0"):
            with PutUnit(answers={b"status": self.status(self.open_line(), build)}) as u:
                rc, out, err = self.update(u, self.package())
            self.assertEqual(rc, 1, build)
            self.assertIn("isn't the one running", err)
        # A dirty build's `+` is the same build.
        with PutUnit(answers={b"status": self.status(self.open_line(), VERSION + b"+")}) as u:
            rc, out, err = self.update(u, self.package())
        self.assertEqual(rc, 0, err)

    def test_the_pair_in_the_wrong_order_is_refused(self):
        b, k = self.package()
        with PutUnit() as u:
            rc, out, err = self.update(u, [k, b])
        self.assertEqual((rc, u.requests), (1, []))

    # private #1012: through `update` on a tty, the console's port as udev makes it.

    def tty_update(self, u, after, before=(tool.UnitPort("/dev/ttyACM0", "S1"),), hook=lambda t: None):
        """`update` on /dev/ttyACM0 with CHIMERA_USB unset: `unit_ports`
        gives `before` until the flash, then `after(now)`; every port opens
        onto `u` once `hook(t)` lets it. The opens after the flash, and
        (rc, out, err)."""
        host, port = u.target[4:].rsplit(":", 1)
        real, flashed, opens = tool.Conn, (lambda: bool(self.sent("dfu-util"))), []
        saved = tool.unit_ports, tool.usb_devices, tool.Conn
        self.addCleanup(lambda: setattr(tool, "unit_ports", saved[0]) or setattr(tool, "usb_devices", saved[1]) or setattr(tool, "Conn", saved[2]))
        tool.unit_ports = lambda env: list(after(self.clock())) if flashed() else list(before)
        tool.usb_devices = lambda env, dfu=True: {tool.CONSOLE_ID}

        def conn(t):
            if flashed():
                opens.append(t)
                hook(t)
            return real(tool.Tcp("tcp", host, int(port)))

        tool.Conn = conn
        out = io.TextIOWrapper(io.BytesIO(), encoding="utf-8")
        with contextlib.redirect_stdout(out), contextlib.redirect_stderr(io.StringIO()) as err:
            rc = tool.update(tool.Tty("tty", "/dev/ttyACM0"), {}, tool.read_files(*self.package()))
        out.flush()
        return opens, (rc, out.buffer.getvalue().decode(), err.getvalue())

    def test_a_late_bus_and_port_still_exit_0(self):
        acm = tool.UnitPort("/dev/ttyACM0", "S1")
        with PutUnit(answers={b"status": self.status(self.open_line())}) as u:
            opens, (rc, out, err) = self.tty_update(u, lambda now: [acm] if now >= 2.0 else [])
        self.assertEqual(rc, 0, err)
        self.assertIn("OK updated 0.2.0 02e440e2", out)
        self.assertGreaterEqual(self.clock(), 2.0)

    def test_a_late_permission_still_exits_0(self):
        acm = tool.UnitPort("/dev/ttyACM0", "S1")

        def hook(t):
            if self.clock() < 1.0:
                raise PermissionError(13, "Permission denied")

        with PutUnit(answers={b"status": self.status(self.open_line())}) as u:
            opens, (rc, out, err) = self.tty_update(u, lambda now: [acm], hook=hook)
        self.assertEqual(rc, 0, err)
        self.assertGreater(len(opens), 1)

    def test_older_firmware_carries_the_new_port_to_its_install_and_status(self):
        # The node comes back as ttyACM1: bank2's put, install and the last
        # status all go to it, never to the ttyACM0 picked before the flash.
        answers = {
            b"bank2": b"bank2 empty\nOK\n",
            b"bank2 install": b"OK bank2 open 0.2.0 02e440e2\n",
            b"status": self.status(self.open_line()),
        }

        def hook(t):
            if t.path != "/dev/ttyACM1":
                raise FileNotFoundError(2, "No such file or directory")

        with PutUnit(answers=answers, refuse=OLD_PUT, refuse_once=True) as u:
            opens, (rc, out, err) = self.tty_update(u, lambda now: [tool.UnitPort("/dev/ttyACM1", "S1")], hook=hook)
        self.assertEqual(rc, 0, err)
        self.assertEqual(set(opens), {tool.Tty("tty", "/dev/ttyACM1")})
        self.assertGreaterEqual(len(opens), 3, "status, then the install, then status again")
        self.assertLess(self.sent("bank2 install")[0], self.sent("status")[-1])

    def test_a_second_unit_after_the_flash_is_a_message_not_an_exit(self):
        two = [tool.UnitPort("/dev/ttyACM0", None), tool.UnitPort("/dev/ttyACM1", None)]
        with PutUnit(after=b"OK staged: needs firmware 0.2.0 02e440e2\n") as u:
            opens, (rc, out, err) = self.tty_update(u, lambda now: two, before=two)
        self.assertEqual(rc, 1)
        self.assertEqual(opens, [])
        self.assertIn("more than one unit is on USB (/dev/ttyACM0, /dev/ttyACM1)", err)
        self.assertIn("CHIMERA_USB=<port> python3 tools/chimera-usb.py status", err)

    def test_the_unit_seen_before_the_flash_is_the_one_waited_for(self):
        mine, other = tool.UnitPort("/dev/ttyACM1", "S1"), tool.UnitPort("/dev/ttyACM0", "S2")
        with PutUnit(answers={b"status": self.status(self.open_line())}) as u:
            opens, (rc, out, err) = self.tty_update(u, lambda now: [other, mine], before=(tool.UnitPort("/dev/ttyACM0", "S1"),))
        self.assertEqual(rc, 0, err)
        self.assertEqual(set(opens), {tool.Tty("tty", "/dev/ttyACM1")})

    def test_a_console_that_never_returns_says_what_to_do(self):
        with PutUnit(after=b"OK staged: needs firmware 0.2.0 02e440e2\n") as u:
            opens, (rc, out, err) = self.tty_update(u, lambda now: [])
        self.assertEqual(rc, 1)
        self.assertIn("DON'T POWER OFF", err)
        self.assertNotIn("OK updated", out)
        self.assertEqual(opens, [])


class FakeClock:
    """monotonic() and sleep() on a clock that only moves when slept on."""

    def __init__(self):
        self.now = 0.0

    def __call__(self):
        return self.now

    def sleep(self, s):
        self.now += s


class FakeConsole:
    """The unit after the DFU leave, on a fake clock: off the bus until
    `on_bus` (in DFU until then if `dfu`), its tty listed from `listed`
    as `path` (`others` beside it, other units), its node there from
    `node` (udev makes it after the kernel lists the device), access from
    `access` (uaccess comes last), silence until `answers` (the first
    boot installs first), then `ERR busy` until `idle`. Ports open as
    FakeConsole.Port, the transport the console code reads and writes."""

    def __init__(self, clock, on_bus=1.0, listed=1.5, node=2.0, access=2.5, answers=4.0, idle=0.0,
                 path="/dev/ttyACM1", serial="S1", others=(), dfu=False, status=b"build x\nOK\n"):
        self.clock, self.on_bus, self.listed, self.node, self.access = clock, on_bus, listed, node, access
        self.answers, self.idle, self.path, self.serial, self.others = answers, idle, path, serial, list(others)
        self.dfu, self.status = dfu, status
        self.opened, self.listings, self.ports = [], [], []

    def devices(self, env, dfu=True):
        if self.clock() >= self.on_bus:
            return {tool.CONSOLE_ID}
        return {tool.ROM_DFU_ID} if self.dfu else set()

    def unit_ports(self, env):
        self.listings.append(self.clock())
        mine = [tool.UnitPort(self.path, self.serial)] if self.clock() >= max(self.on_bus, self.listed) else []
        return mine + self.others

    def open(self, t):
        self.opened.append(t)
        if t.path != self.path or self.clock() < self.node:
            raise FileNotFoundError(2, "No such file or directory")
        if self.clock() < self.access:
            raise PermissionError(13, "Permission denied")
        self.ports.append(FakeConsole.Port(self))
        return self.ports[-1]

    class Port:
        def __init__(self, unit):
            self.unit, self.out, self.closed = unit, b"", False

        def write(self, data):
            now = self.unit.clock()
            if data == b"status\n" and now >= self.unit.answers:
                self.out += b"ERR busy\n" if now < self.unit.idle else self.unit.status

        def read(self, timeout):
            data, self.out = self.out, b""
            if not data:
                self.unit.clock.sleep(timeout)  # silence costs its wait
            return data

        def close(self):
            self.closed = True


class BackAfterFlash(unittest.TestCase):
    """#1012: after the DFU leave, `update` waits for the console to come
    back on the bus, its port (by its USB id) to open and `status` to
    answer, instead of failing on the first missing /dev/chimera."""

    TTY = tool.Tty("tty", "/dev/ttyACM0")
    NAMED = {"CHIMERA_USB": "/dev/chimera-test-named"}

    def setUp(self):
        self.clock = FakeClock()
        saved = tool.usb_devices, tool.unit_ports, tool.Conn, tool.target
        self.addCleanup(lambda: setattr(tool, "usb_devices", saved[0]) or setattr(tool, "unit_ports", saved[1]) or setattr(tool, "Conn", saved[2]) or setattr(tool, "target", saved[3]))
        tool.target = lambda env: self.fail("the wait never falls back to target()'s guess")

    def back(self, unit, env=None, secs=120.0, t=TTY, serial=None):
        tool.usb_devices, tool.unit_ports, tool.Conn = unit.devices, unit.unit_ports, unit.open
        return tool.back_after_flash(t, {} if env is None else env, secs, serial, clock=self.clock, sleep=self.clock.sleep)

    def test_waits_through_bus_port_node_access_and_install(self):
        unit = FakeConsole(self.clock, status=b"build 0.4.0 1ff9f2a2\nOK\n")
        back = self.back(unit)
        self.assertEqual(back, tool.Back(tool.Tty("tty", "/dev/ttyACM1"), tool.Status.OK, b"build 0.4.0 1ff9f2a2\n"))
        self.assertGreaterEqual(self.clock.now, 4.0)
        self.assertLess(self.clock.now, 5.0)

    def test_only_the_consoles_port_is_ever_opened(self):
        # /dev/ttyACM0 (the pick before the flash) is someone else's now.
        unit = FakeConsole(self.clock)
        self.back(unit)
        self.assertEqual(set(unit.opened), {tool.Tty("tty", "/dev/ttyACM1")})

    def test_the_port_is_picked_again_only_when_it_goes(self):
        # Picked at 1.5; ENOENT until 2.0 picks again; no access and the
        # install's silence keep the pick.
        unit = FakeConsole(self.clock, answers=30.0)
        self.back(unit)
        self.assertLessEqual(max(unit.listings), unit.node + tool.BACK_POLL_S)

    def test_a_vanished_port_is_picked_again(self):
        unit = FakeConsole(self.clock, node=0, access=0, answers=0, listed=0, on_bus=0)
        first = unit.open

        def open_(t):
            p = first(t)
            if len(unit.ports) == 1:
                p.read = lambda timeout: (_ for _ in ()).throw(tool.Vanished())
            return p

        unit.open = open_
        self.back(unit)
        self.assertEqual(len(unit.listings), 2)

    def test_a_named_port_is_used_only_once_it_is_the_consoles(self):
        unit = FakeConsole(self.clock, path=self.NAMED["CHIMERA_USB"])
        back = self.back(unit, self.NAMED, t=tool.Tty("tty", self.NAMED["CHIMERA_USB"]))
        self.assertEqual(back.target, tool.Tty("tty", self.NAMED["CHIMERA_USB"]))
        self.assertTrue(all(t.path == self.NAMED["CHIMERA_USB"] for t in unit.opened))
        self.assertGreaterEqual(self.clock.now, unit.listed)
        # Named but some other device: never opened.
        self.clock.now = 0.0
        other = FakeConsole(self.clock)
        with self.assertRaises(tool.NotBack) as e:
            self.back(other, self.NAMED, t=tool.Tty("tty", self.NAMED["CHIMERA_USB"]))
        self.assertEqual(other.opened, [])
        self.assertIs(e.exception.cause, tool.Cause.NO_PORT)

    def test_the_serial_seen_before_picks_among_units(self):
        unit = FakeConsole(self.clock, others=[tool.UnitPort("/dev/ttyACM0", "S2")])
        back = self.back(unit, serial="S1")
        self.assertEqual(back.target.path, "/dev/ttyACM1")

    def test_two_units_without_a_serial_raise_at_once(self):
        unit = FakeConsole(self.clock, on_bus=0, listed=0, others=[tool.UnitPort("/dev/ttyACM0", None)])
        with self.assertRaises(tool.NotBack) as e:
            self.back(unit)
        self.assertIs(e.exception.cause, tool.Cause.SEVERAL)
        self.assertEqual(e.exception.ports, ("/dev/ttyACM1", "/dev/ttyACM0"))
        self.assertEqual(unit.opened, [])
        self.assertLess(self.clock.now, 1.0)

    def test_a_tcp_target_needs_no_bus(self):
        unit = FakeConsole(self.clock, on_bus=1e9, listed=1e9, node=0, access=0, answers=0, path="")
        unit.open = lambda t: FakeConsole.Port(unit)
        back = self.back(unit, {"CHIMERA_USB": "tcp:127.0.0.1:9"}, t=tool.Tcp("tcp", "127.0.0.1", 9))
        self.assertEqual(back.status, tool.Status.OK)

    def test_a_late_err_busy_keeps_waiting(self):
        unit = FakeConsole(self.clock, idle=30.0)
        back = self.back(unit)
        self.assertEqual(back.status, tool.Status.OK)
        self.assertGreaterEqual(self.clock.now, 30.0)

    def test_gives_up_by_cause_close_to_its_wait(self):
        for kw, cause in (
            ({"on_bus": 1e9}, tool.Cause.OFF_BUS),
            ({"on_bus": 1e9, "dfu": True}, tool.Cause.IN_DFU),
            ({"listed": 1e9}, tool.Cause.NO_PORT),
            ({"node": 1e9}, tool.Cause.NO_PORT),
            ({"access": 1e9}, tool.Cause.NO_ACCESS),
            ({"answers": 1e9}, tool.Cause.NO_ANSWER),
            ({"idle": 1e9}, tool.Cause.BUSY),
        ):
            self.clock.now = 0.0
            with self.assertRaises(tool.NotBack) as e:
                self.back(FakeConsole(self.clock, **kw))
            self.assertIs(e.exception.cause, cause, kw)
            self.assertGreaterEqual(self.clock.now, 120.0, kw)
            self.assertLessEqual(self.clock.now, 120.5, kw)

    def test_a_port_that_isnt_a_terminal_is_retried(self):
        unit = FakeConsole(self.clock, node=0, access=0, listed=0, on_bus=0, answers=0)
        first, tries = unit.open, []

        def open_(t):
            tries.append(t)
            if len(tries) < 3:
                raise tool.TermiosError(25, "Inappropriate ioctl for device")
            return first(t)

        unit.open = open_
        self.assertEqual(self.back(unit).status, tool.Status.OK)
        self.clock.now = 0.0
        unit.open = lambda t: (_ for _ in ()).throw(tool.TermiosError(25, "Inappropriate ioctl for device"))
        with self.assertRaises(tool.NotBack) as e:
            self.back(unit)
        self.assertIs(e.exception.cause, tool.Cause.PORT_FAULT)

    def test_every_opened_port_is_closed(self):
        unit = FakeConsole(self.clock, answers=8.0)
        self.back(unit)
        self.assertGreater(len(unit.ports), 1)
        self.assertTrue(all(p.closed for p in unit.ports))

    def test_conn_closes_its_fd_when_setraw_fails(self):
        if tool.tty is None:
            self.skipTest("no tty module")
        with tempfile.NamedTemporaryFile() as f:
            before = set(os.listdir("/proc/self/fd")) if os.path.isdir("/proc/self/fd") else None
            with self.assertRaises(tool.TermiosError):
                tool.Conn(tool.Tty("tty", f.name))  # a file, not a terminal
            if before is not None:
                self.assertEqual(set(os.listdir("/proc/self/fd")), before)

    def test_unit_ports_finds_ttys_by_their_usb_id_and_serial(self):
        with tempfile.TemporaryDirectory() as root:
            r = pathlib.Path(root)
            for dev, vid, pid, serial, tty_ in (("1-2", "0483", "5740", "S1", "ttyACM3"), ("1-3", "1a86", "7523", None, "ttyACM0")):
                d = r / "devices" / dev
                (d / (dev + ":1.0")).mkdir(parents=True)
                (d / "idVendor").write_text(vid + "\n")
                (d / "idProduct").write_text(pid + "\n")
                if serial:
                    (d / "serial").write_text(serial + "\n")
                (r / "class/tty" / tty_).mkdir(parents=True)
                (r / "class/tty" / tty_ / "device").symlink_to(d / (dev + ":1.0"))
            (r / "class/tty/tty0").mkdir()  # a virtual console: no device
            (r / "bus/usb/devices").mkdir(parents=True)
            self.assertEqual(tool.unit_ports({"CHIMERA_SYSFS": root}), [tool.UnitPort("/dev/ttyACM3", "S1")])

    def test_every_cause_has_its_words(self):
        for c in tool.Cause:
            self.assertTrue(tool.NotBack(c, "/dev/ttyACM1", ("/dev/ttyACM1", "/dev/ttyACM2")).reason(), c)


class NotBackText(unittest.TestCase):
    """What a tester reads when the unit doesn't answer after the flash."""

    def setUp(self):
        bin_data, bk2, self.seal = make_pair()
        self.pkg = tool.check_pair("chimera", bin_data, bk2)

    def text(self, cause, port="/dev/ttyACM1", ports=()):
        return tool.not_back(self.pkg, tool.NotBack(cause, port, ports), 120.0)

    def test_the_whole_text(self):
        self.assertEqual(self.text(tool.Cause.NO_ANSWER), (
            "update: flashed, but the unit hadn't answered 120 s later: no answer from /dev/ttyACM1.\n"
            "What to do depends on the unit's screen:\n"
            "  - DON'T POWER OFF: it is still installing. Leave it on and wait until the screen changes.\n"
            "  - Its usual screen: run\n"
            "        python3 tools/chimera-usb.py status\n"
            "    The update is done if that shows `build 0.2.0 02e440e2` and `bank2 open ... seal=%s`.\n"
            "    If it shows anything else, run the same update command again.\n"
            "    If it doesn't answer, switch the unit off and on, only if the screen is NOT showing DON'T POWER OFF,\n"
            "    then run status again.\n"
            "  - Blank or dark: it is waiting in its USB loader. Unplug the USB cable, plug it back in,\n"
            "    and run the same update command again.\n"
            "With more than one unit on USB, name this one's port: CHIMERA_USB=<port> python3 tools/chimera-usb.py status"
        ) % self.seal.hex())

    def test_no_access_repeats_the_hint(self):
        t = self.text(tool.Cause.NO_ACCESS)
        self.assertIn("no access to /dev/ttyACM1", t)
        self.assertTrue(t.endswith("\nNo access to the port: add yourself to the dialout group (sudo usermod -aG dialout $USER, then log out and in), or on Linux run: " + tool.UDEV_HINT), t)

    def test_several_units_name_their_ports(self):
        t = self.text(tool.Cause.SEVERAL, None, ("/dev/ttyACM0", "/dev/ttyACM1"))
        self.assertIn("more than one unit is on USB (/dev/ttyACM0, /dev/ttyACM1)", t)

    def test_power_off_is_never_advised_during_the_install(self):
        for c in tool.Cause:
            t = self.text(c, ports=("/dev/ttyACM0", "/dev/ttyACM1"))
            for ln in t.splitlines():
                if "off and on" in ln:
                    self.assertIn("only if the screen is NOT showing DON'T POWER OFF", ln)
            self.assertIsNone(re.search(r"\b(rm|del|erase|format|dd|dfu-util)\b", t), t)


if __name__ == "__main__":
    unittest.main()
