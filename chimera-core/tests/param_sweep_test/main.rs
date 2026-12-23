// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! Every user-facing parameter, from the registry, swept on the desktop's
//! real mix path (`Instrument`, `FxBus`, `DacBlocks`) and measured on each
//! DAC pair apart: finite, under the ceiling, no DC, no clicks the
//! parameter doesn't cause, every voice freed, not silent unless the
//! parameter silences it, and never billed over the CPU budget unshed.
//!
//! `sweep_fast` runs on every `cargo test`: each parameter once (the first
//! operator, ENV and LFO), at its ends and one jump each way. `sweep_thorough`
//! (`cargo test -- --ignored`) sweeps every instance at five points and every
//! choice, on every Sound it applies to, and writes the report to
//! `$PARAM_SWEEP_REPORT` when it is set. What a parameter may legitimately
//! do (fall silent, click, ring on, carry DC) is listed below with the
//! reason; a known defect is named, kept out of the sweeps' verdict, and
//! pinned by an ignored test of its own.

#[path = "../common/mod.rs"]
mod common;

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

use chimera_core::addr::{BlockRef, Op};
use chimera_core::block::ParamId;
use chimera_core::dsp::SendLevel;
use chimera_core::dsp::algo::params::AlgoOpParams;
use chimera_core::dsp::chorus::ChorusParams;
use chimera_core::dsp::comp::CompParams;
use chimera_core::dsp::delay::DelayParams;
use chimera_core::dsp::fx_bus::{FxBus, FxParams};
use chimera_core::dsp::modal::{ModalEngine, ModalParams, ResonatorMode};
use chimera_core::dsp::reverb::ReverbParams;
use chimera_core::dsp::tape_engine::TapeMachine;
use chimera_core::dsp::voice_fx::params::{FxType, VoiceFxParams};
use chimera_core::hw::DAC_PAIRS;
use chimera_core::params::{FilterParams, OutParams, PitchParams};
use chimera_core::part::{DacPair, PartParams};
use chimera_core::{MidiNote, Velocity};
use common::sweep::*;

mod defects;
mod sweeps;
mod tape;
mod verdicts;

// ── Cases ──────────────────────────────────────────────────────────────

#[derive(Clone, Copy, Debug)]
struct Case {
    param: Param,
    patch: Patch,
    mv: Move,
    /// FX on and every send at 0.5 (the FX and mix parameters' baseline).
    wet: bool,
}

impl Case {
    fn label(&self) -> String {
        let v = match self.mv {
            Move::Static(v) => format!("{v}"),
            Move::Jump { from, to } => format!("{from}→{to}"),
        };
        let wet = if self.wet { " (wet)" } else { "" };
        format!("{} = {v} on {}{wet}", self.param.name(), self.patch.name())
    }

    fn bench(&self) -> Bench {
        let fx = if self.wet { fx_on() } else { FxParams::OFF };
        let mut b = Bench::new(self.patch, PartParams::default(), fx);
        if self.wet {
            // After the patch: it is the Sound that carries the sends.
            b.edit_sound(|s| s.params.out.sends = [SendLevel::new(0.5); 3]);
        }
        b
    }

    fn values(&self) -> Vec<f32> {
        match self.mv {
            Move::Static(v) => vec![v],
            Move::Jump { from, to } => vec![from, to],
        }
    }

    fn any(&self, f: impl Fn(f32) -> bool) -> bool {
        self.values().into_iter().any(f)
    }

    fn is(&self, block: BlockRef, id: ParamId) -> bool {
        self.param.is(block, id)
    }

    fn is_op(&self, id: ParamId) -> bool {
        matches!(self.param.block, BlockRef::AlgoOp(_)) && self.param.spec.id == id
    }

    fn modal(&self, id: ParamId) -> bool {
        self.is(BlockRef::Modal, id)
    }

    /// A Modal model: every one rings on after note-off.
    fn rings_on(&self) -> bool {
        self.patch.mode().is_some()
    }
}

const SOUNDS: [Patch; 7] = [
    Patch::AlgoInit,
    Patch::ModalInit(ResonatorMode::String),
    Patch::ModalInit(ResonatorMode::Modal),
    Patch::ModalInit(ResonatorMode::Bowed),
    Patch::ModalInit(ResonatorMode::Sympathetic),
    Patch::BusyAlgo,
    Patch::BusyModal,
];

/// The Sounds `p` is swept on. Quick: the busy patches (every modulator
/// routed, so ENV and LFO are heard), each Modal model its parameter
/// belongs to, and ALGO INIT for the FX and mix, wet.
fn patches(p: &Param, quick: bool) -> Vec<(Patch, bool)> {
    if p.performance() {
        let v = if quick {
            vec![Patch::AlgoInit]
        } else {
            vec![
                Patch::AlgoInit,
                Patch::ModalInit(ResonatorMode::String),
                Patch::BusyAlgo,
            ]
        };
        return v.into_iter().map(|s| (s, true)).collect();
    }
    let v: Vec<Patch> = match (p.block, quick) {
        (BlockRef::Va, _) => vec![Patch::VaInit],
        (BlockRef::TapeEngine, _) => vec![Patch::TapeInit],
        (BlockRef::PrismTone(_) | BlockRef::PrismMod(_), _) => vec![Patch::PrismTones],
        (BlockRef::Modal, true) => SOUNDS
            .into_iter()
            .filter(|s| matches!(s, Patch::ModalInit(_)) || *s == Patch::BusyModal)
            .collect(),
        (BlockRef::Algo | BlockRef::AlgoOp(_), true) => vec![Patch::BusyAlgo, Patch::Formant],
        (BlockRef::Algo | BlockRef::AlgoOp(_), false) => {
            SOUNDS.into_iter().chain([Patch::Formant]).collect()
        }
        (_, true) => vec![Patch::BusyAlgo, Patch::BusyModal],
        (_, false) => SOUNDS.to_vec(),
    };
    v.into_iter()
        .filter(|s| p.applies(*s))
        .map(|s| (s, false))
        .collect()
}

fn cases(quick: bool) -> Vec<Case> {
    let mut out = Vec::new();
    for param in registry(quick) {
        for (patch, wet) in patches(&param, quick) {
            let pts = param.points(quick);
            let (lo, hi) = (pts[0], *pts.last().unwrap());
            for &v in &pts {
                out.push(Case {
                    param,
                    patch,
                    mv: Move::Static(v),
                    wet,
                });
            }
            if lo != hi {
                out.push(Case {
                    param,
                    patch,
                    mv: Move::Jump { from: lo, to: hi },
                    wet,
                });
                if !quick {
                    out.push(Case {
                        param,
                        patch,
                        mv: Move::Jump { from: hi, to: lo },
                        wet,
                    });
                }
            }
        }
        // Clicks stand out on the triangle: every jump again on it.
        let pts = param.points(true);
        let (lo, hi) = (pts[0], *pts.last().unwrap());
        if lo != hi && param.applies(Patch::Probe) {
            let wet = param.performance();
            for (from, to) in [(lo, hi), (hi, lo)] {
                out.push(Case {
                    param,
                    patch: Patch::Probe,
                    mv: Move::Jump { from, to },
                    wet,
                });
            }
        }
    }
    out
}

/// Runs every case on every core; results in case order.
fn run_all(cases: &[Case], t: Timing) -> Vec<Run> {
    let next = AtomicUsize::new(0);
    let results = Mutex::new(vec![None; cases.len()]);
    let workers = std::thread::available_parallelism().map_or(4, |n| n.get());
    std::thread::scope(|s| {
        for _ in 0..workers {
            std::thread::Builder::new()
                .stack_size(64 << 20)
                .spawn_scoped(s, || {
                    loop {
                        let i = next.fetch_add(1, Ordering::Relaxed);
                        let Some(c) = cases.get(i) else { break };
                        let mut r = play(&mut c.bench(), Some(&c.param), c.mv, t);
                        // A DC over the limit on a window shorter than a
                        // sub-Hz beat (VA's RING of a detuned pair) is the
                        // beat, not an offset: judge it over whole beats.
                        if matches!(c.mv, Move::Static(_)) && r.dc.iter().any(|&d| d > DC_MAX) {
                            let long = play(&mut c.bench(), Some(&c.param), c.mv, BEAT_HOLD);
                            r.dc = beat_checked(&r, &long);
                        }
                        results.lock().unwrap()[i] = Some(r);
                    }
                })
                .unwrap();
        }
    });
    results
        .into_inner()
        .unwrap()
        .into_iter()
        .map(Option::unwrap)
        .collect()
}

// ── What a parameter may legitimately do ───────────────────────────────

/// Why `c` may leave Part 1 silent. Each is the parameter doing its job.
fn silences(c: &Case) -> Option<&'static str> {
    if c.patch == Patch::TapeInit {
        return Some("TAPE INIT plays no source here: its params are heard in `tape_params_sweep`");
    }
    if c.is(BlockRef::Part, PartParams::LEVEL) && c.any(|v| v == 0.0) {
        return Some("Part LEVEL 0 mutes the Part");
    }
    if c.is(BlockRef::Comp, CompParams::VOL) && c.any(|v| v == 0.0) {
        return Some("master VOL 0 mutes the unit");
    }
    if c.is(BlockRef::Out, OutParams::VOLUME) && c.any(|v| v == 0.0) {
        return Some("OUT LEVEL 0 is the voice at volume 0");
    }
    if c.is(BlockRef::Out, OutParams::STRIKE) && c.any(|v| v == 1.0) {
        return Some(
            "STRIKE 1 alone drives the VCA's gate (ADR 0195): a held note rings out on DECAY \
             and ends when the gate shuts, the key down",
        );
    }
    if c.is(BlockRef::Part, PartParams::CHANNEL) && c.any(|v| v != 0.0) {
        return Some("Part 1 listens on another MIDI channel than the notes'");
    }
    if c.modal(ModalParams::EXCITE) && c.any(|v| v == 0.0) {
        return Some("EXCITE 0: nothing strikes the resonator");
    }
    if (c.modal(ModalParams::FORCE) || c.modal(ModalParams::SPEED)) && c.any(|v| v == 0.0) {
        return Some("FORCE or SPEED 0: the bow doesn't press, or doesn't move");
    }
    if c.is_op(AlgoOpParams::LEVEL) && c.any(|v| v == 0.0) {
        return Some(
            "a carrier at LEVEL 0 is silent, and a voice whose carriers heard at its MORPH are \
             all silent ends (engine.rs `active`): raising LEVEL later doesn't revive the held \
             note",
        );
    }
    if c.is_op(AlgoOpParams::AR) && c.any(|v| v == 0.0) {
        return Some("AR 0 never attacks (the TX81Z's rate 0)");
    }
    if c.is_op(AlgoOpParams::D2R) && c.any(|v| v == 31.0) {
        return Some("D2R 31 decays the held note to silence within its first 10 ms");
    }
    if c.is(BlockRef::Filter, FilterParams::MODE)
        && c.any(|v| v == 5.0)
        && c.patch.sound().params.filter.cutoff >= 18_000.0
    {
        return Some(
            "HP24 at an open cutoff (INIT's 20 kHz) passes only what lies above it: a clean \
             tone, BANK's since the filter's C1 saturate (ADR 0063), is silent there",
        );
    }
    None
}

/// The pairs `c` may put sound on: its OUT values' pairs, and pair 1 for
/// the FX return when it's wet.
fn expected_pairs(c: &Case) -> [bool; DAC_PAIRS] {
    let mut e = [false; DAC_PAIRS];
    if c.is(BlockRef::Part, PartParams::OUTPUT) {
        for v in c.values() {
            e[v as usize] = true;
        }
    } else {
        e[DacPair::P1.index()] = true;
    }
    if c.wet {
        e[0] = true;
    }
    e
}

/// Why a transient at a jump or a release is the parameter's own sound.
fn clicks_ok(c: &Case, label: &str) -> Option<&'static str> {
    if c.is(BlockRef::Part, PartParams::OUTPUT) {
        return Some("OUT is a discrete choice: the Part leaves one pair for another at once");
    }
    if c.param.block == BlockRef::Pitch {
        return Some("a pitch jump retunes a string's loop at once");
    }
    if c.is(BlockRef::Filter, FilterParams::CUTOFF) && c.any(|v| v == 20.0) {
        return Some(
            "CUTOFF moves ten octaves within one block's ramp (#53): at 20 Hz the SVF holds its \
             state and lets it go, the filter's own thump",
        );
    }
    if c.is_op(AlgoOpParams::RR) && label == "chord-off" && c.any(|v| v == 15.0) {
        return Some("RR 15 is the fastest release: a note-off at full level ends within a few ms");
    }
    None
}

/// Why `c` may carry DC to the DAC.
fn dc_ok(c: &Case) -> Option<&'static str> {
    // What sets the spectrum: the algorithm, and each operator's wave,
    // ratio, detune and feedback.
    let spectral = [
        AlgoOpParams::WAVE,
        AlgoOpParams::COARSE,
        AlgoOpParams::FINE,
        AlgoOpParams::DETUNE,
        AlgoOpParams::FEEDBACK,
    ];
    if c.param.block == BlockRef::Algo || spectral.iter().any(|&id| c.is_op(id)) {
        return Some(
            "FM: a ratio, detune or feedback puts a sideband near 0 Hz (c − k·m ≈ 0), below \
             the voice's 5 Hz blocker (ADR 0060)",
        );
    }
    None
}

/// Why a voice may stay busy on a silent bus past the bound.
fn zombie_ok(c: &Case) -> Option<&'static str> {
    if c.rings_on() {
        return Some(
            "every Modal model rings on after note-off; the engine judges its own ring, before \
             the filter and the VCA, so a setting that silences it after the engine (OUT LEVEL \
             0, a filter MODE) leaves the voice busy until the ring decays",
        );
    }
    None
}

/// Why a block may be billed over the budget, unshed: a MODAL MODE jump's
/// restart, only after the jump and never more than `RESTART` a busy
/// voice (ADR 0400).
fn over_ok(case: &Case, run: &Run) -> Option<&'static str> {
    let first_jump = run.jumps.iter().copied().min();
    let restarts = |&(block, excess, busy): &(usize, u32, u8)| {
        first_jump.is_some_and(|jump| block > jump)
            && excess <= ModalEngine::RESTART.0 * u32::from(busy)
    };
    if case.modal(ModalParams::MODE) && run.over.iter().all(restarts) {
        return Some(
            "a held MODAL note's MODE change bills its restart as a glide, admission's: it \
             never sheds the notes it restarts (ADR 0400)",
        );
    }
    None
}

/// A retuned SYMP tail may swell this much over the bound, as a level: 1 dB.
const SWELL: f32 = 1.122;

/// Why the tail may hold its level to the bound, yet not be stuck: the
/// ring beneath it still decays.
fn stuck_ok(c: &Case, (first, last): (f32, f32), t: Timing) -> Option<&'static str> {
    if c.rings_on() && c.is(BlockRef::VoiceFx, VoiceFxParams::P1) && c.any(|v| v >= 0.75) {
        // The ring before the folder: the same case at FOLD 0 must decay.
        let flat = Case {
            mv: Move::Static(0.0),
            ..*c
        };
        let (a, b) = play(&mut flat.bench(), Some(&c.param), flat.mv, t).tail;
        if b < 0.89 * a {
            return Some(
                "FOLD's gain (×4.4 at 0.75, ×7 at 1) folds a ringing model's tail back up to \
                 full level, and as it falls through a fold it can rise: the same case at FOLD \
                 0, the ring before the folder, decays over the bound",
            );
        }
    }
    if c.rings_on() && c.is(BlockRef::VoiceFx, VoiceFxParams::TYPE) {
        // The ring before the slot: the same case with TYPE OFF must decay.
        let off = Case {
            mv: Move::Static(0.0),
            ..*c
        };
        let (a, b) = play(&mut off.bench(), Some(&c.param), off.mv, t).tail;
        if b < 0.89 * a {
            return Some(
                "a TYPE's gain (FUZZ's SUSTAIN takes a ringing model's falling tail back up to \
                 its clip level) holds the tail near full level: the same case with TYPE OFF, \
                 the ring before the slot, decays over the bound",
            );
        }
    }
    if c.patch == Patch::ModalInit(ResonatorMode::Sympathetic)
        && c.param.block == BlockRef::Pitch
        && matches!(c.mv, Move::Jump { .. })
        && last <= first * SWELL
    {
        return Some(
            "PITCH jumped four octaves in a ringing SYMP chord's tail re-reads every halo \
             line at a 16× shorter loop: the halo rings on at twice DAMP's T60 (28 s), and its \
             unison pairs beat ±3 dB about once in 2 s, so two 0.2 s windows 4 s apart can read \
             level (+0.2 dB measured, bounded by `SWELL`) while the ring beneath falls 3.4 dB \
             (measured on the engine)",
        );
    }
    if c.patch == Patch::ModalInit(ResonatorMode::Sympathetic)
        && c.is(BlockRef::Filter, FilterParams::RESONANCE)
        && matches!(c.mv, Move::Jump { .. })
    {
        return Some(
            "RES jumped to 1 after the chord's release lets the filter ring up from nothing in              a SYMP tail (28 s): the amp gate (ADR 0110) lets it build to 4× the halo it              follows, which is louder than the 0.2 s at its start",
        );
    }
    if last < first
        && c.patch == Patch::ModalInit(ResonatorMode::Sympathetic)
        && (c.modal(ModalParams::HALO) || c.modal(ModalParams::COUPLE))
        && c.any(|v| v >= 0.75)
    {
        return Some(
            "a released SYMP chord rings on (its halo at twice DAMP's T60, 28 s at INIT), and \
             HALO or COUPLE near 1 drives SYMP's tanh: the chord's tail falls under a dB in 2 s",
        );
    }
    None
}

/// Why the tail may outlast the bound (it still decays).
fn long_tail(c: &Case) -> Option<&'static str> {
    if c.rings_on() {
        return Some(
            "every Modal model rings on at DAMP's T60 after note-off (ADR 0054, 0056, 0062)",
        );
    }
    if c.modal(ModalParams::DAMP) {
        return Some("DAMP sets the ring's T60, up to 20 s");
    }
    if c.is_op(AlgoOpParams::RR) || c.is_op(AlgoOpParams::D2R) || c.is_op(AlgoOpParams::D1R) {
        return Some("a slow operator release rings on");
    }
    if matches!(c.param.block, BlockRef::PrismTone(_))
        && c.param.spec.id == chimera_core::dsp::prism::params::ToneParams::A_REL
    {
        return Some("a PRISM tone's A.REL runs to 60 s");
    }
    if matches!(c.param.block, BlockRef::Env(_) | BlockRef::Lfo(_)) {
        return Some("ENV 2 drives the busy patches' VCA: its release and times hold the note");
    }
    None
}

// ── Known defects ──────────────────────────────────────────────────────

/// A defect the sweep found, left for its fix: its ignored `defect_*`
/// test fails until then. None open.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Defect {}

impl Defect {
    fn what(self) -> &'static str {
        match self {}
    }
}

fn known(_c: &Case, _kind: &Kind, _label: &str) -> Option<Defect> {
    None
}

// ── Verdicts ───────────────────────────────────────────────────────────

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Kind {
    NotFinite,
    OverCeiling,
    Dc,
    Click,
    Stuck,
    Zombie,
    LongTail,
    Silent,
    Leak,
    OverBudget,
}

#[derive(Clone, Debug)]
struct Finding {
    kind: Kind,
    case: usize,
    what: String,
}

#[derive(Default)]
struct Verdict {
    /// Unexpected: each fails the sweep.
    findings: Vec<Finding>,
    known: BTreeMap<Defect, Vec<Finding>>,
    /// Each allowance used, and on how many cases.
    allowed: BTreeMap<(Kind, &'static str), usize>,
    long_tails: usize,
}

fn judge(cases: &[Case], runs: &[Run], t: Timing) -> Verdict {
    let mut v = Verdict::default();
    for (i, (c, r)) in cases.iter().zip(runs).enumerate() {
        let mut out: Vec<(Kind, String, &str)> = Vec::new();
        let mut allowed: Vec<(Kind, &'static str)> = Vec::new();
        if !r.finite {
            out.push((Kind::NotFinite, "NaN or inf on a pair".into(), ""));
        }
        for k in 0..DAC_PAIRS {
            if !within_ceiling(r.peak[k]) {
                out.push((
                    Kind::OverCeiling,
                    format!("P{} peak {:.4}", k + 1, r.peak[k]),
                    "",
                ));
            }
            if matches!(c.mv, Move::Static(_)) && r.dc[k] > DC_MAX {
                match dc_ok(c) {
                    Some(why) => allowed.push((Kind::Dc, why)),
                    None => out.push((Kind::Dc, format!("P{} DC {:.4}", k + 1, r.dc[k]), "")),
                }
            }
        }
        for &(label, k, ratio) in &r.clicks {
            // Wet, an echo of an onset lands anywhere: the voice's own
            // events are judged dry.
            if c.wet && !label.starts_with("jump") {
                continue;
            }
            match clicks_ok(c, label) {
                Some(why) => allowed.push((Kind::Click, why)),
                None => out.push((
                    Kind::Click,
                    format!("{label} on P{}: {ratio:.1}× the steady state", k + 1),
                    label,
                )),
            }
        }
        let expected = expected_pairs(c);
        for k in 0..DAC_PAIRS {
            if !expected[k] && r.peak[k] > LEAK_PEAK {
                let what = format!(
                    "P{} carries {:.2e} with no Part routed there",
                    k + 1,
                    r.peak[k]
                );
                out.push((Kind::Leak, what, ""));
            }
        }
        let heard = |w: usize| {
            (0..DAC_PAIRS)
                .filter(|&k| expected[k])
                .map(|k| r.held[w][k] * r.held[w][k])
                .sum::<f32>()
                .sqrt()
        };
        if let Some(w) = (0..2).find(|&w| heard(w) < SILENT_RMS) {
            match silences(c) {
                Some(why) => allowed.push((Kind::Silent, why)),
                None => {
                    let what = format!("{} held RMS {:.2e}", ["single note", "chord"][w], heard(w));
                    out.push((Kind::Silent, what, ""));
                }
            }
        }
        if r.freed.is_none() {
            let (first, last) = r.tail;
            if last <= 1e-6 {
                match zombie_ok(c) {
                    Some(why) => allowed.push((Kind::Zombie, why)),
                    None => out.push((
                        Kind::Zombie,
                        format!(
                            "busy {} blocks after release on a silent bus ({last:.1e})",
                            t.bound
                        ),
                        "",
                    )),
                }
            } else if last >= first * 0.89 {
                match stuck_ok(c, (first, last), t) {
                    Some(why) => allowed.push((Kind::Stuck, why)),
                    None => out.push((
                        Kind::Stuck,
                        format!(
                            "not freed {} blocks after release; tail {first:.2e} → {last:.2e}",
                            t.bound
                        ),
                        "",
                    )),
                }
            } else {
                v.long_tails += 1;
                match long_tail(c) {
                    Some(why) => allowed.push((Kind::LongTail, why)),
                    None => out.push((
                        Kind::LongTail,
                        format!(
                            "ringing {} blocks after release: {first:.2e} → {last:.2e}",
                            t.bound
                        ),
                        "",
                    )),
                }
            }
        }
        if r.over_blocks > 0 {
            match over_ok(c, r) {
                Some(why) => allowed.push((Kind::OverBudget, why)),
                None => {
                    let what = format!(
                        "billed {} over the budget {} for {} blocks, unshed",
                        r.bill_max, r.budget, r.over_blocks
                    );
                    out.push((Kind::OverBudget, what, ""));
                }
            }
        }
        for a in allowed {
            *v.allowed.entry(a).or_default() += 1;
        }
        for (kind, what, label) in out {
            let known = known(c, &kind, label);
            let f = Finding {
                kind,
                case: i,
                what,
            };
            match known {
                Some(d) => v.known.entry(d).or_default().push(f),
                None => v.findings.push(f),
            }
        }
    }
    v
}

fn summary(cases: &[Case], f: &[Finding]) -> String {
    let mut s = String::new();
    let mut by: BTreeMap<(Kind, String), Vec<String>> = BTreeMap::new();
    for x in f {
        let c = &cases[x.case];
        by.entry((
            x.kind.clone(),
            format!("{} on {}", c.param.name(), c.patch.name()),
        ))
        .or_default()
        .push(format!("{:?}: {}", c.mv, x.what));
    }
    for ((k, who), v) in &by {
        let _ = writeln!(s, "{k:?} {who}: {} ({} cases)", v[0], v.len());
    }
    s
}

struct Sweep {
    cases: Vec<Case>,
    runs: Vec<Run>,
    verdict: Verdict,
    took: std::time::Duration,
}

fn sweep(quick: bool, t: Timing) -> Sweep {
    let cases = cases(quick);
    let t0 = std::time::Instant::now();
    let runs = run_all(&cases, t);
    let verdict = judge(&cases, &runs, t);
    Sweep {
        cases,
        runs,
        verdict,
        took: t0.elapsed(),
    }
}

// ── The defects Task 17 fixed, pinned ───────────────────────────────────

fn find(block: BlockRef, id: ParamId) -> Param {
    registry(false)
        .into_iter()
        .find(|p| p.is(block, id))
        .unwrap()
}
