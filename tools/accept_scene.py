# Copyright (C) 2026 Joe Giralt
# SPDX-License-Identifier: GPL-3.0-or-later

"""The performance acceptance scene (chimera-releases#41 item 10): the
shipping build under a full performance, its worst block read against the
deadline. A bill or share change that frees room passes this first.

    python3 tools/accept_scene.py [--seconds N] [--programs P1,..,P6] [--wav OUT.wav]

On whatever firmware the unit runs (`just flash`'s, ORBIT or not), over its
console and its USB MIDI port:
- six Parts, each on its own channel (Part 6 on 16, the MPE upper zone's
  master, three note channels), PROGRAM IN on, a project Sound into each by
  program change (bank 0: the project's slots, NEW's are the factory set);
- ORBIT playing, chords held on every Part past the voice limit, re-struck,
  MPE notes bending and pressing on their own channels;
- the built-in CCs in bursts (CUTOFF, RESO, LEVEL, PAN), the sends from 0 up
  (the FX woken near the voice limit), the Part EQ, SMART EQ and the
  compressor's key turned on mid-scene;
- with `--wav`, the USB audio recorded, and played back into the unit.

Every second it reads `stats` (each read restarts `peak_pct`) and at the
end prints the worst block in percent of the deadline, overruns, load
sheds, drops, stream underruns, the voices and booked share at their most,
the UI loop's peak, and the firmware and chip. Exit 1 if an overrun or a
shed happened, or a block passed `--limit` (default 90 %; `--heavy` 92 %, ADR 0343).

Standard library only, beside `amidi -l`, `pw-record`/`pw-play` for
`--wav`. Never writes the card or flash; the scene's settings and Sounds
are the unit's working state (projects are disposable for tests).
"""

import argparse
import importlib.util
import os
import pathlib
import re
import subprocess
import sys
import threading
import time

TOOLS = pathlib.Path(__file__).resolve().parent
_spec = importlib.util.spec_from_file_location("chimera_usb", TOOLS / "chimera-usb.py")
usb = importlib.util.module_from_spec(_spec)
_spec.loader.exec_module(usb)

PARTS = 6
# Part 6 sits on the upper zone's master channel (16, index 15); its notes
# come on 15, 14, 13 and 12: 24 keys held in all.
CHANNELS = (0, 1, 2, 3, 4, 15)
MPE_NOTE_CHANNELS = (14, 13, 12, 11)
# Bank 0 programs (the project's slots 1-128): NEW's Parts 1-5 (TX BASS,
# TX EPIANO, MORPH PAD, TX BELL, SAW LEAD) and slot 3 on Part 6.
PROGRAMS = (0, 1, 6, 3, 4, 2)
# Each Part's chord, low to high: 4 notes, 24 held in all, past twelve.
CHORDS = (
    (36, 43, 48, 55),
    (60, 64, 67, 71),
    (48, 55, 60, 64),
    (72, 76, 79, 83),
    (62, 65, 69, 72),
    (57, 60, 64, 67),
)
# Built-in CCs (docs/guide/MIDI.md): LEVEL, PAN, RESO, CUTOFF; the sends.
CC_BURST = (7, 10, 71, 74)
CC_SENDS = (91, 93, 94)


def note_on(ch, note, vel=100):
    return bytes((0x90 | ch, note, vel))


def note_off(ch, note):
    return bytes((0x80 | ch, note, 0))


def cc(ch, num, val):
    return bytes((0xB0 | ch, num, val))


def bend(ch, value14):
    return bytes((0xE0 | ch, value14 & 0x7F, value14 >> 7))


def pressure(ch, val):
    return bytes((0xD0 | ch, val))


def program(ch, prog):
    # Bank 0 (CC 0 then CC 32) before the program change.
    return cc(ch, 0, 0) + cc(ch, 32, 0) + bytes((0xC0 | ch, prog))


def mpe_upper(members):
    """RPN 6 on channel 16: the upper zone with `members` note channels."""
    return cc(15, 101, 0) + cc(15, 100, 6) + cc(15, 6, members) + cc(15, 101, 127) + cc(15, 100, 127)


def setup_lines(programs_on=True):
    """The console lines that set the scene up before any note."""
    lines = ["ed orbit stop"]
    if programs_on:
        lines.append("ed set MIDI.PRGIN ON")
    for part, ch in zip(range(1, PARTS + 1), CHANNELS):
        lines.append("ed set PART%d.CH %d" % (part, ch))
        lines.append("ed set PART%d.MAX_VOICES AUTO" % part)
    return lines


def wake_lines():
    """Mid-scene: the Part EQ, SMART EQ and the compressor's key on."""
    return [
        "ed set PART1.TILT 3",
        "ed set PART3.LO_CUT ON",
        "ed set COMP.SMART_EQ ON",
        "ed set COMP.KEY #1",
    ]


# The heavy set (`--heavy`): Parts 1 to 3 from bank 1's INITs, each made
# its engine's costliest: MODAL's bank at 48 modes (RES48), SYMP with BODY
# and the ensemble (SYM+), ALGO's A16 ∪ A17 with six operators and FDBK.
# Parts 4 to 6 keep the project's slots (`--programs`): a DRUM kit and a
# streamed TAPE source come only from a project holding them.
HEAVY = (
    (1, ["ed set MODAL.MODE BANK", "ed set MODAL.MODES 48"]),
    (1, ["ed set MODAL.MODE SYMP", "ed set MODAL.BODY 1", "ed set MODAL.E.MIX 0.5"]),
    (
        0,
        ["ed set ALGO.ALG_A A16", "ed set ALGO.ALG_B A17"]
        + ["ed set OP_%s.LEVEL 99" % op for op in "ABCDEF"]
        + ["ed set OP_%s.FDBK 7" % op for op in "ABCDEF"],
    ),
)


def init_program(ch, prog):
    """Bank 1 (the INITs) before the program change."""
    return cc(ch, 0, 0) + cc(ch, 32, 1) + bytes((0xC0 | ch, prog))


def loads(programs, heavy):
    """The program changes, Part by Part, and the console lines that follow
    each: pure, for tests."""
    out = []
    for part, (ch, prog) in enumerate(zip(CHANNELS, programs)):
        if heavy and part < len(HEAVY):
            init, lines = HEAVY[part]
            out.append((init_program(ch, init), ["ed part %d" % (part + 1)] + lines))
        else:
            out.append((program(ch, prog), []))
    return out


def events(seconds, programs):
    """The scene's MIDI, as (time in s, bytes), sorted: pure, for tests.
    The programs load before it (`loads`)."""
    ev = [(0.0, mpe_upper(len(MPE_NOTE_CHANNELS)))]
    for ch in CHANNELS[: len(programs)]:
        ev += [(0.1, cc(ch, num, 0)) for num in CC_SENDS]
    # Chords down at 1 s on every Part, the MPE notes on their own channels.
    for ch, chord in zip(CHANNELS[:-1], CHORDS):
        ev += [(1.0 + 0.01 * idx, note_on(ch, note)) for idx, note in enumerate(chord)]
    for idx, (ch, note) in enumerate(zip(MPE_NOTE_CHANNELS, CHORDS[-1])):
        ev.append((1.0 + 0.01 * idx, note_on(ch, note)))
    # The FX wake near the limit at a third of the way: sends 0 -> 100.
    wake = seconds / 3
    for ch in CHANNELS:
        ev += [(wake + 0.02 * idx, cc(ch, num, 100)) for idx, num in enumerate(CC_SENDS)]
    # Bursts: every 20 ms a built-in CC on every Part, a triangle over 4 s;
    # the MPE notes bend and press; every 0.5 s one Part's chord re-struck.
    step, when, tick = 0.02, 1.5, 0
    while when < seconds - 1.0:
        tri = abs((tick % 200) - 100) + 14
        for ch in CHANNELS[:-1]:
            ev.append((when, cc(ch, CC_BURST[tick % len(CC_BURST)], min(tri, 127))))
        for ch in MPE_NOTE_CHANNELS:
            ev.append((when, bend(ch, 8192 + (tri - 64) * 40)))
            ev.append((when, pressure(ch, tri)))
        if tick % 25 == 0:
            part = (tick // 25) % (PARTS - 1)
            ch, chord = CHANNELS[part], CHORDS[part]
            ev += [(when, note_off(ch, note)) for note in chord]
            ev += [(when + 0.005, note_on(ch, note, 80 + (tick // 25) % 40)) for note in chord]
        when, tick = when + step, tick + 1
    # Everything off at the end, the sends back to 0.
    end = seconds - 0.5
    for ch, chord in zip(CHANNELS[:-1], CHORDS):
        ev += [(end, note_off(ch, note)) for note in chord]
    for ch, note in zip(MPE_NOTE_CHANNELS, CHORDS[-1]):
        ev.append((end, note_off(ch, note)))
    for ch in CHANNELS:
        ev += [(end, cc(ch, num, 0)) for num in CC_SENDS]
    # The upper zone off again: SETTINGS keep it.
    ev.append((seconds - 0.2, mpe_upper(0)))
    ev.sort(key=lambda event: event[0])
    return ev


STAT_KEYS = ("peak_pct", "overruns", "load_sheds", "desyncs", "stream_underruns", "cost_pct", "loop_peak_us")


def parse_stats(text):
    """`stats`' lines as numbers: the keys above, `voices now peak`, the
    drops' sum."""
    out = {}
    for line in text.splitlines():
        words = line.split()
        if len(words) >= 2 and words[0] in STAT_KEYS and words[1].lstrip("-").isdigit():
            out[words[0]] = int(words[1])
        elif words[:1] == ["voices"] and len(words) >= 3:
            out["voices"] = int(words[2])
        elif words[:1] == ["drops"]:
            out["drops"] = sum(int(word) for word in words[1:] if word.isdigit())
    return out


def summarise(reads):
    """The worst of each read: peaks at their most, counters as the last
    read less the first."""
    if not reads:
        return {}
    first, last = reads[0], reads[-1]
    total = {key: max(read.get(key, 0) for read in reads) for key in ("peak_pct", "cost_pct", "voices", "loop_peak_us")}
    for key in ("overruns", "load_sheds", "desyncs", "stream_underruns", "drops"):
        total[key] = last.get(key, 0) - first.get(key, 0)
    return total


LIMIT, HEAVY_LIMIT = 90, 92


def verdict(total, limit, errors=(), orbit_played=True):
    """Failures, as text: none means the scene passed. No `stats` read is a
    failure, as is a console ERR or ORBIT that never played."""
    if not total:
        return ["no stats read"]
    counters = ("overruns", "load_sheds", "desyncs", "drops", "stream_underruns")
    bad = ["%s %d" % (key, total[key]) for key in counters if total.get(key, 0)]
    bad += ["console: %s" % err for err in errors]
    if not orbit_played:
        bad.append("ORBIT never played")
    if total.get("peak_pct", 0) > limit:
        bad.append("peak_pct %d over %d" % (total["peak_pct"], limit))
    return bad


def midi_port():
    """The unit's rawmidi device, from `amidi -l`."""
    listing = subprocess.run(["amidi", "-l"], capture_output=True, text=True).stdout
    for line in listing.splitlines():
        found = re.search(r"hw:(\d+),(\d+)(?:,\d+)?\s+Chimera", line)
        if found:
            return "/dev/snd/midiC%sD%s" % found.groups()
    raise SystemExit("no Chimera MIDI port in `amidi -l`")


def ask(conn, line):
    """`line`'s answer; a console that went away (USB, not the audio) is
    reopened once and counted in `Console.drops`."""
    try:
        status, body = usb.request(conn.link, line)
    except (usb.NoAnswer, usb.Vanished):
        conn.drops += 1
        conn.link.close()
        time.sleep(1.0)
        conn.link = usb.open_conn(usb.target(os.environ))
        status, body = usb.request(conn.link, line)
    text = body.decode(errors="replace")
    if status is usb.Status.ERR:
        print("  %s -> ERR %s" % (line, text.strip()), file=sys.stderr)
        conn.errors.append("%s: %s" % (line, text.strip()))
    return text


class Console:
    """The unit's console link, reopened when it drops."""

    def __init__(self):
        self.link = usb.open_conn(usb.target(os.environ))
        self.drops = 0
        self.errors = []

    def close(self):
        self.link.close()


def play(port, ev, start, stop):
    with open(port, "wb", buffering=0) as out:
        for when, data in ev:
            if stop.is_set():
                return
            wait = start + when - time.monotonic()
            if wait > 0:
                time.sleep(wait)
            out.write(data)


def known_project(conn, wanted):
    """Load project `wanted` (an id; the loaded one if None) as saved, its
    unsaved edits discarded: the scene starts from a known state."""
    ask(conn, "ed projects")
    time.sleep(0.5)
    listing = ask(conn, "ed since 0")
    loaded = re.search(r'^project ".*" (\d+) ', listing, re.M)
    ident = wanted if wanted is not None else (int(loaded.group(1)) if loaded else None)
    gens = dict(re.findall(r'^proj (\d+) ".*" \S+ gen (\d+)', listing, re.M))
    if ident is None or str(ident) not in gens:
        conn.errors.append("no project %s to start from" % ident)
        return
    ask(conn, "ed project load %d %s discard" % (ident, gens[str(ident)]))
    # The note queue is held while the card reads (ADR 0099): start after.
    time.sleep(4.0)


def orbit_playing(conn):
    return re.search(r"^song playing", ask(conn, "ed since 0"), re.M) is not None


def run(args):
    programs = tuple(int(prog) for prog in args.programs.split(",")) if args.programs else PROGRAMS
    port = midi_port()
    conn = Console()
    rec = playback = None
    try:
        status = ask(conn, "status")
        known_project(conn, args.project)
        for line in setup_lines():
            ask(conn, line)
        with open(port, "wb", buffering=0) as out:
            for msg, lines in loads(programs, args.heavy):
                out.write(msg)
                time.sleep(0.3)
                for line in lines:
                    ask(conn, line)
        time.sleep(2.0)
        ev = events(args.seconds, programs)
        stop = threading.Event()
        if args.wav:
            src = "alsa_input.usb-Chimera_Chimera"
            rec = subprocess.Popen(["pw-record", "--target", args.source or src, "--rate", "48000", "--channels", "2", args.wav])
            if args.play:
                playback = subprocess.Popen(["pw-play", "--target", args.sink, args.play])
        start = time.monotonic()
        player = threading.Thread(target=play, args=(port, ev, start, stop))
        player.start()
        ask(conn, "stats")
        reads, woke, orbit, played = [], False, False, False
        while player.is_alive():
            time.sleep(1.0)
            now = time.monotonic() - start
            if not orbit and now > 1.2:
                ask(conn, "ed orbit play")
                orbit = True
            if not woke and now > args.seconds / 2:
                for line in wake_lines():
                    ask(conn, line)
                woke = True
            read = parse_stats(ask(conn, "stats"))
            if "peak_pct" not in read:
                continue
            reads.append(read)
            print("%5.1f s  peak %3d%%  voices %2d  cost %3d%%  sheds %d  overruns %d" % (
                now, read.get("peak_pct", 0), read.get("voices", 0), read.get("cost_pct", 0),
                read.get("load_sheds", 0), read.get("overruns", 0)))
        # After the MIDI: `ed since`'s long answer slows USB MIDI in, and
        # the queue would thin the expression (counted as drops).
        played = orbit_playing(conn)
        ask(conn, "ed orbit stop")
        last = parse_stats(ask(conn, "stats"))
        if "peak_pct" in last:
            reads.append(last)
    finally:
        for proc in (playback, rec):
            if proc:
                proc.terminate()
        conn.close()
    total = summarise(reads)
    ident = [line for line in status.splitlines() if line.split()[:1] in (["firmware"], ["build"], ["chip"], ["rev"], ["cpu"])]
    print("\n".join(ident))
    print("scene %d s, programs %s%s" % (args.seconds, ",".join(map(str, programs)), ", heavy" if args.heavy else ""))
    print("%-17s %s" % ("orbit_played", "yes" if played else "no"))
    print("%-17s %d" % ("console_drops", conn.drops))
    for key in ("peak_pct", "voices", "cost_pct", "loop_peak_us", "overruns", "load_sheds", "desyncs", "drops", "stream_underruns"):
        print("%-17s %d" % (key, total.get(key, 0)))
    # The heavy set's 92 %: the owner's, with RES at 0.4's bill and its
    # strikes billed in phase 3 (ADR 0343, 2026-11-26).
    limit = args.limit if args.limit is not None else (HEAVY_LIMIT if args.heavy else LIMIT)
    bad = verdict(total, limit, conn.errors, played)
    print("FAIL " + ", ".join(bad) if bad else "PASS")
    return 1 if bad else 0


def main(argv):
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--seconds", type=int, default=60)
    parser.add_argument("--programs", help="six bank-0 programs, comma separated")
    parser.add_argument("--limit", type=int, help="worst block allowed, percent of the deadline (default 90, heavy 92)")
    parser.add_argument("--wav", help="record the USB audio here")
    parser.add_argument("--source", help="PipeWire source to record (default: the Chimera's)")
    parser.add_argument("--play", help="a WAV to play into the unit's USB audio while recording")
    parser.add_argument("--sink", default="alsa_output.usb-Chimera_Chimera")
    parser.add_argument("--project", type=int, help="the project to start from (default: the loaded one, as saved)")
    parser.add_argument("--heavy", action="store_true", help="Parts 1-3 RES48, SYM+ and A16+17 (HEAVY)")
    return run(parser.parse_args(argv))


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
