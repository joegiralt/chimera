// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

pub(super) const ROW_H: i32 = 25;
/// The ALGO screen's row pitch: ten rows, the kernel line and three FX
/// lines end at y 302, under 310 (`ROW_H` would push the FX lines off it).
pub(super) const ALGO_ROW_H: i32 = 22;
const _: () = assert!(46 + ROWS as i32 * ALGO_ROW_H + 16 + 2 * 10 <= 310);
/// One count per voice across the screen, 0 to 8: 25 px holds five
/// digits in the small face.
pub(super) const CELL_W: i32 = (theme::SCREEN_W - 8) / (MAX_VOICES as i32 + 1);

/// A bench line's font: a value in INK, or a label in its colour.
#[derive(Clone, Copy)]
pub(super) enum Face {
    Value,
    Label(Rgb565),
}

/// The bench's screen and its report together: text can only be drawn by
/// recording it, so `bench` reads exactly what the screens showed.
pub(super) struct Recorder<'a> {
    pub(super) display: &'a mut Display,
    pub(super) report: &'a mut Text,
}

impl Recorder<'_> {
    /// A new screen.
    pub(super) fn clear(&mut self) {
        draw::fill_rect(
            self.display,
            0,
            0,
            theme::SCREEN_W,
            theme::SCREEN_H,
            theme::BG,
        );
    }

    /// The screen's title, recorded as the report's heading.
    pub(super) fn heading(&mut self, text: &str) {
        self.report.heading(text);
        bench_screen::text(self.display, None, text, (4, 16));
    }

    pub(super) fn line(&mut self, face: Face, text: &str, at: (i32, i32)) {
        let display = &mut *self.display;
        self.report.drawn(text, |t| match face {
            Face::Value => bench_screen::text(display, None, t, at),
            Face::Label(c) => bench_screen::text(display, Some(c), t, at),
        });
    }

    pub(super) fn flush(&mut self) {
        bench_screen::flush(self.display);
    }
}

pub(super) fn show(
    rec: &mut Recorder<'_>,
    clocks: Clocks,
    rows: &[Counts; ROWS],
    kernel: u32,
    fx: &[u32; FX_ROWS],
) {
    rec.clear();
    let mut line = FmtBuf::new();
    let _ = write!(
        line,
        "BENCH REV {} {} MHZ",
        clocks.rev.label(),
        clocks.cpu_hz / 1_000_000
    );
    rec.heading(line.as_str());
    line.clear();
    let _ = write!(line, "CYCLES/SAMPLE, 1..{MAX_VOICES} VOICES");
    rec.line(Face::Label(theme::MID), line.as_str(), (4, 30));
    let mut y = 46;
    for (&(label, ..), counts) in PATCHES.iter().zip(rows) {
        voice_row(rec, &mut line, y, label, counts);
        y += ALGO_ROW_H;
    }
    line.clear();
    let _ = write!(line, "KERNEL /VOICE {kernel} (350)");
    rec.line(Face::Value, line.as_str(), (4, y));
    // Nine rows, three to a line: with FX_ROWS at 7 the old 18/14 spacing
    // put the third line at y 317; 16/10 keeps it at 307, under 310 (with
    // `master-tape`'s tenth a fourth line runs off the screen, not the
    // report).
    y += 16;
    for (i, (&(label, _), &c)) in FX.iter().zip(fx).enumerate() {
        // Each effect less MIX; MIX and the BUS rows as read.
        let c = if i == 0 || label.starts_with("BUS") {
            c
        } else {
            c.saturating_sub(fx[0])
        };
        line.clear();
        let _ = write!(line, "{label} {c}");
        let (col, row) = ((i % 3) as i32, (i / 3) as i32);
        rec.line(
            Face::Label(theme::INK2),
            line.as_str(),
            (4 + col * 78, y + row * 10),
        );
    }
    rec.flush();
}

/// The REVERB screen: each `REV` row less MIX and BUS+V as read, three to
/// a line as the FX screen's, then STRESS's and REV SWITCH MAX's costliest
/// blocks against their budget.
pub(super) fn show_reverb(
    rec: &mut Recorder<'_>,
    rev: &[u32; REV_ROWS],
    mix: u32,
    bus_v: u32,
    (
        [
            [first, after],
            [gate1, gate2],
            [room1, room2],
            [hall1, hall2],
            [bloom1, bloom2],
        ],
        budget,
    ): ([[u32; 2]; 5], u32),
    (switch, switch_budget): (u32, u32),
) {
    rec.clear();
    rec.heading("REVERB");
    let mut line = FmtBuf::new();
    let rows = REV
        .iter()
        .map(|&(label, _)| label)
        .zip(rev.iter().map(|&c| c.saturating_sub(mix)));
    let cells = rows.chain([("BUS+V", bus_v)]);
    let mut y = 46;
    for (i, (label, c)) in cells.enumerate() {
        line.clear();
        let _ = write!(line, "{label} {c}");
        let (col, row) = ((i % 3) as i32, (i / 3) as i32);
        y = 46 + row * 10;
        rec.line(Face::Label(theme::INK2), line.as_str(), (4 + col * 78, y));
    }
    // Keys before ORBIT starts, then after, as MEMORY's STRESS: a TYPE a
    // line, as `FmtBuf` holds 32 bytes.
    let rows = [
        ("QUAD", first, after),
        ("GATE", gate1, gate2),
        ("ROOM", room1, room2),
        ("HALL", hall1, hall2),
        ("BLOOM", bloom1, bloom2),
    ];
    for (label, a, b) in rows {
        y += 10;
        line.clear();
        let _ = write!(line, "STRESS {label} {a}/{b}");
        rec.line(Face::Label(theme::INK2), line.as_str(), (4, y));
    }
    y += 10;
    line.clear();
    let _ = write!(line, "STRESS BUDGET {budget}");
    rec.line(Face::Label(theme::INK2), line.as_str(), (4, y));
    line.clear();
    let _ = write!(line, "REV SWITCH MAX {switch}/{switch_budget}");
    rec.line(Face::Label(theme::INK2), line.as_str(), (4, y + 10));
    rec.flush();
}

/// A screen of `rows`' labels and their counts under `heading`: a ROUTING
/// page or FORMANT.
pub(super) fn show_rows(
    rec: &mut Recorder<'_>,
    heading: &str,
    rows: &[RoutingRow],
    counts: &[Counts],
) {
    rec.clear();
    let mut line = FmtBuf::new();
    rec.heading(heading);
    for (i, (&(label, ..), c)) in rows.iter().zip(counts).enumerate() {
        voice_row(rec, &mut line, 46 + i as i32 * ROW_H, label, c);
    }
    rec.flush();
}

/// The sizes behind the D2 budget, the exclusive state's two timings and
/// the project CRC's.
pub(super) fn show_memory(
    rec: &mut Recorder<'_>,
    (rebuild, proj_crc): (u32, u32),
    note_on: u32,
    (lowest, dark, light): (u32, u32, u32),
) {
    use core::mem::size_of;
    rec.clear();
    rec.heading("MEMORY");
    let lines = [
        format_args!("VOICE {}", size_of::<Voice>()),
        format_args!("SLOT {}", size_of::<EngineSlot>()),
        format_args!("MODAL {}", size_of::<ModalEngine>()),
        format_args!("SYM POOL {}", size_of::<SymPool>()),
        format_args!("INSTR {}/{VOICE_RAM_BUDGET}", size_of::<Instrument>()),
        format_args!("REBUILD {rebuild} CYC"),
        format_args!("SYM NOTE-ON {note_on} CYC"),
        format_args!("SYM NOTE-ON LOW {lowest} CYC"),
        // The whole note-on and block, against the audio budget; then
        // what COLOR 0 adds, its six passes over the line.
        format_args!("DARK NOTE+BLOCK {dark} CYC"),
        format_args!("DARK +6 PASSES {} CYC", dark.saturating_sub(light)),
        // One project's CRC, every slot filled: the project status's cost.
        format_args!("PROJ CRC {proj_crc} CYC"),
    ];
    show_lines(rec, lines.into_iter());
}

/// The STRESS screen: the costliest block of each run (keys before ORBIT,
/// then after) against the block budget, and the most voices it sounded;
/// with ORBIT, each run's costliest ORBIT block and the block ORBIT
/// starts in, whole. Then the LOAD runs' (a Sound loaded into Part 6 every
/// UI frame, then into Parts 1-5 at once, keys first) and the MOVE run's
/// (a knob turned on every Part every block); each run's knobs' ease, the
/// most in any block and in its costliest block; and what the bill
/// counted at its costliest block (first, after, LOAD 6, LOAD 1-5, MOVE).
pub(super) fn show_stress(rec: &mut Recorder<'_>, runs: [Stress; 5], budget: u32) {
    let [s1, s2, l1, l5, mv] = runs;
    rec.clear();
    rec.heading("STRESS");
    let (k, p, b) = (
        runs.map(|r| r.knobs.0),
        runs.map(|r| r.knobs.1),
        runs.map(|r| r.billed),
    );
    let lines = [
        format_args!(
            "STRESS {}/{}/{budget} {}/{}V",
            s1.worst, s2.worst, s1.most, s2.most
        ),
        format_args!("STRESS ORBIT {}/{} CYC", s1.orbit, s2.orbit),
        format_args!("STRESS T0 {}/{}", s1.t0, s2.t0),
    ];
    let shown = if cfg!(feature = "orbit") { 3 } else { 1 };
    let more = [
        format_args!("STRESS LOAD {}/{}/{budget}", l1.worst, l5.worst),
        format_args!("STRESS MOVE {}/{budget}", mv.worst),
        format_args!("KNOBS MAX {}/{}/{}/{}/{}", k[0], k[1], k[2], k[3], k[4]),
        format_args!("KNOBS PEAK {}/{}/{}/{}/{}", p[0], p[1], p[2], p[3], p[4]),
        format_args!("BILLED {}/{}/{}/{}/{}", b[0], b[1], b[2], b[3], b[4]),
    ];
    show_lines(rec, lines.into_iter().take(shown).chain(more));
}

/// `lines` down the screen, 22 px apart, and flushed.
pub(super) fn show_lines<'a>(
    rec: &mut Recorder<'_>,
    lines: impl Iterator<Item = core::fmt::Arguments<'a>>,
) {
    let mut line = FmtBuf::new();
    for (i, args) in lines.enumerate() {
        line.clear();
        let _ = line.write_fmt(args);
        rec.line(Face::Value, line.as_str(), (4, 46 + i as i32 * 22));
    }
    rec.flush();
}

/// `label`'s per-voice cost (`Counts::per_voice`), its worst
/// (`Counts::worst_voice`) and bill, with the voices that sounded when
/// fewer than all, in the small face so the line never runs off the
/// screen; then its costliest block at each voice count, 0 to 8.
pub(super) fn voice_row(
    rec: &mut Recorder<'_>,
    line: &mut FmtBuf,
    y: i32,
    label: &str,
    counts: &Counts,
) {
    line.clear();
    let _ = write!(
        line,
        "{label} M{} W{} B{}",
        counts.per_voice(),
        counts.worst_voice(),
        counts.bill
    );
    if counts.spans < MAX_VOICES {
        let _ = write!(line, " ({} V)", counts.spans);
    }
    if counts.over() {
        let _ = write!(line, " OVER");
    }
    rec.line(Face::Label(theme::INK), line.as_str(), (4, y));
    // One cell per count: the counts together overflow a `FmtBuf`.
    for (i, c) in counts.worst.iter().enumerate() {
        line.clear();
        if *c == u16::MAX {
            let _ = write!(line, "OVER");
        } else {
            let _ = write!(line, "{c}");
        }
        rec.line(
            Face::Label(theme::INK2),
            line.as_str(),
            (4 + i as i32 * CELL_W, y + 12),
        );
    }
}
