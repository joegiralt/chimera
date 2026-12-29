// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

/// The areas a build may bench, each with its feature's state.
pub(super) const AREAS: [(bool, &str); 7] = [
    (cfg!(feature = "bench-algo"), "ALGO"),
    (cfg!(feature = "bench-routing"), "ROUTING"),
    (cfg!(feature = "bench-memory"), "MEMORY"),
    (cfg!(feature = "bench-stress"), "STRESS"),
    (cfg!(feature = "bench-orbit"), "ORBIT"),
    (cfg!(feature = "bench-tape"), "TAPE"),
    (cfg!(feature = "bench-prism"), "PRISM"),
];

/// The build's areas, its silicon and clock: the report's first line.
pub(super) fn title(rec: &mut Recorder<'_>, clocks: Clocks) {
    rec.clear();
    let mut line = FmtBuf::new();
    let _ = write!(line, "BENCH");
    for (_, area) in AREAS.iter().filter(|a| a.0) {
        let _ = write!(line, " {area}");
    }
    let _ = write!(
        line,
        " REV {} {} MHZ",
        clocks.rev.label(),
        clocks.cpu_hz / 1_000_000
    );
    rec.heading(line.as_str());
    rec.flush();
}

/// The ALGO, FX, ROUTING, MEMORY, STRESS and ORBIT pages this build has: out of `run`, so
/// its frame stays under the stack check's 8 KB with the TAPE page's scope
/// in it.
#[inline(never)]
pub(super) fn algo_pages(
    clocks: Clocks,
    (inst_slot, fx_slot, shared_slot, scope, dac): (
        &'static mut MaybeUninit<Instrument>,
        &'static mut MaybeUninit<FxBus>,
        &'static mut MaybeUninit<AudioShared>,
        &'static mut ScopeWriter,
        &'static mut DacBlocks,
    ),
    project: &Project,
    rec: &mut Recorder<'_>,
    proj_crc: u32,
) {
    let mut rig = Rig {
        cpu_hz: clocks.cpu_hz,
        inst_slot,
        fx_slot,
        shared_slot,
        perf: project.perf(),
        scope,
        dac,
    };
    #[cfg(feature = "bench-algo")]
    {
        algo_page(&mut rig, rec, clocks);
        hold(clocks);
    }
    #[cfg(feature = "pc-sample")]
    pc_page(&mut rig, rec);
    #[cfg(feature = "bench-routing")]
    routing_pages(&mut rig, rec, clocks);
    #[cfg(feature = "bench-memory")]
    memory_page(&mut rig, rec, clocks, proj_crc);
    #[cfg(feature = "bench-stress")]
    stress_pages(&mut rig, rec, clocks);
    #[cfg(feature = "bench-stress")]
    reverb_pages(&mut rig, rec, clocks);
    #[cfg(feature = "bench-orbit")]
    orbit_pages(&mut rig, rec, clocks);
    #[cfg(feature = "bench-prism")]
    prism_pages(&mut rig, rec, clocks);
    let _ = (&mut rig, rec, proj_crc);
}

/// Where ALGO's 6 OP and 1 OP rows at eight voices spend their cycles:
/// each row's PCs as `PC COUNT`, the busiest first, until the report is
/// full (private #793). `tools` maps them to functions on the ELF.
#[cfg(feature = "pc-sample")]
pub(super) fn pc_page(rig: &mut Rig<'_>, rec: &mut Recorder<'_>) {
    #[unsafe(link_section = ".bank2.rodata.bench")]
    static PC_ROWS: [(&str, fn() -> ParamSnapshot); 2] = [
        ("6 OP", || algo(AlgoId::A1, ALL, 0)),
        ("1 OP", || algo(AlgoId::A1, 0b1, 0)),
    ];
    crate::pc_sample::start();
    rec.clear();
    let mut line = FmtBuf::new();
    for &(label, patch) in &PC_ROWS {
        let setup = |s: &mut AudioShared| *s.parts[0].params = black_box(patch());
        let (cycles, ..) = rig.time(&setup, &|_, _| {}, MAX_VOICES, 36, 12);
        let s = crate::pc_sample::taken();
        line.clear();
        let _ = write!(line, "PC {label} {cycles} {}", s.len());
        rec.heading(line.as_str());
        // Runs of one 128-B granule, busiest first: at most 160 a row; a
        // caller (odd) apart from a PC.
        for p in s.iter_mut() {
            *p &= !126;
        }
        s.sort_unstable();
        let mut runs = [(0u32, 0u16); 160];
        let mut i = 0;
        while i < s.len() {
            let j = s[i..]
                .iter()
                .position(|&p| p != s[i])
                .map_or(s.len(), |k| i + k);
            let n = (j - i) as u16;
            if let Some(m) = runs.iter_mut().min_by_key(|r| r.1).filter(|m| m.1 < n) {
                *m = (s[i], n);
            }
            i = j;
        }
        runs.sort_unstable_by_key(|r| core::cmp::Reverse(r.1));
        for (pc, n) in runs.iter().filter(|r| r.1 > 0) {
            line.clear();
            let _ = write!(line, "{pc:08X} {n}");
            rec.line(Face::Value, line.as_str(), (4, 40));
        }
    }
    crate::pc_sample::stop();
    rec.flush();
}

/// The ALGO screen: each patch at 1..8 voices, the kernel and the FX bus.
#[cfg(feature = "bench-algo")]
pub(super) fn algo_page(rig: &mut Rig<'_>, rec: &mut Recorder<'_>, clocks: Clocks) {
    let mut rows = [Counts::default(); ROWS];
    for (row, &(_, patch, low, step)) in rows.iter_mut().zip(&PATCHES) {
        for n in 0..=MAX_VOICES {
            let setup = |s: &mut AudioShared| *s.parts[0].params = black_box(patch());
            row.add(n, rig.time(&setup, &|_, _| {}, n, low, step));
        }
    }
    let fx: [u32; FX_ROWS] = core::array::from_fn(|i| rig.time_bus(FX[i].1));
    let kernel = time_kernel();
    show(rec, clocks, &rows, kernel, &fx);
    hold(clocks);
    let mut formant = [Counts::default(); FORMANT_ROWS];
    time_rows(rig, &FORMANT, &mut formant, (36, 10));
    show_rows(rec, "FORMANT", &FORMANT, &formant);
    hold(clocks);
    warm_page(rig, rec);
    hold(clocks);
    va_page(rig, rec, "VA", &VA);
    // VA by its note: MIX on the saw (its solo) and off WAVE's
    // anchors (the pair's runs), twelve notes a semitone apart from each low.
    hold(clocks);
    va_page(rig, rec, "VA NOTE", &VA_NOTE);
    hold(clocks);
    va_page(rig, rec, "VA OFF NOTE", &VA_OFF_NOTE);
}

/// A screen of VA `rows`, each at 0 to `MAX_VOICES` voices.
#[cfg(any(feature = "bench-algo", feature = "bench-routing"))]
fn va_page(rig: &mut Rig<'_>, rec: &mut Recorder<'_>, heading: &str, rows: &[Row]) {
    rec.clear();
    let mut line = FmtBuf::new();
    rec.heading(heading);
    for (i, &(label, patch, low, step)) in rows.iter().enumerate() {
        let mut counts = Counts::default();
        for n in 0..=MAX_VOICES {
            let setup = |s: &mut AudioShared| *s.parts[0].params = black_box(patch());
            counts.add(n, rig.time(&setup, &|_, _| {}, n, low, step));
        }
        voice_row(rec, &mut line, 46 + i as i32 * ROW_H, label, &counts);
    }
    rec.flush();
}

/// The WARM rows, which measure only (private #150): `WARM_ROWS` at 1 and 8
/// voices, each voice's block rendered twice through `warm_twice`, the
/// second from a copy of the voice. Each line reads the first render's and
/// the second's cycles a sample a voice: the first with the voice's state
/// out of the D-cache and its code where the voices before left the
/// I-cache, the second with both just used. Then 1 OP at 1..8 voices with
/// the I-cache off, every instruction fetched from flash.
#[cfg(feature = "bench-algo")]
pub(super) fn warm_page(rig: &mut Rig<'_>, rec: &mut Recorder<'_>) {
    use core::sync::atomic::Ordering::Relaxed;
    let mut cells = [(0u32, 0u32); WARM_ROWS * 2];
    for (i, &(_, patch, low, step)) in WARM.iter().enumerate() {
        for (j, n) in [1, MAX_VOICES].into_iter().enumerate() {
            let setup = |s: &mut AudioShared| *s.parts[0].params = black_box(patch());
            WARM_FIRST.store(0, Relaxed);
            WARM_SECOND.store(0, Relaxed);
            chimera_engine::warm::set_hook(Some(warm_twice));
            let (_, _, spans, _) = rig.time(&setup, &|_, _| {}, n, low, step);
            chimera_engine::warm::set_hook(None);
            let samples = (WARM_BLOCKS + TIMED_BLOCKS) * BLOCK_SIZE as u32 * spans.max(1) as u32;
            cells[i * 2 + j] = (
                WARM_FIRST.load(Relaxed) / samples,
                WARM_SECOND.load(Relaxed) / samples,
            );
        }
    }
    // SAFETY: the bench runs alone, before interrupts are unmasked;
    // `main`'s SCB isn't in use until it returns, and this only turns the
    // I-cache off and back on around the row.
    let mut cp = unsafe { cortex_m::Peripherals::steal() };
    let mut cold = Counts::default();
    cp.SCB.disable_icache();
    for n in 0..=MAX_VOICES {
        let setup = |s: &mut AudioShared| *s.parts[0].params = black_box(algo(AlgoId::A1, 0b1, 0));
        cold.add(n, rig.time(&setup, &|_, _| {}, n, 36, 12));
    }
    cp.SCB.enable_icache();
    rec.clear();
    let mut line = FmtBuf::new();
    rec.heading("WARM");
    rec.line(
        Face::Label(theme::MID),
        "/VOICE 1ST 2ND, 1 V AND 8 V",
        (4, 30),
    );
    for (i, &(label, ..)) in WARM.iter().enumerate() {
        let ((a, b), (c, d)) = (cells[i * 2], cells[i * 2 + 1]);
        line.clear();
        let _ = write!(line, "{label} {a} {b}  {c} {d}");
        rec.line(Face::Value, line.as_str(), (4, 46 + i as i32 * 16));
    }
    voice_row(
        rec,
        &mut line,
        46 + WARM_ROWS as i32 * 16 + 8,
        "1 OP NO I$",
        &cold,
    );
    rec.flush();
}

/// Cycles of every voice's first render, and of its second, summed.
#[cfg(feature = "bench-algo")]
pub(super) static WARM_FIRST: core::sync::atomic::AtomicU32 = core::sync::atomic::AtomicU32::new(0);
#[cfg(feature = "bench-algo")]
pub(super) static WARM_SECOND: core::sync::atomic::AtomicU32 =
    core::sync::atomic::AtomicU32::new(0);

#[expect(
    clippy::unnecessary_safety_comment,
    reason = "the SAFETY text is the unsafe link_section's"
)]
// SAFETY: ".uninit" is NOLOAD, so this holds garbage at boot; sound
// because it is `MaybeUninit` and `warm_twice` writes it before any read.
// In AXI, out of D2 (full beside ALGO's kernel rows).
#[cfg(feature = "bench-algo")]
#[unsafe(link_section = ".uninit.bench_warm")]
pub(super) static mut WARM_SAVED: MaybeUninit<Voice> = MaybeUninit::uninit();

/// `warm::Hook`: `render` on `v` twice, the voice's bytes put back
/// between, each timed. Before the first, the voice and its copy are
/// cleaned and invalidated out of the D-cache (the copy read it in).
#[cfg(feature = "bench-algo")]
pub(super) fn warm_twice(v: &mut Voice, render: &mut dyn FnMut(&mut Voice)) {
    use core::sync::atomic::Ordering::Relaxed;
    let saved = (&raw mut WARM_SAVED).cast::<Voice>();
    // SAFETY: the hook is set only around the WARM rows, which render on
    // one thread before the audio starts, so `WARM_SAVED` has no other
    // user. The voice's bytes go back where they were taken, the same
    // object at the same address, with nothing dropped or moved between:
    // an ALGO voice owns no heap and shares no state its first render
    // changes.
    unsafe { core::ptr::copy_nonoverlapping(v, saved, 1) };
    // SAFETY: the bench runs alone, before interrupts are unmasked;
    // `main`'s SCB isn't in use until it returns, and this only cleans and
    // invalidates lines, writing them back first.
    let mut cp = unsafe { cortex_m::Peripherals::steal() };
    let bytes = size_of::<Voice>();
    cp.SCB
        .clean_invalidate_dcache_by_address(&raw const *v as usize, bytes);
    cp.SCB
        .clean_invalidate_dcache_by_address(saved as usize, bytes);
    let t = DWT::cycle_count();
    render(v);
    WARM_FIRST.fetch_add(DWT::cycle_count().wrapping_sub(t), Relaxed);
    // SAFETY: as above; `saved` holds the bytes just copied.
    unsafe { core::ptr::copy_nonoverlapping(saved, v, 1) };
    let t = DWT::cycle_count();
    render(v);
    WARM_SECOND.fetch_add(DWT::cycle_count().wrapping_sub(t), Relaxed);
}

/// The WARM page's patches, as `PATCHES` plays them.
#[cfg(feature = "bench-algo")]
pub(super) const WARM_ROWS: usize = 4;
#[cfg(feature = "bench-algo")]
#[unsafe(link_section = ".bank2.rodata.bench")]
pub(super) static WARM: [Row; WARM_ROWS] = [
    ("1 OP", || algo(AlgoId::A1, 0b1, 0), 36, 12),
    ("6 OP", || algo(AlgoId::A1, ALL, 0), 36, 12),
    ("CHAIN", || algo(AlgoId::A17, ALL, 0), 36, 12),
    ("A16+17", a16_a17, 36, 12),
];

/// Each of `rows` at 1..8 voices, notes `low` up by `step`.
pub(super) fn time_rows(
    rig: &mut Rig<'_>,
    rows: &[RoutingRow],
    counts: &mut [Counts],
    (low, step): (u8, u8),
) {
    for (row, &(_, part, each)) in counts.iter_mut().zip(rows) {
        for n in 0..=MAX_VOICES {
            let timed = rig.time(
                &|s| {
                    part(&mut s.parts[0]);
                    black_box(&s.parts[0]);
                },
                &|s, b| each(&mut s.parts[0], b),
                n,
                low,
                step,
            );
            row.add(n, timed);
        }
    }
}

/// The ROUTING screens, `ROUTING_PAGE` rows each.
#[cfg(feature = "bench-routing")]
pub(super) fn routing_pages(rig: &mut Rig<'_>, rec: &mut Recorder<'_>, clocks: Clocks) {
    let mut routing = [Counts::default(); ROUTING_ROWS];
    time_rows(rig, &ROUTING, &mut routing, (36, 12));
    let pages = ROUTING
        .chunks(ROUTING_PAGE)
        .zip(routing.chunks(ROUTING_PAGE));
    let total = ROUTING_ROWS.div_ceil(ROUTING_PAGE);
    for (page, (labels, counts)) in pages.enumerate() {
        let mut heading = FmtBuf::new();
        let _ = write!(heading, "ROUTING {}/{total}", page + 1);
        show_rows(rec, heading.as_str(), labels, counts);
        hold(clocks);
    }
    // The bus as the FX screen's MIX times it (every send at 0.5, the
    // effects at MIX 0 on it), and with no send: the mix and the output
    // stage alone (private #793).
    let (mix, dry) = (rig.time_bus(FX[0].1), rig.time_bus_dry());
    rec.clear();
    rec.heading("BUS");
    show_lines(
        rec,
        [format_args!("MIX {mix}"), format_args!("MIX DRY {dry}")].into_iter(),
    );
    // Each VA MODE by its note (ADR 0405), here for the report's room.
    let modes: [(&str, &[Row]); VA_MODE_LOWS.len()] = [
        ("VA MODE 48", &VA_MODE_48),
        ("VA MODE 72", &VA_MODE_72),
        ("VA MODE 96", &VA_MODE_96),
        ("VA MODE 108", &VA_MODE_108),
        ("VA MODE 116", &VA_MODE_116),
    ];
    for (heading, rows) in modes {
        hold(clocks);
        va_page(rig, rec, heading, rows);
    }
    hold(clocks);
}

/// The MEMORY screen: sizes, a rebuild, MODAL's note-ons, the project
/// CRC. Out of `run`, so its frame stays under the stack check's 8 KB.
#[cfg(feature = "bench-memory")]
#[inline(never)]
pub(super) fn memory_page(
    rig: &mut Rig<'_>,
    rec: &mut Recorder<'_>,
    clocks: Clocks,
    proj_crc: u32,
) {
    let rebuild = time_rebuild();
    // A4 after A4, the default Sound: the lines clear a loop each.
    let sym = |p: &mut PartAudio| modal(p, ResonatorMode::Sympathetic);
    let note_on = rig.time_note_on(MidiNote::A4, sym, (false, slots_free));
    // The lowest note after itself: every ring whole, the worst case.
    let lowest = MidiNote::new(0).unwrap_or(MidiNote::A4);
    let lowest = rig.time_note_on(lowest, short_sym, (false, slots_free));
    // G1, the longest line the passes walk: its first block at COLOR 0
    // less at the default's one pass, the six more COLOR 0 takes.
    let g1 = MidiNote::new(31).unwrap_or(MidiNote::A4);
    let dark = rig.time_note_on(g1, dark_pluck, (true, silent));
    let light = rig.time_note_on(g1, short_string, (true, silent));
    show_memory(rec, (rebuild, proj_crc), note_on, (lowest, dark, light));
    hold(clocks);
}

/// The STRESS screen and its runs' phases: NEW's Parts with every key
/// down, ORBIT playing with `orbit`. Out of `run`, so its frame stays
/// under the stack check's 8 KB.
#[cfg(feature = "bench-stress")]
#[inline(never)]
pub(super) fn stress_pages(rig: &mut Rig<'_>, rec: &mut Recorder<'_>, clocks: Clocks) {
    chimera_engine::probe::set_clock(DWT::cycle_count);
    let ((s1, sp1), (s2, sp2)) = (
        rig.stress(true, worst_reverb, &[], false, None),
        rig.stress(false, worst_reverb, &[], false, None),
    );
    // Loads published as the UI does, every frame: into Part 6, which
    // plays its six keys, then into Parts 1-5 at once (ORBIT's).
    let (l1, _) = rig.stress(true, worst_reverb, &[MAX_PARTS - 1], false, None);
    let (l5, _) = rig.stress(true, worst_reverb, &[0, 1, 2, 3, 4], false, None);
    // A knob turned on every Part every block, as moves (ADR 0116).
    let (mv, _) = rig.stress(true, worst_reverb, &[], true, None);
    let budget = BlockBudget::for_cpu(clocks.cpu_hz).budget_cycles();
    show_stress(rec, [s1, s2, l1, l5, mv], budget);
    hold(clocks);
    show_phases(rec, &[("ST1", sp1), ("ST2", sp2)]);
    hold(clocks);
    // The awake bill's wakes (ADR 0361), from the bus asleep, SIZE still and
    // every Part's keys held to the budget, struck one at a time before the
    // timed blocks so no row reads the strikes (ADR 0367): none, a live note whose Part's
    // reverb send opens with it, every send of Part 6 opened under the
    // chord; with `orbit`, ORBIT playing through all three and its refusals
    // counted.
    let mut run = |delay_up, at| {
        let after = if delay_up { REPEAT_AT } else { WAKE_AT };
        let wake = Wake {
            delay_up,
            after,
            at,
        };
        rig.stress(true, still_reverb, &[], false, Some(wake)).0
    };
    let (still, note, send) = (
        run(false, wake_none),
        run(false, wake_note),
        run(false, wake_send),
    );
    // REV SEND raised under a delay that sounds, GRAIN set at rest.
    let (rev_send, grain) = (run(true, wake_none), run(false, wake_grain));
    rec.clear();
    rec.heading("WAKE");
    let row = |r: &Stress| (r.worst, r.most, r.refused, r.billed);
    let ((a, av, ar, ab), (n, nv, nr, nb), (w, wv, wr, wb)) = (row(&still), row(&note), row(&send));
    let ((rv, rvv, rvr, rvb), (gn, gv, gr, gb)) = (row(&rev_send), row(&grain));
    show_lines(
        rec,
        [
            format_args!("STILL {a}/{budget} {av}V R{ar} B{ab}"),
            format_args!("WAKE NOTE {n}/{budget} {nv}V R{nr} B{nb}"),
            format_args!("WAKE SEND {w}/{budget} {wv}V R{wr} B{wb}"),
            format_args!("WAKE REVS {rv}/{budget} {rvv}V R{rvr} B{rvb}"),
            format_args!("WAKE GRAIN {gn}/{budget} {gv}V R{gr} B{gb}"),
            // The timed block each row's worst came in: a wake's is at or
            // past its own (`WAKE_AT`, REVS `REPEAT_AT`).
            format_args!(
                "AT {} {} {} {} {}",
                still.at, note.at, send.at, rev_send.at, grain.at
            ),
        ]
        .into_iter(),
    );
    hold(clocks);
}

/// The REVERB screen: each TYPE's worst block, and its STRESS and the
/// TYPE switch's against the budget. Out of `run`, so its frame stays
/// under the stack check's 8 KB.
#[cfg(feature = "bench-stress")]
#[inline(never)]
pub(super) fn reverb_pages(rig: &mut Rig<'_>, rec: &mut Recorder<'_>, clocks: Clocks) {
    chimera_engine::probe::set_clock(DWT::cycle_count);
    let mix = rig.time_bus(FX[0].1);
    let rev: [u32; REV_ROWS] = core::array::from_fn(|i| rig.time_bus(REV[i].1));
    let bus_v = rig.time_bus_with_voices(worst_bus);
    // Each TYPE's STRESS, keys before ORBIT starts, then after.
    let mut st = |rev| {
        [
            rig.stress(true, rev, &[], false, None).0.worst,
            rig.stress(false, rev, &[], false, None).0.worst,
        ]
    };
    let stress = (
        [
            st(worst_reverb),
            st(REV[2].1),
            st(REV[4].1),
            st(REV[5].1),
            st(REV[6].1),
        ],
        BlockBudget::for_cpu(clocks.cpu_hz).budget_cycles(),
    );
    let switch = rig.switch_max();
    show_reverb(rec, &rev, mix, bus_v, stress, switch);
    hold(clocks);
    // The awake bill's (ADR 0261's readings), six A16+17 voices rendered between the
    // blocks and every effect at its worst, steady: all asleep; each alone
    // awake (the delay without REV SEND); each alone asleep.
    let (o, h) = (SendLevel::OFF, SendLevel::new(0.5));
    let asleep = rig.time_bus_awake(worst_steady, [o, o, o]);
    let tail = [
        rig.time_bus_tail(tail::<0>),
        rig.time_bus_tail(tail::<38>),
        rig.time_bus_tail(tail::<122>),
    ];
    // The sets with the reverb asleep beside an effect fed, after a tail
    // at DAMP 0.95, the costliest TAIL row (ADR 0367).
    let beside = [
        rig.time_bus_tail(tail_beside::<122, 0b01>),
        rig.time_bus_tail(tail_beside::<122, 0b10>),
        rig.time_bus_tail(tail_beside::<122, 0b11>),
    ];
    let alone = [
        rig.time_bus_awake(worst_steady, [h, o, o]),
        rig.time_bus_awake(worst_dry_delay, [o, h, o]),
        rig.time_bus_awake(worst_bus, [o, o, h]),
    ];
    let without = [
        rig.time_bus_awake(worst_bus, [o, h, h]),
        rig.time_bus_awake(worst_bus, [h, o, h]),
        rig.time_bus_awake(worst_dry_delay, [h, h, o]),
    ];
    rec.clear();
    rec.heading("BUS AWAKE");
    let [ac, ad, ar] = alone;
    let [wc, wd, wr] = without;
    show_lines(
        rec,
        [
            format_args!("BUS ASLEEP {asleep}"),
            format_args!("TAIL D0 {} D38 {} D122 {}", tail[0], tail[1], tail[2]),
            format_args!("TAIL CHO {} DLY {} CD {}", beside[0], beside[1], beside[2]),
            format_args!("AWAKE CHO {ac} DLY {ad} REV {ar}"),
            format_args!("ASLEEP CHO {wc} DLY {wd} REV {wr}"),
        ]
        .into_iter(),
    );
    hold(clocks);
}

/// The ORBIT screen and its block's phases. Out of `run`, so its frame
/// stays under the stack check's 8 KB.
#[cfg(feature = "bench-orbit")]
#[inline(never)]
pub(super) fn orbit_pages(rig: &mut Rig<'_>, rec: &mut Recorder<'_>, clocks: Clocks) {
    chimera_engine::probe::set_clock(DWT::cycle_count);
    let ((mean, worst), [ow, ow1, omean]) = rig.time_orbit();
    rec.clear();
    rec.heading("ORBIT");
    let mut line = FmtBuf::new();
    // A block's ORBIT, mean and worst (a step on every ring, MUTATE at
    // the loop), against `SampleBudget`'s cycles per block.
    let _ = write!(line, "ORBIT {mean}/{worst} CYC/BLK");
    rec.line(Face::Value, line.as_str(), (4, 46));
    rec.flush();
    hold(clocks);
    show_phases(rec, &[("WORST", ow), ("WORST>0", ow1), ("MEAN", omean)]);
    hold(clocks);
}

/// Cycles per `project_crc` over `project` with every slot filled, the
/// test fixture `full()`'s shape: its free slots take copies (as `full()`
/// fills them) and are cleared after, so its content and status are as
/// before. A slot a Part names is left as it is.
#[inline(never)]
pub(super) fn time_project_crc(project: &mut Project) -> u32 {
    let mut filled = 0u128;
    for s in SlotId::ALL {
        if project.pool().get(s).is_some() || !project.users(s).is_empty() {
            continue;
        }
        let i = s.index();
        let sound = match i % 3 {
            0 => None,
            _ => factory_sound(i % FACTORY_LEN),
        };
        let sound = sound.unwrap_or_else(|| Sound::init(EngineType::Modal));
        project
            .pool_store(s, &sound)
            .expect("NEW and sparse copies fit the arena");
        filled |= 1 << i;
    }
    let mut cycles = 0u32;
    for _ in 0..ROUNDS {
        let start = DWT::cycle_count();
        black_box(project_crc(black_box(&*project)));
        cycles = cycles.wrapping_add(DWT::cycle_count().wrapping_sub(start));
    }
    for s in SlotId::ALL {
        if filled & 1 << s.index() != 0 {
            project
                .pool_clear(s)
                .expect("no users: checked when filled");
        }
    }
    cycles / ROUNDS
}

/// Cycles per `rebuild` into Sympathetic from Algo: the lend and the main
/// string, no set. Each is undone by an untimed rebuild into Algo, which
/// gives the lease back.
#[inline(never)]
pub(super) fn time_rebuild() -> u32 {
    // SAFETY: as in `run`: the bench is the only user of its statics, and
    // these references end when this returns.
    let (slot, pool) = unsafe { (&mut *addr_of_mut!(SLOT), &mut *addr_of_mut!(SYM)) };
    let slot = EngineSlot::init_in_place(slot, SlotKind::Algo);
    let voice = chimera_engine::voice_alloc::VoiceIdx::ALL[0];
    let sym = black_box(SlotKind::Modal(ResonatorMode::Sympathetic));
    let mut cycles = 0u32;
    for _ in 0..ROUNDS {
        slot.rebuild(SlotKind::Algo, pool, voice);
        // Promised, as the `Instrument` places a note: it lends that slot.
        pool.place(voice);
        let start = DWT::cycle_count();
        slot.rebuild(sym, pool, voice);
        cycles = cycles.wrapping_add(DWT::cycle_count().wrapping_sub(start));
        black_box(&*slot);
        // The pool is free each round: a bare build would time no lend.
        assert!(slot.rings());
    }
    slot.rebuild(SlotKind::Algo, pool, voice);
    cycles / ROUNDS
}
