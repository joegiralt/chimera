// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

/// TAPE's synthetic sources (spec § 5): eight of a kind, xorshift noise
/// seeded apart, written straight into the pool's arena. A model's cycles
/// follow a source's frames, rate and shape, not what it holds.
#[derive(Clone, Copy)]
pub(super) enum Tapes {
    /// 12 000 frames at 24 kHz, 18 KB: the LOOP and STRETCH rows.
    Long,
    /// Four transwave frames, top 512, at 48 kHz.
    Wave,
    /// 64 frames at 24 kHz, the fewest a source holds: a loop of all of it
    /// at SIZE 0; ONESHOT's 16 slices of 4 frames.
    Least,
    /// 1 024 frames at 8 kHz: room for the shortest legal loop, 256 frames
    /// at `inc` 16.
    Short,
}

/// Whether a block's notes go down again first: held, struck again, or
/// struck and released (TRON running out and let go in one block).
#[derive(Clone, Copy, PartialEq)]
pub(super) enum Hit {
    Hold,
    Again,
    AgainOff,
}

/// A TAPE row: its label, sources, the Sound's set-up over LOOP with TAPE
/// and AGE at 0.5, and what changes before each block. Notes 120–127
/// (`inc` at the clamp, ROOT 0 on 8 kHz sources).
pub(super) type TapeRow = (
    &'static str,
    Tapes,
    fn(&mut ParamSnapshot),
    fn(&mut ParamSnapshot, u32) -> Hit,
);

pub(super) const HOLD: fn(&mut ParamSnapshot, u32) -> Hit = |_, _| Hit::Hold;

/// TINY's cases, each in its own model's bill: SIZE 0 on the fewest
/// frames, then each in its shortest legal loop at XFADE ½.
#[unsafe(link_section = ".bank2.rodata.bench")]
pub(super) static TAPE_ROWS: [TapeRow; 21] = [
    (
        "LOOP",
        Tapes::Long,
        |p| p.tape_mut().expect("a TAPE Sound").xfade = 0.5,
        HOLD,
    ),
    (
        "STRETCH",
        Tapes::Long,
        |p| {
            {
                let tape = p.tape_mut().expect("a TAPE Sound");
                (tape.machine, tape.size) = (TapeMachine::Stretch, 0.0);
            }
            {
                let tape = p.tape_mut().expect("a TAPE Sound");
                (tape.kind, tape.period) = (StretchType::Mono, 109.0);
            }
        },
        HOLD,
    ),
    // C7, ±12 st every block: a level change every block, billed as at
    // STEAL GLIDE.
    (
        "WAVE C7",
        Tapes::Wave,
        |p| {
            p.tape_mut().expect("a TAPE Sound").machine = TapeMachine::Wave;
            p.pitch.steal = Steal::Glide;
        },
        |p, b| {
            p.pitch.pitch = if b % 2 == 0 { 12.0 } else { -12.0 };
            Hit::Hold
        },
    ),
    (
        "LOOP 64",
        Tapes::Least,
        |p| tiny(p, TapeModel::Walk, Direction::Loop),
        HOLD,
    ),
    (
        "REV 64",
        Tapes::Least,
        |p| {
            tiny(p, TapeModel::Walk, Direction::Loop);
            {
                let tape = p.tape_mut().expect("a TAPE Sound");
                (tape.start, tape.end) = (1.0, 0.0);
            }
        },
        HOLD,
    ),
    (
        "PING 64",
        Tapes::Least,
        |p| tiny(p, TapeModel::Walk, Direction::Ping),
        HOLD,
    ),
    (
        "SCRUB 64",
        Tapes::Least,
        |p| tiny(p, TapeModel::Scrub, Direction::Loop),
        HOLD,
    ),
    (
        "LOOP 256",
        Tapes::Short,
        |p| tiny(p, TapeModel::Walk, Direction::Loop),
        HOLD,
    ),
    (
        "REV 256",
        Tapes::Short,
        |p| {
            tiny(p, TapeModel::Walk, Direction::Loop);
            {
                let tape = p.tape_mut().expect("a TAPE Sound");
                (tape.start, tape.end) = (1.0, 0.0);
            }
        },
        HOLD,
    ),
    (
        "PING 256",
        Tapes::Short,
        |p| tiny(p, TapeModel::Walk, Direction::Ping),
        square,
    ),
    (
        "SCRUB 256",
        Tapes::Short,
        |p| tiny(p, TapeModel::Scrub, Direction::Loop),
        square,
    ),
    (
        "1SHOT",
        Tapes::Least,
        |p| {
            tiny(p, TapeModel::Walk, Direction::Forward);
            // ONE read no LENGTH: FORWARD plays the whole window.
            p.tape_mut().expect("a TAPE Sound").size = 1.0;
            p.tape_mut().expect("a TAPE Sound").slice =
                chimera_engine::dsp::tape_engine::SliceCode::new(17);
        },
        |_, _| Hit::Again,
    ),
    // INIT TAPE as it ships, its CLEAN LP4 at the open top (ADR 0374).
    (
        "TAPE 1SHOT",
        Tapes::Long,
        |p| *p = snapshot(EngineType::Tape),
        |_, _| Hit::Again,
    ),
    (
        "TRON",
        Tapes::Least,
        |p| {
            tiny(p, TapeModel::Walk, Direction::Forward);
            p.tape_mut().expect("a TAPE Sound").tron = Tron::On;
        },
        |_, _| Hit::AgainOff,
    ),
    // The 0.2 stress test's rows (private #771, private #777). TRANSWAVE steady, no level
    // change: `COST_WAVE`.
    (
        "WAVE",
        Tapes::Wave,
        |p| p.tape_mut().expect("a TAPE Sound").machine = TapeMachine::Wave,
        HOLD,
    ),
    // A 40 ms loop at XFADE ½ on the long source, `inc` 16: a 20 ms fade,
    // equal-power (`power_of` at every wrap, about one a block).
    (
        "LOOP 40",
        Tapes::Long,
        |params| {
            let tape = params.tape_mut().expect("a TAPE Sound");
            (tape.size, tape.xfade) = (0.55, 0.5);
        },
        HOLD,
    ),
    // CLASSIC POLY at its shortest SIZE: with PERIOD a sum-to-1 splice,
    // with none `power_of` at every splice (the storm).
    (
        "POLY",
        Tapes::Long,
        |p| stretch(p, StretchType::Poly, 109.0),
        HOLD,
    ),
    (
        "POLY NP",
        Tapes::Long,
        |p| stretch(p, StretchType::Poly, 0.0),
        HOLD,
    ),
    (
        "MONO NP",
        Tapes::Long,
        |p| stretch(p, StretchType::Mono, 0.0),
        HOLD,
    ),
    // GRAIN with the source's PERIOD, and with none: the lock its own
    // search found at note-on (in the warm blocks, not timed here).
    (
        "GRAIN P",
        Tapes::Long,
        |p| stretch(p, StretchType::Grain, 109.0),
        HOLD,
    ),
    (
        "GRAIN NP",
        Tapes::Long,
        |p| stretch(p, StretchType::Grain, 0.0),
        HOLD,
    ),
];

/// STRETCH at TYPE `k`, SIZE 0, PERIOD `period` (0: none).
pub(super) fn stretch(p: &mut ParamSnapshot, k: StretchType, period: f32) {
    {
        let tape = p.tape_mut().expect("a TAPE Sound");
        (tape.machine, tape.size) = (TapeMachine::Stretch, 0.0);
    }
    {
        let tape = p.tape_mut().expect("a TAPE Sound");
        (tape.kind, tape.period) = (k, period);
    }
}

/// SIZE 0, XFADE ½, ROOT 0: `inc` clamped on any source.
pub(super) fn tiny(p: &mut ParamSnapshot, model: TapeModel, d: Direction) {
    {
        let tape = p.tape_mut().expect("a TAPE Sound");
        (tape.machine, tape.direction) = (TapeMachine::of(model), d);
    }
    {
        let tape = p.tape_mut().expect("a TAPE Sound");
        (tape.size, tape.xfade, tape.root) = (0.0, 0.5, 0.0);
    }
}

/// POSITION a square wave, flipping every block: the bounds jump, and
/// PING-PONG clamps.
pub(super) fn square(p: &mut ParamSnapshot, b: u32) -> Hit {
    p.tape_mut().expect("a TAPE Sound").position = (b % 2) as f32;
    Hit::Hold
}

/// The TAPE page's slots: the engine's, as `Rig`'s, and
/// the audio's source reader, which answers the pool's gate.
pub(super) struct TapeRig<'t> {
    pub(super) inst_slot: &'t mut MaybeUninit<Instrument>,
    pub(super) fx_slot: &'t mut MaybeUninit<FxBus>,
    pub(super) shared_slot: &'t mut MaybeUninit<AudioShared>,
    pub(super) scope: &'t mut ScopeWriter,
    pub(super) dac: DacBlocks,
    pub(super) sources: &'t mut AudioToken,
}

/// The engine's slots and the bench's `AudioShared`, lent.
pub(super) type Slots<'t> = (
    &'t mut MaybeUninit<Instrument>,
    &'t mut MaybeUninit<FxBus>,
    &'t mut MaybeUninit<AudioShared>,
);

/// Cold runs a row takes, its worst block kept.
pub(super) const COLD_RUNS: u32 = 4;

/// A row's timing: its worst block, cycles a sample, and what admission
/// booked its notes at note-on.
pub(super) struct Timed {
    pub(super) worst: u32,
    pub(super) booked: Cost,
}

impl TapeRig<'_> {
    /// The worst block of `COLD_RUNS` runs of `TIMED_BLOCKS`, cycles a
    /// sample, `voices` notes of `row` down, each on its own source of
    /// `ids`, and what admission booked for them at note-on (the model's
    /// bill, its loop band and the rest of the voice). With `cold` the
    /// D-cache is cleaned and invalidated before every timed block, so a
    /// block starts with nothing cached, as one after the UI's would.
    #[inline(never)]
    fn time_cold(
        &mut self,
        perf: &Performance,
        &(_, _, setup, each): &TapeRow,
        ids: &[SourceId; BENCH_SOURCES],
        (voices, cold): (usize, bool),
    ) -> Timed {
        // SAFETY: the bench runs alone, before interrupts are unmasked;
        // `main`'s SCB and CPUID aren't in use until it returns, and these
        // only clean and invalidate the D-cache.
        let mut cp = unsafe { cortex_m::Peripherals::steal() };
        let (mut worst, mut booked) = (0u32, Cost::ZERO);
        for _ in 0..COLD_RUNS {
            let budget = SampleBudget::for_cpu(u32::MAX);
            let inst = Instrument::init_in_place(self.inst_slot, SAMPLE_RATE, budget);
            let fx = FxBus::init_in_place(self.fx_slot);
            let shared = AudioShared::init_in_place(self.shared_slot, perf);
            let p = &mut shared.parts[0];
            (*p.params, *p.mod_state) = (snapshot(EngineType::Tape), ModState::new());
            {
                let tape = p.params.tape_mut().expect("a TAPE Sound");
                (tape.tape, tape.age) = (0.5, 0.5);
            }
            setup(&mut p.params);
            hit(self.sources, inst, shared, (ids, voices), Hit::Again);
            booked = inst.allocator().sounding_cost();
            for b in 0..WARM_BLOCKS + TIMED_BLOCKS {
                let h = each(&mut shared.parts[0].params, b);
                hit(self.sources, inst, shared, (ids, voices), h);
                if cold {
                    cp.SCB.clean_invalidate_dcache(&mut cp.CPUID);
                }
                let start = DWT::cycle_count();
                let out = (&mut *fx, &mut self.dac, &mut *self.scope);
                tape_block(inst, self.sources, out, shared);
                let c = DWT::cycle_count().wrapping_sub(start);
                if b >= WARM_BLOCKS {
                    worst = worst.max(c);
                }
            }
        }
        // The row's notes die with its `Instrument`: nothing reads now.
        self.sources.store_sounding(0);
        Timed {
            worst: worst / BLOCK_SIZE as u32,
            booked,
        }
    }

    /// A strike's whole block in cycles, not a sample's: `voices` notes
    /// of `setup` struck in one block, each on its own source of `ids` or
    /// all on the first (`one`), the D-cache cold, the worst of
    /// `COLD_RUNS`. Each run moves START (`*fresh`), so STRETCH GRAIN's
    /// own-period search (`period::of_window`) finds no window kept.
    #[inline(never)]
    fn time_strike(
        &mut self,
        perf: &Performance,
        setup: fn(&mut ParamSnapshot),
        ids: &[SourceId; BENCH_SOURCES],
        (voices, one, fresh): (usize, bool, &mut u32),
    ) -> u32 {
        // SAFETY: as `time_cold`'s.
        let mut cp = unsafe { cortex_m::Peripherals::steal() };
        let same = [ids[0]; BENCH_SOURCES];
        let ids = if one { &same } else { ids };
        let mut worst = 0u32;
        for _ in 0..COLD_RUNS {
            let budget = SampleBudget::for_cpu(u32::MAX);
            let inst = Instrument::init_in_place(self.inst_slot, SAMPLE_RATE, budget);
            let fx = FxBus::init_in_place(self.fx_slot);
            let shared = AudioShared::init_in_place(self.shared_slot, perf);
            let p = &mut shared.parts[0];
            (*p.params, *p.mod_state) = (snapshot(EngineType::Tape), ModState::new());
            {
                let tape = p.params.tape_mut().expect("a TAPE Sound");
                (tape.tape, tape.age) = (0.5, 0.5);
            }
            setup(&mut p.params);
            *fresh += 1;
            p.params.tape_mut().expect("a TAPE Sound").start = *fresh as f32 * 0.005;
            for _ in 0..WARM_BLOCKS {
                let out = (&mut *fx, &mut self.dac, &mut *self.scope);
                tape_block(inst, self.sources, out, shared);
            }
            cp.SCB.clean_invalidate_dcache(&mut cp.CPUID);
            let start = DWT::cycle_count();
            hit(self.sources, inst, shared, (ids, voices), Hit::Again);
            let out = (&mut *fx, &mut self.dac, &mut *self.scope);
            tape_block(inst, self.sources, out, shared);
            worst = worst.max(DWT::cycle_count().wrapping_sub(start));
        }
        self.sources.store_sounding(0);
        worst
    }
}

/// One TAPE block with no notes: the bench's one call site, so the
/// engine's generic render inlines here in bank 2, never a copy in bank 1.
#[inline(never)]
pub(super) fn tape_block(
    inst: &mut Instrument,
    sources: &mut AudioToken,
    out: (&mut FxBus, &mut DacBlocks, &mut ScopeWriter),
    shared: &AudioShared,
) {
    inst.run_block(sources, out, shared, |_, _| {});
}

/// The TAPE and STREAM rows' sources and voices: eight (L8, GN8/8, ...), the
/// stream rings' and the arena's, not the pool's twelve (ADR 0341).
pub(super) const BENCH_SOURCES: usize = STREAM_VOICES;

/// The STRIKE screen's rows (private #777): label, set-up, voices, all on one
/// source. Labels short, as their bytes land in bank 1: L LOOP, GP GRAIN
/// with PERIOD, GN GRAIN with none, CN CLASSIC POLY with none; voices, and
/// /1 on one source, /8 on eight.
pub(super) type StrikeRow = (&'static str, fn(&mut ParamSnapshot), usize, bool);
#[unsafe(link_section = ".bank2.rodata.bench")]
pub(super) static STRIKES: [StrikeRow; 6] = [
    (
        "L8",
        |p| p.tape_mut().expect("a TAPE Sound").xfade = 0.5,
        BENCH_SOURCES,
        false,
    ),
    (
        "GP8",
        |p| stretch(p, StretchType::Grain, 109.0),
        BENCH_SOURCES,
        false,
    ),
    ("GN1", |p| stretch(p, StretchType::Grain, 0.0), 1, false),
    (
        "GN8/1",
        |p| stretch(p, StretchType::Grain, 0.0),
        BENCH_SOURCES,
        true,
    ),
    (
        "GN8/8",
        |p| stretch(p, StretchType::Grain, 0.0),
        BENCH_SOURCES,
        false,
    ),
    (
        "CN8",
        |p| stretch(p, StretchType::Poly, 0.0),
        BENCH_SOURCES,
        false,
    ),
];

/// Voice `v` struck at note 120 + `v` on `ids[v]` (`Hit::Again`), and let
/// go too (`AgainOff`).
pub(super) fn hit(
    sources: &mut AudioToken,
    inst: &mut Instrument,
    shared: &mut AudioShared,
    (ids, voices): (&[SourceId; BENCH_SOURCES], usize),
    h: Hit,
) {
    if h == Hit::Hold {
        return;
    }
    let view = sources.begin_block();
    for (v, &id) in ids.iter().enumerate().take(voices) {
        shared.parts[0].source = Some(id);
        let note = MidiNote::new(120 + v as u8).unwrap_or(MidiNote::A4);
        let kinds = [NoteKind::On(Velocity::DEFAULT), NoteKind::Off];
        for kind in kinds
            .into_iter()
            .take(if h == Hit::AgainOff { 2 } else { 1 })
        {
            let ev = NoteEvent {
                channel: MidiChannel::clamped(0),
                note,
                kind,
            };
            inst.handle_with(ev, shared, &view);
        }
    }
}

/// Eight sources of `t`; `None` if the arena can't take them (a booted
/// project's own sources and Sounds in it: boot NEW).
pub(super) fn tape_sources(project: &mut Project, t: Tapes) -> Option<[SourceId; BENCH_SOURCES]> {
    let (shape, count, frames, rate) = match t {
        Tapes::Long => (Shape::Plain, 1, 12_000, 24_000),
        Tapes::Wave => (Shape::Transwave, 4, 4 * wave::frame_len(512), 48_000),
        Tapes::Least => (Shape::Plain, 1, MIN_SOURCE_FRAMES, 24_000),
        Tapes::Short => (Shape::Plain, 1, 1_024, 8_000),
    };
    let len = DESC_LEN + 3 * frames.div_ceil(2) as usize;
    let desc = Descriptor::whole(shape, count, rate)?;
    let mut ids = [None; BENCH_SOURCES];
    for (i, id) in ids.iter_mut().enumerate() {
        let crc = 0xBE7C_0000 | (t as u32) << 8 | i as u32;
        let r = SourceRef { crc, frames, rate };
        *id = project.source_write(r, len, |b| {
            b[..DESC_LEN].copy_from_slice(&desc.to_bytes());
            let mut x = crc;
            for y in &mut b[DESC_LEN..] {
                x ^= x << 13;
                x ^= x >> 17;
                x ^= x << 5;
                *y = x as u8;
            }
        });
    }
    ids.iter()
        .all(Option::is_some)
        .then(|| ids.map(|id| id.unwrap_or(SourceId::ALL[0])))
}

/// Every source the bench wrote out of the pool and the arena again:
/// purged, and passed with the gate answered between looks (a block
/// begun, nothing sounding), till every hole closes and every slot drains.
pub(super) fn free_sources(project: &mut Project, sources: &mut AudioToken) {
    project.purge_unused_sources(0);
    let mut answer = || {
        let _ = sources.begin_block();
        true
    };
    while project.sources_pass_with(&mut answer) {}
    answer();
    answer();
    project.sources_pass_with(&mut answer);
}

/// The TAPE rows (spec § 5), each on its own sources, freed before the
/// next: `/VOICE` is the worst cold block with eight voices less with
/// none, over 8; LOOP's warm reading beside it shows the cold one is
/// cold; `8 VOICES` is LOOP's whole render, the bus in. Each line ends in
/// the bill admission booked a voice: the model's, its loop
/// band and the rest of the voice, the figure the reading must not pass.
/// `FULL`: the arena has no room for the row's eight sources beside the
/// booted project's (LOOP's take 144 KB of 160 KB): boot NEW.
#[inline(never)]
pub(super) fn tape_page(
    (inst_slot, fx_slot, shared_slot): Slots<'_>,
    (scope, sources): (&mut ScopeWriter, &mut AudioToken),
    project: &mut Project,
    rec: &mut Recorder<'_>,
) {
    let rig = &mut TapeRig {
        inst_slot,
        fx_slot,
        shared_slot,
        scope,
        dac: DacBlocks::new(),
        sources,
    };
    rec.clear();
    rec.heading("TAPE COLD /VOICE");
    let mut line = FmtBuf::new();
    for (i, row) in TAPE_ROWS.iter().enumerate() {
        line.clear();
        match tape_sources(project, row.1) {
            Some(ids) => {
                let perf = project.perf();
                let none = rig.time_cold(perf, row, &ids, (0, true)).worst;
                let all = rig.time_cold(perf, row, &ids, (BENCH_SOURCES, true));
                let per = all.worst.saturating_sub(none) / BENCH_SOURCES as u32;
                let bill = all.booked.0 / BENCH_SOURCES as u32;
                let _ = write!(line, "{} {per}/{bill}", row.0);
                if i == 0 {
                    let warm = rig.time_cold(perf, row, &ids, (BENCH_SOURCES, false)).worst;
                    let warm0 = rig.time_cold(perf, row, &ids, (0, false)).worst;
                    let warm = warm.saturating_sub(warm0) / BENCH_SOURCES as u32;
                    let _ = write!(line, " WARM {warm} 8V {}", all.worst);
                }
            }
            None => {
                let _ = write!(line, "{} FULL", row.0);
            }
        }
        free_sources(project, rig.sources);
        rec.line(Face::Value, line.as_str(), (4, 46 + i as i32 * 13));
    }
    rec.flush();
    // Each strike's whole block, cycles, out of the 640,000 at 480 MHz.
    rec.clear();
    rec.heading("STRIKE");
    let mut fresh = 0u32;
    match tape_sources(project, Tapes::Long) {
        Some(ids) => {
            for (i, &(label, setup, voices, one)) in STRIKES.iter().enumerate() {
                let perf = project.perf();
                let c = rig.time_strike(perf, setup, &ids, (voices, one, &mut fresh));
                line.clear();
                let _ = write!(line, "{label} {c}");
                rec.line(Face::Value, line.as_str(), (4, 46 + i as i32 * 18));
            }
        }
        None => rec.line(Face::Value, "FULL", (4, 46)),
    }
    free_sources(project, rig.sources);
    rec.flush();
}
