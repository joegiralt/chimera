// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;
use chimera_hal::SAMPLE_RATE;

// ── Tests ──────────────────────────────────────────────────────────────

/// The sweep reads the registry: every block with audio, and every one of
/// its parameters, is in it; `NOT_AUDIO`'s are left out.
#[test]
fn the_sweep_covers_the_registry() {
    let all = registry(false);
    for b in BlockRef::ALL {
        let n = all.iter().filter(|p| p.block == b).count();
        if NOT_AUDIO.contains(&b) {
            assert_eq!(n, 0, "{b:?}");
        } else {
            // Patching specs (the filter's jacks) are not sound.
            let sound = b.specs().iter().filter(|s| !s.patching).count();
            assert_eq!(n, sound, "{b:?}");
        }
    }
    let quick: Vec<_> = cases(true).iter().map(|c| c.param.name()).collect();
    for p in registry(true) {
        assert!(quick.contains(&p.name()), "{} unswept", p.name());
    }
    // `Bench::set` reaches the value the Sound or Performance holds.
    for p in registry(false) {
        let (patch, wet) = patches(&p, false)[0];
        let c = Case {
            param: p,
            patch,
            mv: Move::Static(p.spec.max),
            wet,
        };
        let mut b = c.bench();
        b.set(&p, p.spec.max);
        assert_eq!(b.get(&p), p.spec.quantize(p.spec.max), "{}", p.name());
    }
}

#[test]
fn sweep_fast() {
    let s = sweep(true, FAST);
    let v = &s.verdict;
    println!(
        "{} parameters, {} cases in {:.1?}; {} known-defect findings",
        registry(true).len(),
        s.cases.len(),
        s.took,
        v.known.values().map(Vec::len).sum::<usize>()
    );
    let msg = summary(&s.cases, &v.findings);
    assert!(
        v.findings.is_empty(),
        "{} findings:\n{msg}",
        v.findings.len()
    );
}

#[test]
#[ignore = "thorough: every instance at five points on every Sound (~2 min debug); cargo test -- --ignored"]
fn sweep_thorough() {
    let s = sweep(false, THOROUGH);
    let v = &s.verdict;
    println!(
        "{} parameters, {} cases in {:.1?}; {} known-defect findings",
        registry(false).len(),
        s.cases.len(),
        s.took,
        v.known.values().map(Vec::len).sum::<usize>()
    );
    if let Ok(path) = std::env::var("PARAM_SWEEP_REPORT") {
        std::fs::write(&path, report(&s)).expect("the report");
        println!("report: {path}");
    }
    let msg = summary(&s.cases, &v.findings);
    assert!(
        v.findings.is_empty(),
        "{} findings:\n{msg}",
        v.findings.len()
    );
}

/// The BEAT_HOLD re-judge cannot excuse a real offset that follows a
/// decaying signal (a pluck's rectified tail), yet clears VA INIT's RING beat.
#[test]
fn beat_hold_does_not_dilute_a_decaying_offset() {
    let ring = find(BlockRef::Va, chimera_core::dsp::va::VaParams::MODE);
    let judged = |patch, p: Param, v, rectify: f32| {
        let c = Case {
            param: p,
            patch,
            mv: Move::Static(v),
            wet: false,
        };
        let bench = || {
            let mut b = c.bench();
            b.rectify = rectify;
            b
        };
        let short = play(&mut bench(), Some(&p), c.mv, THOROUGH);
        let long = play(&mut bench(), Some(&p), c.mv, BEAT_HOLD);
        println!(
            "{}: short {:.4} long {:.4} steady {:.2} -> {:.4}",
            c.label(),
            short.dc[0],
            long.dc[0],
            long.steady[0],
            beat_checked(&short, &long)[0]
        );
        let dc = beat_checked(&short, &long)[0];
        (short, long, dc)
    };
    let pluck = Patch::ModalInit(ResonatorMode::String);
    let damp = find(BlockRef::Modal, ModalParams::DAMP);
    let (short, long, dc) = judged(pluck, damp, 0.8, 0.2);
    assert!(short.dc[0] > DC_MAX, "the fault reads on the short window");
    assert!(long.dc[0] < DC_MAX, "the long window alone would excuse it");
    assert!(dc > DC_MAX, "the guard keeps the short reading: {dc}");
    let (_, long, dc) = judged(Patch::VaInit, ring, 2.0, 0.0);
    assert!(
        long.steady[0] <= STEADY_MAX && dc < DC_MAX,
        "VA RING beat clears: {dc}"
    );
}

/// OUT moves Part 1's dry signal to its pair whole, and only there; the
/// FX return stays on pair 1. Summed, the pairs are what OUT = P1 plays.
#[test]
fn out_moves_the_part_to_its_pair() {
    let out = find(BlockRef::Part, PartParams::OUTPUT);
    for wet in [false, true] {
        let tape = |pair: f32| {
            let c = Case {
                param: out,
                patch: Patch::AlgoInit,
                mv: Move::Static(pair),
                wet,
            };
            let mut b = c.bench();
            // Sends low enough that the return stays under the limiter's
            // knee (ADR 0109): its gain is linked across pairs, so where it
            // bent, a layout would move it.
            b.perf
                .edit(chimera_core::project::PartId::ALL[0])
                .sound
                .params
                .out
                .sends = [SendLevel::new(0.03); 3];
            b.set(&out, pair);
            let mut t = Tape::default();
            for blk in 0..400 {
                if blk == 0 {
                    b.note(MidiNote::new(60).unwrap(), Some(Velocity::DEFAULT));
                }
                if blk == 200 {
                    b.note(MidiNote::new(60).unwrap(), None);
                }
                b.render(&mut t);
            }
            t
        };
        let home = tape(0.0);
        for k in 1..DAC_PAIRS {
            let moved = tape(k as f32);
            let silent = |p: usize| moved.out[p].iter().all(|&x| x == 0.0);
            assert!(silent(3 - k), "wet {wet}: P{} silent", 4 - k);
            assert!(!silent(k), "wet {wet}: the Part on P{}", k + 1);
            if wet {
                for (i, &x) in home.out[0].iter().enumerate() {
                    let sum = moved.out[0][i] + moved.out[k][i];
                    assert!(
                        (sum - x).abs() < 1e-6,
                        "wet: P1 + P{} is OUT P1's, at {i}",
                        k + 1
                    );
                }
            } else {
                assert!(silent(0), "dry: P1 empty once OUT moves");
                assert_eq!(
                    moved.out[k],
                    home.out[0],
                    "dry: P{} plays what P1 did",
                    k + 1
                );
            }
        }
    }
}

/// Every INIT and patch: finite and under the ceiling on every pair.
#[test]
fn levels_are_safe() {
    for p in level_patches() {
        for notes in [&[60u8][..], &CHORD[..], &WIDE_8[..]] {
            let l = level(p, notes, 127, 300);
            for peak in l.peak {
                assert!(peak.is_finite() && within_ceiling(peak), "{}", p.name());
            }
            assert!(l.rms[0] > SILENT_RMS, "{} sounds", p.name());
        }
    }
}

/// The formant fixture at C3 (Ruling 11): heard, safe, and at the level
/// recorded when FRMT first sounded (Task 10), ±1.5 dB.
#[test]
fn formant_fixture_level() {
    let l = level(Patch::Formant, &[48], 100, BPS);
    println!("FORMANT: {:.2} LUFS", l.lufs);
    assert!(l.peak.iter().all(|&p| within_ceiling(p)) && l.rms[0] > SILENT_RMS);
    assert!(
        (l.lufs - FORMANT_LUFS).abs() <= 1.5,
        "FORMANT at {:.2} LUFS, recorded {FORMANT_LUFS}",
        l.lufs
    );
}

/// The formant fixture's level at C3, LUFS, as Task 10 measured it.
const FORMANT_LUFS: f32 = -22.16;

/// ADR 0109's reference: ADR 0063's factory median (−22 LUFS) plus the
/// master gain's +10.97 dB. ALGO INIT's C4 at velocity 100 on P1, LUFS.
const REFERENCE_LUFS: f32 = -11.0;

/// ADR 0063 at ADR 0109's gain: VA INIT, one C4 at velocity 100 on P1, LEVEL 45/128, within ±1 dB of
/// REFERENCE_LUFS (−11.0), over 4 whole beats of the +6-cent pair (C4: 0.906 Hz, 4.415 s).
#[test]
fn va_init_matches_the_loudness_reference() {
    let one = level(Patch::VaInit, &[60], 100, BPS * 4415 / 1000);
    let d = one.lufs + one.limited_db - REFERENCE_LUFS;
    println!("VA INIT: {d:+.2} dB ({:.2} LUFS)", one.lufs);
    assert!(d.abs() <= 1.0, "VA INIT {d:+.2} dB off the reference");
}

/// ADR 0063, at ADR 0109's gain: ALGO INIT sits at the reference, ±0.1 dB, and BANK, BOWED and
/// SYMP INIT, one C4 at velocity 100, within ±1 dB of it. STRING is set by
/// its peak: its eight-note chord at velocity 127 takes at most
/// `MAX_STRING_GR_DB` of gain reduction. The limiter is a safety ceiling
/// (ADR 0050, its knee ADR 0109's): no INIT's chord at velocity 127 loses
/// more than `MAX_CHORD_LIMITED_DB` of its loudness to it.
#[test]
fn modal_models_match_the_loudness_reference() {
    let algo = level(Patch::AlgoInit, &[60], 100, BPS).lufs;
    assert!(
        (algo - REFERENCE_LUFS).abs() <= 0.1,
        "ALGO INIT at {algo:.2} LUFS, not the reference's {REFERENCE_LUFS}"
    );
    let mut bad = Vec::new();
    for m in MODELS {
        let p = Patch::ModalInit(m);
        let one = level(p, &[60], 100, BPS);
        // Open: what the loudness would be unlimited, the gain's own.
        let d = one.lufs + one.limited_db - REFERENCE_LUFS;
        println!("{}: {d:+.2} dB", p.name());
        for chord in [&CHORD[..], &WIDE_5[..], &WIDE_8[..]] {
            let l = level(p, chord, 127, BPS);
            println!(
                "  {}-note chord at 127: gain reduction {:.1} dB at most, {:.2} dB of its \
                 loudness",
                chord.len(),
                l.gr_db,
                l.limited_db
            );
            let ceiling = if m == ResonatorMode::Modal {
                BANK_CHORD_LIMITED_DB
            } else {
                MAX_CHORD_LIMITED_DB
            };
            if chord.len() != 5 && l.limited_db > ceiling {
                bad.push(format!(
                    "{}: the limiter took {:.2} dB of the {}-note chord at 127",
                    p.name(),
                    l.limited_db,
                    chord.len()
                ));
            }
            if m == ResonatorMode::String && chord.len() == 8 && l.gr_db > MAX_STRING_GR_DB {
                bad.push(format!(
                    "{}: the 8-note chord at 127 takes {:.2} dB of gain reduction",
                    p.name(),
                    l.gr_db
                ));
            }
        }
        if m != ResonatorMode::String && d.abs() > 1.0 {
            bad.push(format!("{}: {d:+.2} dB off the reference", p.name()));
        }
    }
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

/// CHOIR, TALK BASS, BREATH and VOX (factory 8–11): one C4 at velocity 100
/// on P1 within ±0.5 dB of its measured LUFS; their chord at velocity 127
/// under the ceiling, losing at most `MAX_CHORD_LIMITED_DB` to the limiter.
#[test]
fn formant_sounds_meet_the_loudness_reference() {
    // Ruling 9, resolved (2026-10-13): the demos may ship ~4 dB under
    // REFERENCE_LUFS at VOL max (CHOIR −3.0, BREATH −3.3 dB).
    const MEASURED: [f32; 4] = [-14.00, -10.90, -14.26, -11.70];
    for (i, want) in (8..12u8).zip(MEASURED) {
        let l = level(Patch::Factory(i), &[60], 100, BPS);
        println!(
            "F{i}: {:.2} LUFS ({:+.2} vs reference)",
            l.lufs,
            l.lufs - REFERENCE_LUFS
        );
        assert!((l.lufs - want).abs() <= 0.5, "F{i}: {:.2} LUFS", l.lufs);
        let c = level(Patch::Factory(i), &CHORD, 127, BPS);
        println!("  chord at 127: {:.2} dB limited", c.limited_db);
        assert!(
            c.limited_db <= MAX_CHORD_LIMITED_DB && c.peak.iter().all(|&p| within_ceiling(p)),
            "F{i}: chord limited {:.2} dB",
            c.limited_db
        );
    }
}

/// STRING's peak rule: its eight-note chord at velocity 127 takes at most
/// this much gain reduction, dB.
const MAX_STRING_GR_DB: f32 = 15.0;

/// ALGO INIT's operators release at RR 5 (ADR 0049's note): a C4 let go
/// after 0.5 s falls 60 dB in about 1.1 s, 0.8 to 1.5 s.
#[test]
fn algo_init_releases_in_about_a_second() {
    let mut b = Bench::new(Patch::AlgoInit, PartParams::default(), FxParams::OFF);
    let mut t = Tape::default();
    b.note(MidiNote::new(60).unwrap(), Some(Velocity::DEFAULT));
    for blk in 0..2 * BPS {
        if blk == BPS / 2 {
            b.note(MidiNote::new(60).unwrap(), None);
        }
        b.render(&mut t);
    }
    let at = |s: f32| {
        let blk = BPS / 2 + (s * BPS as f32) as usize;
        db(t.rms(0, blk, blk + BPS / 20))
    };
    let t60 = 60.0 * 0.3 / (at(0.1) - at(0.4));
    assert!((0.8..=1.5).contains(&t60), "release T60 {t60:.2} s");
}

/// Wider v127 voicings beside `CHORD`: a five-note open chord, reported,
/// and eight notes over three octaves, gated.
const WIDE_5: [u8; 5] = [36, 48, 55, 60, 64];
const WIDE_8: [u8; 8] = [36, 43, 48, 52, 55, 60, 64, 72];

/// The loudness the limiter may take from an INIT's chord at velocity 127,
/// dB: a safety ceiling may duck a strike, not hold the note down.
const MAX_CHORD_LIMITED_DB: f32 = 7.0;

/// The bank's, since it bills its 0.4 reading (ADR 0343): six voices of its
/// eight-note chord sound where three did, and the limiter takes 8.0 dB of
/// it, the "limiter rule" ADR 0218 left to the owner (12-voices plan,
/// phase 2). Every voice sounds as before; more of them sound.
const BANK_CHORD_LIMITED_DB: f32 = 8.0;

const MODELS: [ResonatorMode; 4] = [
    ResonatorMode::String,
    ResonatorMode::Modal,
    ResonatorMode::Bowed,
    ResonatorMode::Sympathetic,
];

// ── The report ─────────────────────────────────────────────────────────

fn level_patches() -> Vec<Patch> {
    let mut v = SOUNDS.to_vec();
    v.extend((0..8).map(Patch::Factory));
    v
}

fn dbs(x: f32) -> String {
    if x <= 0.0 {
        "−∞".into()
    } else {
        format!("{:.1}", db(x))
    }
}

fn median(mut v: Vec<f32>) -> f32 {
    v.sort_by(f32::total_cmp);
    let n = v.len();
    if n % 2 == 1 {
        v[n / 2]
    } else {
        0.5 * (v[n / 2 - 1] + v[n / 2])
    }
}

/// The question asked: Modal against Algo at INIT.
fn modal_loudness(s: &mut String) {
    let pats = [
        Patch::AlgoInit,
        Patch::ModalInit(ResonatorMode::String),
        Patch::ModalInit(ResonatorMode::Modal),
        Patch::ModalInit(ResonatorMode::Sympathetic),
        Patch::ModalInit(ResonatorMode::Bowed),
    ];
    let conds: [(&str, &[u8]); 3] = [("C3", &[48]), ("C4", &[60]), ("chord", &CHORD)];
    let _ = writeln!(
        s,
        "Held 1 s, measured on P1 after the output stage (trim 1/√8, ceiling −1 dBFS); LUFS is \
         ungated BS.1770 (K-weighted) over the hold. Δ is LUFS against ALGO INIT at the same \
         notes and velocity. Bus RMS is Part 1's voices summed, before pan, Part LEVEL and the \
         trim.\n"
    );
    let _ = writeln!(
        s,
        "| Sound | vel | notes | peak dBFS | RMS dBFS | LUFS | Δ vs ALGO dB | bus RMS dBFS |"
    );
    let _ = writeln!(s, "|---|---|---|---|---|---|---|---|");
    let mut algo = BTreeMap::new();
    let mut offs: BTreeMap<String, Vec<f32>> = BTreeMap::new();
    for p in pats {
        for vel in [64u8, 127] {
            for (name, notes) in conds {
                let l = level(p, notes, vel, BPS);
                if p == Patch::AlgoInit {
                    algo.insert((vel, name), l.lufs);
                }
                let d = l.lufs - algo[&(vel, name)];
                if p != Patch::AlgoInit {
                    offs.entry(p.name()).or_default().push(d);
                }
                let _ = writeln!(
                    s,
                    "| {} | {vel} | {name} | {} | {} | {:.1} | {d:+.1} | {} |",
                    p.name(),
                    dbs(l.peak[0]),
                    dbs(l.rms[0]),
                    l.lufs,
                    dbs(l.bus_rms)
                );
            }
        }
    }
    let _ = writeln!(
        s,
        "\n| Model | mean Δ vs ALGO INIT dB | range dB |\n|---|---|---|"
    );
    for (m, v) in offs {
        let mean = v.iter().sum::<f32>() / v.len() as f32;
        let (lo, hi) = v
            .iter()
            .fold((f32::MAX, f32::MIN), |(a, b), &x| (a.min(x), b.max(x)));
        let _ = writeln!(s, "| {m} | {mean:+.1} | {lo:+.1} … {hi:+.1} |");
    }
}

/// Every INIT and patch: RMS and peak per pair, LUFS on P1, flagged
/// ±6 dB from the median.
fn levels(s: &mut String) {
    let rows: Vec<(Patch, Level, Level)> = level_patches()
        .into_iter()
        .map(|p| (p, level(p, &[60], 100, BPS), level(p, &CHORD, 100, BPS)))
        .collect();
    let med = median(rows.iter().map(|r| r.1.lufs).collect());
    let _ = writeln!(
        s,
        "C4 and the chord (C3 E3 G3 C4) at velocity 100, held 1 s, OUT P1, FX off. Median \
         single-note loudness {med:.1} LUFS; a flag marks ±6 dB from it. P2 and P3 carry \
         nothing with OUT on P1 (−∞ is exact silence).\n"
    );
    let _ = writeln!(
        s,
        "| Sound | P1 RMS | P1 peak | P2 RMS | P3 RMS | LUFS | vs median | chord P1 RMS | chord peak | chord LUFS | flag |"
    );
    let _ = writeln!(s, "|---|---|---|---|---|---|---|---|---|---|---|");
    for (p, one, ch) in rows {
        let d = one.lufs - med;
        let flag = match d {
            d if d > 6.0 => "HOT",
            d if d < -6.0 => "QUIET",
            _ => "",
        };
        let _ = writeln!(
            s,
            "| {} | {} | {} | {} | {} | {:.1} | {d:+.1} | {} | {} | {:.1} | {flag} |",
            p.name(),
            dbs(one.rms[0]),
            dbs(one.peak[0]),
            dbs(one.rms[1]),
            dbs(one.rms[2]),
            one.lufs,
            dbs(ch.rms[0]),
            dbs(ch.peak[0]),
            ch.lufs,
        );
    }
}

fn report(sw: &Sweep) -> String {
    let (cases, runs, v) = (&sw.cases, &sw.runs, &sw.verdict);
    let mut s = String::new();
    let _ = writeln!(s, "## Modal against Algo at INIT\n");
    modal_loudness(&mut s);
    let _ = writeln!(s, "\n## Levels\n");
    levels(&mut s);

    let _ = writeln!(s, "\n## Sweep\n");
    let statics = cases
        .iter()
        .filter(|c| matches!(c.mv, Move::Static(_)))
        .count();
    let _ = writeln!(
        s,
        "{} parameters (every block instance in `BlockRef::ALL` but Theme), {} cases ({statics} \
         static, {} jumps) in {:.1?}, timing {:?}. Unexpected findings: {}. Known-defect \
         findings: {}. Long tails (still decaying at the bound): {}.\n",
        registry(false).len(),
        cases.len(),
        cases.len() - statics,
        sw.took,
        THOROUGH,
        v.findings.len(),
        v.known.values().map(Vec::len).sum::<usize>(),
        v.long_tails,
    );
    let _ = writeln!(
        s,
        "### Known defects\n\n| Defect | cases | example |\n|---|---|---|"
    );
    for (d, f) in &v.known {
        let c = &cases[f[0].case];
        let _ = writeln!(
            s,
            "| {} | {} | {}: {} |",
            d.what(),
            f.len(),
            c.label(),
            f[0].what
        );
    }
    if !v.findings.is_empty() {
        let _ = writeln!(
            s,
            "\n### Unexpected\n\n```\n{}```",
            summary(cases, &v.findings)
        );
    }
    let _ = writeln!(
        s,
        "\n### Allowed, and why\n\n| check | reason | cases |\n|---|---|---|"
    );
    for ((k, why), n) in &v.allowed {
        let _ = writeln!(s, "| {k:?} | {why} | {n} |");
    }

    let _ = writeln!(s, "\n### Routing moves (Part 1 off P1)\n");
    let _ = writeln!(s, "Chord held RMS per pair, dBFS.\n");
    let _ = writeln!(s, "| case | P1 | P2 | P3 |\n|---|---|---|---|");
    for (c, r) in cases.iter().zip(runs) {
        if c.is(BlockRef::Part, PartParams::OUTPUT) && c.any(|v| v != 0.0) {
            let [a, b, d] = r.held[1];
            let _ = writeln!(
                s,
                "| {} | {} | {} | {} |",
                c.label(),
                dbs(a),
                dbs(b),
                dbs(d)
            );
        }
    }

    let _ = writeln!(s, "\n### CPU\n");
    let budget = runs.iter().map(|r| r.budget).max().unwrap_or(0);
    let over = runs.iter().filter(|r| r.over_blocks > 0).count();
    let short = runs
        .iter()
        .filter(|r| (r.most_busy as usize) < CHORD.len())
        .count();
    let _ = writeln!(
        s,
        "Budget {budget} cycles/sample (rev V, 75 %), {} of it reserved for the FX bus. Cases \
         billed over the budget without shedding: {over}. Cases whose chord got fewer than {} \
         voices: {short}.\n",
        FxBus::COST.0,
        CHORD.len()
    );
    let mut by: BTreeMap<String, (usize, usize)> = BTreeMap::new();
    for (c, r) in cases.iter().zip(runs) {
        let e = by.entry(c.patch.name()).or_default();
        e.1 += 1;
        if (r.most_busy as usize) < CHORD.len() {
            e.0 += 1;
        }
    }
    let _ = writeln!(
        s,
        "| Sound | cases with a short chord | cases |\n|---|---|---|"
    );
    for (p, (n, of)) in by {
        let _ = writeln!(s, "| {p} | {n} | {of} |");
    }
    let _ = writeln!(s);
    let mut top: Vec<(&Case, &Run)> = cases.iter().zip(runs).collect();
    top.sort_by_key(|(_, r)| std::cmp::Reverse(r.voice_cost));
    let _ = writeln!(
        s,
        "| costliest settings | voice cost | max bill | most voices |\n|---|---|---|---|"
    );
    let mut seen = Vec::new();
    for (c, r) in top {
        let key = (c.param.name(), c.patch.name());
        if seen.contains(&key) {
            continue;
        }
        seen.push(key);
        let _ = writeln!(
            s,
            "| {} | {} | {} | {} |",
            c.label(),
            r.voice_cost,
            r.bill_max,
            r.most_busy
        );
        if seen.len() == 12 {
            break;
        }
    }
    s
}

/// UAT (2026-09-30): BANK was harsh high up. BANK INIT's C5 at
/// v100 on P1, 50 ms to 1 s: the energy over 8 kHz at least 50 dB under
/// its fundamental's band (a half-octave round f0).
#[test]
fn a_high_bank_note_is_not_harsh() {
    let bank = Patch::ModalInit(ResonatorMode::Modal);
    let x = p1_left(bank, &[72], 100, BPS);
    let p = power(&x[2400..48_000], 8192);
    let hz = |k: usize| k as f64 * SAMPLE_RATE as f64 / 8192.0;
    let f0 = 523.25;
    let band = |lo: f64, hi: f64| -> f64 {
        p.iter()
            .enumerate()
            .filter(|&(k, _)| hz(k) >= lo && hz(k) < hi)
            .map(|(_, v)| v)
            .sum()
    };
    let (hf, fund) = (
        band(8000.0, SAMPLE_RATE as f64 / 2.0),
        band(f0 / 2f64.sqrt(), f0 * 2f64.sqrt()),
    );
    let db = 10.0 * (hf / fund).log10();
    assert!(db <= -50.0, "over 8 kHz: {db:.1} dB re the fundamental");
}

/// BANK INIT's loudness from C2 to C6 at v100 spans at most 6 dB: the
/// strike's level follows the pitch, as the modes' gain rises with it.
#[test]
fn bank_loudness_is_even_across_the_keyboard() {
    let bank = Patch::ModalInit(ResonatorMode::Modal);
    let l: Vec<f32> = [36u8, 48, 60, 72, 84]
        .iter()
        .map(|&n| level(bank, &[n], 100, BPS).lufs)
        .collect();
    let spread =
        l.iter().fold(f32::MIN, |m, &x| m.max(x)) - l.iter().fold(f32::MAX, |m, &x| m.min(x));
    assert!(spread <= 6.0, "C2 to C6: {l:?} LUFS, {spread:.1} dB apart");
}
