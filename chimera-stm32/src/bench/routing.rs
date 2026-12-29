// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

pub(super) const ROUTING_ROWS: usize = 109;
pub(super) const ROUTING_PAGE: usize = 10; // rows a ROUTING screen: ten from y 46 at `ROW_H` 25 end at 283

/// A ROUTING row: its label, the Part it plays (params and matrix), set
/// before the notes, and what it changes before every block. Each VCA row
/// is 1 OP plus its routes, so each `ModRouting` term is one row less
/// another.
pub(super) type RoutingRow = (&'static str, fn(&mut PartAudio), Each);
pub(super) type Each = fn(&mut PartAudio, u32);
pub(super) const STILL: Each = |_, _| {};
#[unsafe(link_section = ".bank2.rodata.bench")]
pub(super) static ROUTING: [RoutingRow; ROUTING_ROWS] = [
    ("1 OP", |p| *p.params = algo(AlgoId::A1, 0b1, 0), STILL),
    ("MODS", mods, STILL),
    // Sine operators (ADR 0362): 6 SINE − 1 SINE over five is a sine
    // operator's term, A16+17 S the costliest sine kernel,
    // each against ALGO's 1 OP, 6 OP and A16+17.
    (
        "1 SINE",
        |p| *p.params = sines(algo(AlgoId::A1, 0b1, 0)),
        STILL,
    ),
    (
        "6 SINE",
        |p| *p.params = sines(algo(AlgoId::A1, ALL, 0)),
        STILL,
    ),
    ("A16+17 S", |p| *p.params = sines(a16_a17()), STILL),
    // Each filter type steady, and CLEAN's moving path: SVF − 1 OP is
    // CLEAN LP4's term (billed 0), NOTCH2 − 1 OP NOTCH2's, 2040 − 1 OP and
    // DIRTY − 1 OP their steady bills, CLEAN MOVE − SVF `CLEAN_MOVE_COST`.
    ("SVF", |p| filter_mode(p, FilterMode::Lp24), STILL),
    ("NOTCH2", |p| filter_mode(p, FilterMode::Phaser), STILL),
    ("CLEAN MOVE", |p| filter_mode(p, FilterMode::Lp24), sweep),
    ("ENV TOP", |p| crate::bench_rows::env_top(p, one_op), STILL),
    (
        "2040",
        |p| {
            // EXP: the 2040's costlier VOICE.
            let f = &mut one_op(p).filter;
            f.set_kind(FilterKind::K2040);
            f.voice = K2040Voice::Exp;
        },
        STILL,
    ),
    (
        "DIRTY",
        |p| one_op(p).filter.set_kind(FilterKind::Dirty),
        STILL,
    ),
    // OP5 tapped: TAP FREQ − 1 OP is a capture, `TapShape::apply` and
    // CLEAN's moving path; TAP VCA − 1 OP a capture and the tap-VCA.
    ("TAP FREQ", |p| tap(p, FixedCol::Freq), STILL),
    ("TAP VCA", |p| tap(p, FixedCol::Vca), STILL),
    ("A VCA", |p| on_vca(p, &[ModSource::Env2], None), STILL),
    ("B VCA", |p| b_on_vca(p, Func::Env(EnvForm::Ad), 0.5), STILL),
    // ENV with SHAPE off centre: a curve divide per sample.
    (
        "B CURVE",
        |p| b_on_vca(p, Func::Env(EnvForm::Ad), 0.8),
        STILL,
    ),
    // LFO FREE: a `tilt` divide and a wrap per sample.
    (
        "B LFO",
        |p| b_on_vca(p, Func::Lfo(LfoForm::Free), 0.8),
        STILL,
    ),
    (
        "B GLIDE",
        |p| b_on_vca(p, Func::Lfo(LfoForm::Free), 0.8),
        glide,
    ),
    // BURST with TILT off centre: `fast_sin`, square and two `tilt` divides.
    (
        "BURST AD",
        |p| b_on_vca(p, Func::Burst(EnvForm::Ad), 0.8),
        STILL,
    ),
    (
        "BURST CYC",
        |p| b_on_vca(p, Func::Burst(EnvForm::Cycle), 0.8),
        STILL,
    ),
    ("VEL VCA", |p| on_vca(p, &[ModSource::Vel], None), STILL),
    (
        "2 VCA",
        |p| on_vca(p, &[ModSource::Vel, ModSource::Note], None),
        STILL,
    ),
    ("LFO VCA", |p| on_vca(p, &[ModSource::Lfo1], None), STILL),
    ("A SLIDE", |p| slide(p, None), STILL),
    (
        "B SLIDE",
        |p| slide(p, Some((Func::Env(EnvForm::Ad), 0.8))),
        STILL,
    ),
    ("FOLD", |p| fx(p, FxType::Fold, 1.0), STILL),
    ("SOFT", |p| fx(p, FxType::Soft, 1.0), STILL),
    ("1 DEST", |p| one_dest(p, LfoType::Classic), STILL),
    ("FUNC LFO", |p| one_dest(p, LfoType::Func), STILL),
    ("A LEVEL", a_level, STILL),
    // |x| ≤ 1.4·|dry|: every sample takes `fast_tanh`'s divide.
    ("SOFT LO", |p| fx(p, FxType::Soft, 0.05), STILL),
    // `apply_offset`, and the SVF's ramped `g` every block.
    (
        "1 CUTOFF",
        |p| {
            one_op(p);
            *p.mod_state = matrix(&[(ModSource::Lfo1, CUTOFF, 127)]);
        },
        STILL,
    ),
    // Driven hard: `saturate` takes its divide on about 1 call in 6, which
    // the SVF row's level never reaches. HOT − 1 OP is the hot LP24 term.
    ("LP24 HOT", |p| hot(p, FilterMode::Lp24), STILL),
    ("SVF HOT", |p| hot(p, FilterMode::Phaser), STILL),
    // Each Modal model, the default Sound (BODY 0.3) otherwise:
    // `ModalEngine::cost`. STR − STR0 and SYM − SYM0 are `BODY`; BODY
    // costs the same at any amount above 0.
    ("MDL STR", |p| modal(p, ResonatorMode::String), STILL),
    ("MDL STR0", |p| bare(p, ResonatorMode::String), STILL),
    // STR E − STR0 is `ENSEMBLE`.
    ("MDL STR E", str_ens, STILL),
    // STR+ − STR is `ENSEMBLE` plus four LFO routes' `ModRouting` terms
    // (BODY 1 bills as 0.3); the re-split is in `COST_STRING`.
    ("MDL STR+", str_full, STILL),
    ("MDL BOW", |p| modal(p, ResonatorMode::Bowed), STILL),
    // BOW+ − BOW is a moving bow point's per-sample split, BRIGHT's output
    // low-pass and three routes.
    ("MDL BOW+", bow_full, STILL),
    ("MDL SYM", |p| modal(p, ResonatorMode::Sympathetic), STILL),
    ("MDL SYM0", |p| bare(p, ResonatorMode::Sympathetic), STILL),
    // SYM+ − SYM is `ENSEMBLE` plus a chord glide always running,
    // unrouted: about `CHORD`'s work, which SYM LFO − SYM reads alone.
    (
        "MDL SYM+",
        |p| modal_full(p, ResonatorMode::Sympathetic),
        chord_storm,
    ),
    // SYM LFO − MDL SYM is `ModalEngine::CHORD`.
    ("SYM LFO", sym_lfo, STILL),
    ("MDL RES", |p| modal(p, ResonatorMode::Modal), STILL),
    // RES48 − RES is 16 × `COST_MODE`.
    (
        "MDL RES48",
        |p| {
            modal(p, ResonatorMode::Modal);
            p.params.modal_mut().expect("a MODAL Sound").modes = BankModes::M48;
        },
        STILL,
    ),
    // MODE flipped every 4 blocks: restarts and rests every flip.
    ("SWITCH", |p| modal(p, ResonatorMode::String), switch_storm),
    // The FX slot's bills (FX plan Task 1): SOFT RT − SOFT and FOLD RT −
    // FOLD are each type's ramp plus a route (1 DEST − 1 OP); FOLD TAP −
    // FOLD is the ramp, `TAP_FOLD_COST` and a capture. Every row runs
    // without the Part's routes (`Rig::time`), so 1 OP is their base too.
    ("FOLD HALF", |p| fx(p, FxType::Fold, 0.5), STILL),
    ("SOFT RT", |p| staged(p, FxType::Soft), STILL),
    ("FOLD RT", |p| staged(p, FxType::Fold), STILL),
    (
        "FOLD TAP",
        |p| {
            tap(p, FixedCol::Fx);
            p.params.fx.set_type(FxType::Fold);
            p.params.fx.pots[0] = 0.5;
        },
        STILL,
    ),
    // FUZZ (FX plan Task 13; ADR 0156): FUZZ − 1 OP is its steady bill
    // (`FxType::Fuzz.cost`, 175), FUZZ MOVE − FUZZ its ramp (SUSTAIN from
    // LFO 1; `ramp_cost`) less the route, and FUZZ 8V, at full SUSTAIN (the
    // ADAA guard's slow side), is read at its 8-voice cell.
    ("FUZZ", |p| fx(p, FxType::Fuzz, 0.5), STILL),
    ("FUZZ MOVE", |p| staged(p, FxType::Fuzz), STILL),
    ("FUZZ 8V", |p| fx(p, FxType::Fuzz, 1.0), STILL),
    (
        "2040 R2",
        |p| {
            let f = &mut one_op(p).filter;
            f.set_kind(FilterKind::K2040);
            f.voice = K2040Voice::Rev2;
        },
        STILL,
    ),
    (
        "LADDER",
        |p| one_op(p).filter.set_kind(FilterKind::Ladder),
        STILL,
    ),
    // The 0.2 stress test's rows: each line's `B` is `Voice::cost`, so
    // `/VOICE` against it is the bill's error with no subtraction.
    ("SEM", |p| kind(p, FilterKind::Sem).filter.fb = 0.0, STILL),
    // KIND − its steady row is the type's moving bill (`move_cost`).
    ("SVF MOVE", |p| moving(p, FilterKind::Svf), STILL),
    ("2040 MOVE", |p| moving(p, FilterKind::K2040), STILL),
    ("LADDER MOVE", |p| moving(p, FilterKind::Ladder), STILL),
    ("SEM MOVE", |p| moving(p, FilterKind::Sem), STILL),
    // FB at ½: the moving path and `FB_COST`.
    (
        "SVF FB",
        |p| kind(p, FilterKind::Svf).filter.fb = 0.5,
        STILL,
    ),
    (
        "DIRTY FB",
        |p| kind(p, FilterKind::Dirty).filter.fb = 0.5,
        STILL,
    ),
    (
        "2040 FB",
        |p| kind(p, FilterKind::K2040).filter.fb = 0.5,
        STILL,
    ),
    (
        "LADDER FB",
        |p| kind(p, FilterKind::Ladder).filter.fb = 0.5,
        STILL,
    ),
    (
        "SEM FB",
        |p| kind(p, FilterKind::Sem).filter.fb = 0.5,
        STILL,
    ),
    // STABILITY ½ on the chips: `STAB_COST`.
    (
        "2040 STAB",
        |p| kind(p, FilterKind::K2040).filter.stability = 0.5,
        STILL,
    ),
    (
        "LADDER STAB",
        |p| kind(p, FilterKind::Ladder).filter.stability = 0.5,
        STILL,
    ),
    (
        "SEM STAB",
        |p| kind(p, FilterKind::Sem).filter.stability = 0.5,
        STILL,
    ),
    // AMP's gate (ADR 0195): LPG, DECAY and STRIKE at ½; routed, LFO 1
    // into LPG beside ENV 2 on the VCA (A VCA is its base).
    ("LPG", |p| one_op(p).out.gate = [0.5; 3], STILL),
    ("LPG RT", lpg_routed, STILL),
    // VA at MIX, BLEND 1, on its default 2040; each line over VA is NOISE
    // by KIND at LEVEL ½, or STABILITY 0 (the oscillators' drift).
    ("VA", |p| *p.params = va(VaMode::Mix), STILL),
    (
        "VA STAB0",
        |p| va_with(p).va_mut().expect("a VA Sound").stability = 0.0,
        STILL,
    ),
    ("VA NZ WHT", |p| va_noise(p, NoiseKind::White), STILL),
    ("VA NZ PNK", |p| va_noise(p, NoiseKind::Pink), STILL),
    ("VA NZ RED", |p| va_noise(p, NoiseKind::Red), STILL),
    ("VA NZ DIG", |p| va_noise(p, NoiseKind::Digital), STILL),
    // The mod sources a voice runs, each over its base: LFO 2 as 1 DEST's
    // LFO 1, all three LFOs on three destinations, ENV 1 and ENV 3 alone on
    // the VCA (A VCA is ENV 2's), and VEL (a still source) on one, four and
    // seven destinations beside ENV 2 on the VCA: a route's own cost.
    ("LFO2 DEST", |p| lfos(p, 1), STILL),
    ("3 LFO", |p| lfos(p, 3), STILL),
    ("ENV1 VCA", |p| on_vca(p, &[ModSource::Env1], None), STILL),
    ("ENV3 VCA", |p| on_vca(p, &[ModSource::Env3], None), STILL),
    ("VEL 1R", |p| vel_routes(p, 1), STILL),
    ("VEL 4R", |p| vel_routes(p, 4), STILL),
    ("VEL 7R", |p| vel_routes(p, 7), STILL),
    // AMP's gate one knob at a time (LPG is all three).
    ("LPG ONLY", |p| one_op(p).out.gate = [0.5, 0.0, 0.0], STILL),
    (
        "DECAY ONLY",
        |p| one_op(p).out.gate = [0.0, 0.5, 0.0],
        STILL,
    ),
    ("STRIKE", |p| one_op(p).out.gate = [0.0, 0.0, 0.5], STILL),
    // Per-Sound billing (ADR 0249): each kind's moving path at its worst,
    // CUTOFF stepped every block as CLEAN MOVE (its steady row the base),
    // VA's the same and WAVE crossing a segment every block (VA the base),
    // and CLEAN's and DIRTY's drive apart from RES (HOT RES − SVF is RES
    // alone; LP24 HOT − HOT RES the drive).
    ("2040 SWEEP", |p| r2(p), sweep),
    (
        "LADDER SWEEP",
        |p| one_op(p).filter.set_kind(FilterKind::Ladder),
        sweep,
    ),
    (
        "SEM SWEEP",
        |p| kind(p, FilterKind::Sem).filter.fb = 0.0,
        sweep,
    ),
    ("VA SWEEP", |p| *p.params = va(VaMode::Mix), sweep),
    ("VA WAVE", |p| *p.params = va(VaMode::Mix), wave_cross),
    // VA held off WAVE's anchors (`VA`, the base, sits on the saw's: its
    // solo, ADR 0283): the pair's runs, steady
    (
        "VA OFF",
        |p| va_with(p).va_mut().expect("a VA Sound").wave = [VA_OFF_WAVE; 2],
        STILL,
    ),
    ("HOT RES", hot_res, STILL),
    (
        "DIRTY HOT",
        |p| {
            hot(p, FilterMode::Lp24);
            p.params.filter.set_kind(FilterKind::Dirty);
        },
        STILL,
    ),
    // The Part's EQ (ADR 0284): EQ − 1 OP is one Part's EQ, steady (TILT
    // at its end, LO CUT on); EQ MOVE − 1 OP with TILT turned every block,
    // its coefficients re-worked and lerped each one.
    ("EQ", |p| eq(p, Tilt::at(Tilt::MAX_STEP)), STILL),
    ("EQ MOVE", |p| eq(p, Tilt::at(Tilt::MIN_STEP)), eq_turn),
    // The chain levers' rows (ADR 0373, 0374, 0375): INIT's Sounds as they
    // ship, INIT ALGO with all six modulators read, 1 OP with five silent
    // operators kept prepared, and CLEAN LP4 under its open top (each
    // against 1 OP).
    ("INIT ALGO", |part| init(part, EngineType::Algo), STILL),
    ("6 READ", six_read, STILL),
    ("5 HELD", five_held, STILL),
    (
        "LP4 10K",
        |part| one_op(part).filter.cutoff = 10_000.0,
        STILL,
    ),
    ("INIT MDL", |part| init(part, EngineType::Modal), STILL),
    // The bill's credits (ADR 0404), each against its twin in this build:
    // the sine rows' (6 OP and A16+17, ALGO's own), the ENVs read (3 ENV RD
    // − 3 VEL RD), and each engine with every credited stage run: all
    // six slots read and CLEAN LP4 at 10 kHz, 1 OP with its five silent
    // operators prepared too, VA off WAVE's anchors.
    (
        "6 OP",
        |part| *part.params = algo(AlgoId::A1, ALL, 0),
        STILL,
    ),
    ("A16+17", |part| *part.params = a16_a17(), STILL),
    (
        "3 VEL RD",
        |part| read_three(part, [ModSource::Vel; 3]),
        STILL,
    ),
    (
        "3 ENV RD",
        |part| read_three(part, [ModSource::Env1, ModSource::Env2, ModSource::Env3]),
        STILL,
    ),
    ("1 OP FULL", one_op_full, STILL),
    (
        "VA 6RD",
        |part| {
            va_with(part).va_mut().expect("a VA Sound").wave = [VA_OFF_WAVE; 2];
            read_six(part);
        },
        STILL,
    ),
    (
        "MDL FULL",
        |part| {
            init(part, EngineType::Modal);
            part.params.filter.cutoff = 10_000.0;
            read_six(part);
        },
        STILL,
    ),
];

/// 1 OP with `sources` on the first three quiet destinations.
fn read_three(part: &mut PartAudio, sources: [ModSource; 3]) {
    one_op(part);
    let dests = quiet_dests();
    *part.mod_state = matrix(&[
        (sources[0], dests[0], 32),
        (sources[1], dests[1], 32),
        (sources[2], dests[2], 32),
    ]);
}

/// 1 OP with nothing skipped: its five silent operators prepared (`5
/// HELD`), all six slots read and CLEAN LP4 at 10 kHz.
fn one_op_full(part: &mut PartAudio) {
    five_held(part);
    part.params.filter.cutoff = 10_000.0;
    read_six(part);
}

/// `engine`'s INIT Sound, its params and matrix. Out of line: setup,
/// never timed.
#[inline(never)]
pub(super) fn init(part: &mut PartAudio, engine: EngineType) {
    let sound = Sound::init(engine);
    (*part.params, *part.mod_state) = (sound.params, sound.mod_state);
}

/// INIT ALGO with its three ENVs and three LFOs each on a quiet
/// destination: every modulator slot read (ADR 0373).
pub(super) fn six_read(part: &mut PartAudio) {
    init(part, EngineType::Algo);
    read_six(part);
}

/// The Part's three ENVs and three LFOs each on a quiet destination.
fn read_six(part: &mut PartAudio) {
    let sources = [
        ModSource::Env1,
        ModSource::Env2,
        ModSource::Env3,
        ModSource::Lfo1,
        ModSource::Lfo2,
        ModSource::Lfo3,
    ];
    for (source, dest) in sources.into_iter().zip(quiet_dests()) {
        let routed = part.mod_state.set_route_addr(source.index(), dest, 32);
        debug_assert!(routed, "the matrix has room for six routes");
    }
}

/// 1 OP with the wheel, at rest, routed into the other five operators'
/// LEVEL: each silent, yet prepared every block (ADR 0375).
pub(super) fn five_held(part: &mut PartAudio) {
    one_op(part);
    let level = |op| {
        (
            ModSource::Wheel,
            ParamAddr::new(BlockRef::AlgoOp(op), AlgoOpParams::LEVEL),
            127,
        )
    };
    *part.mod_state = matrix(&[
        level(Op::B),
        level(Op::C),
        level(Op::D),
        level(Op::E),
        level(Op::F),
    ]);
}

/// 1 OP through its Part's EQ at `t`, LO CUT on.
pub(super) fn eq(p: &mut PartAudio, t: Tilt) {
    one_op(p);
    p.mix.eq = PartEq::new(t, LoCut::On);
}

/// TILT a step either way each block, end to end.
pub(super) fn eq_turn(p: &mut PartAudio, block: u32) {
    let ends = Tilt::SPAN as u32 - 1;
    let s = block % (2 * ends);
    let s = if s < ends { s } else { 2 * ends - s };
    // `s` is under `SPAN`: a step, dark end on.
    p.mix.eq = p.mix.eq.with_tilt(Tilt::at(Tilt::MIN_STEP + s as i8));
}

/// 1 OP through the 2040 at REV2, VA's VOICE.
pub(super) fn r2(p: &mut PartAudio) {
    let f = &mut one_op(p).filter;
    f.set_kind(FilterKind::K2040);
    f.voice = K2040Voice::Rev2;
}

/// WAVE off every anchor, the saw–pulse pair at weight 0.1: `VA OFF`.
pub(super) const VA_OFF_WAVE: f32 = 0.7;

/// Both WAVEs either side of ⅓ in turn: a segment crossed every block.
pub(super) fn wave_cross(p: &mut PartAudio, block: u32) {
    let w = if block.is_multiple_of(2) { 0.30 } else { 0.36 };
    p.params.va_mut().expect("a VA Sound").wave = [w; 2];
}

/// `hot` at LEVEL ½: RES 1 at 1 kHz without the drive.
pub(super) fn hot_res(p: &mut PartAudio) {
    hot(p, FilterMode::Lp24);
    p.params.filter.level = 0.5;
}

/// Destinations no voice bills a path for: MORPH, OUT LEVEL, PAN (its
/// split runs, unbilled, ADR 0294), the three sends and AMP's VEL.
pub(super) fn quiet_dests() -> [ParamAddr; 7] {
    let out = |q| ParamAddr::new(BlockRef::Out, q);
    [
        ParamAddr::new(BlockRef::Algo, AlgoParams::MORPH),
        out(OutParams::VOLUME),
        out(OutParams::PAN),
        out(OutParams::SEND1),
        out(OutParams::SEND2),
        out(OutParams::SEND3),
        out(OutParams::VCA_VEL),
    ]
}

/// 1 OP with LFOs 1.. `n` (1 Hz sines) on the first `n` quiet
/// destinations; `n` 1 is LFO 2 alone on MORPH.
pub(super) fn lfos(p: &mut PartAudio, n: usize) {
    one_op(p);
    let d = quiet_dests();
    let r = [
        (ModSource::Lfo1, d[0], 127),
        (ModSource::Lfo2, d[1], 64),
        (ModSource::Lfo3, d[2], 64),
    ];
    *p.mod_state = match n {
        1 => matrix(&[(ModSource::Lfo2, d[0], 127)]),
        _ => matrix(&r[..n]),
    };
}

/// ENV 2 on the VCA and VEL on the first `n` quiet destinations.
pub(super) fn vel_routes(p: &mut PartAudio, n: usize) {
    one_op(p);
    let mut r = [(ModSource::Env2, VCA, 127); 8];
    for (r, d) in r[1..].iter_mut().zip(quiet_dests()) {
        *r = (ModSource::Vel, d, 32);
    }
    *p.mod_state = matrix(&r[..=n]);
}

/// 1 OP through `k` (the 2040 at EXP, its costlier VOICE).
#[inline(never)]
pub(super) fn kind(p: &mut PartAudio, k: FilterKind) -> &mut ParamSnapshot {
    let f = &mut one_op(p).filter;
    f.set_kind(k);
    f.voice = K2040Voice::Exp;
    &mut p.params
}

/// `kind` with LFO 1 (1 Hz sine) into CUTOFF at 127: the moving path.
pub(super) fn moving(p: &mut PartAudio, k: FilterKind) {
    kind(p, k);
    *p.mod_state = matrix(&[(ModSource::Lfo1, CUTOFF, 127)]);
}

/// 1 OP's gate at ½ each, ENV 2 on the VCA and LFO 1 into LPG.
pub(super) fn lpg_routed(p: &mut PartAudio) {
    on_vca(p, &[ModSource::Env2], None);
    p.params.out.gate = [0.5; 3];
    let lpg = ParamAddr::new(BlockRef::Out, OutParams::LPG);
    *p.mod_state = matrix(&[(ModSource::Env2, VCA, 127), (ModSource::Lfo1, lpg, 127)]);
}

/// VA's row, to change.
#[inline(never)]
pub(super) fn va_with(p: &mut PartAudio) -> &mut ParamSnapshot {
    *p.params = va(VaMode::Mix);
    &mut p.params
}

/// VA with NOISE `k` at LEVEL ½.
pub(super) fn va_noise(p: &mut PartAudio, k: NoiseKind) {
    let s = va_with(p);
    {
        let va = s.va_mut().expect("a VA Sound");
        (va.noise_kind, va.noise) = (k, 0.5);
    }
}

/// 1 OP with the FX slot at `ty`, P1 ½, LFO 1 (1 Hz sine, so moving) into
/// the FX column at 127: the type ramps every block. At 1 the route's rise
/// clamps, and the slot reads steady.
pub(super) fn staged(p: &mut PartAudio, ty: FxType) {
    fx(p, ty, 0.5);
    *p.mod_state = matrix(&[(ModSource::Lfo1, FixedCol::Fx.addr(), 127)]);
}

/// 1 OP with the FX slot at `ty`, in its default place, P1 at `p1`.
pub(super) fn fx(p: &mut PartAudio, ty: FxType, p1: f32) {
    let s = one_op(p);
    s.fx.set_type(ty);
    s.fx.pots[0] = p1;
}

/// When `Rig::time_note_on`'s round may end.
pub(super) type Idle = fn(&Instrument) -> bool;

/// Every pool slot free: a Sympathetic note-on's timed `place` and `lend`
/// start from a free slot, and a released halo keeps its lease until
/// silent (ADR 0054).
pub(super) fn slots_free(inst: &Instrument) -> bool {
    inst.allocator().slots().iter().all(|s| s.is_free())
}

/// No voice sounding: a STRING note-on lands on an idle voice, not a
/// steal. STRING holds no slot, so `slots_free` is true at once.
pub(super) fn silent(inst: &Instrument) -> bool {
    inst.sounding() == 0
}

/// Sympathetic ended by ENV 1 on the VCA at RELEASE 0: a low note's loop
/// filters too seldom to fall silent within `IDLE_BLOCKS`, and a clear's
/// extent follows the loops' lengths, not how long they rang.
pub(super) fn short_sym(p: &mut PartAudio) {
    modal(p, ResonatorMode::Sympathetic);
    p.params.envelopes[0].release = 0.0;
    *p.mod_state = matrix(&[(ModSource::Env1, VCA, 127)]);
}

/// Sympathetic with LFO 1 (10 Hz sine) on STRUCTURE at 127: it crosses
/// chords faster than they glide, so the halo is always gliding.
pub(super) fn sym_lfo(p: &mut PartAudio) {
    modal(p, ResonatorMode::Sympathetic);
    p.params.lfos[0].rate = 10.0;
    let structure = ParamAddr::new(BlockRef::Modal, ModalParams::STRUCTURE);
    *p.mod_state = matrix(&[(ModSource::Lfo1, structure, 127)]);
}

/// STRING ended as `short_sym` is, at COLOR 0: the pluck's seven
/// smoothing passes.
pub(super) fn dark_pluck(p: &mut PartAudio) {
    short_string(p);
    p.params.modal_mut().expect("a MODAL Sound").color = 0.0;
}

/// STRING ended as `short_sym` is, at the default COLOR: one pass.
pub(super) fn short_string(p: &mut PartAudio) {
    modal(p, ResonatorMode::String);
    p.params.envelopes[0].release = 0.0;
    *p.mod_state = matrix(&[(ModSource::Env1, VCA, 127)]);
}

/// `mode` at BODY 0: the model alone.
pub(super) fn bare(p: &mut PartAudio, mode: ResonatorMode) {
    modal(p, mode);
    p.params.modal_mut().expect("a MODAL Sound").body = 0.0;
}

/// `mode` with every extra on: BODY 1, the ensemble at full DEPTH and MIX
/// 0.5, STRUCTURE mid-range.
pub(super) fn modal_full(p: &mut PartAudio, mode: ResonatorMode) {
    modal(p, mode);
    let m = p.params.modal_mut().expect("a MODAL Sound");
    (m.structure, m.body, m.ens_depth, m.ens_mix) = (0.5, 1.0, 1.0, 0.5);
}

/// STRING at BODY 0 with the ensemble at full DEPTH and MIX 0.5, no
/// routes.
pub(super) fn str_ens(p: &mut PartAudio) {
    bare(p, ResonatorMode::String);
    {
        let modal = p.params.modal_mut().expect("a MODAL Sound");
        (modal.ens_depth, modal.ens_mix) = (1.0, 0.5);
    }
}

/// STRING in full, LFO 1 (10 Hz sine) into each macro at 64: the
/// dispersion re-splits every block.
pub(super) fn str_full(p: &mut PartAudio) {
    modal_full(p, ResonatorMode::String);
    p.params.lfos[0].rate = 10.0;
    let at = |q| (ModSource::Lfo1, ParamAddr::new(BlockRef::Modal, q), 64);
    *p.mod_state = matrix(&[
        at(ModalParams::STRUCTURE),
        at(ModalParams::BRIGHT),
        at(ModalParams::DAMP),
        at(ModalParams::POS),
    ]);
}

/// BOWED at FORCE 1, SPEED 1, POS 0.5 and BRIGHT 0, LFO 1 (10 Hz sine)
/// into BRIGHT, DAMP and POS at 64: the 10 Hz POS route moves the bow
/// point every block, so it glides across each block, split per sample
/// (`render_bowed`), the bow's worst case.
pub(super) fn bow_full(p: &mut PartAudio) {
    modal(p, ResonatorMode::Bowed);
    let m = p.params.modal_mut().expect("a MODAL Sound");
    (m.force, m.speed, m.pos, m.bright) = (1.0, 1.0, 0.5, 0.0);
    p.params.lfos[0].rate = 10.0;
    let at = |q| (ModSource::Lfo1, ParamAddr::new(BlockRef::Modal, q), 64);
    *p.mod_state = matrix(&[
        at(ModalParams::BRIGHT),
        at(ModalParams::DAMP),
        at(ModalParams::POS),
    ]);
}

/// STRUCTURE one chord on every 8 blocks, faster than a glide ends.
pub(super) fn chord_storm(p: &mut PartAudio, block: u32) {
    let chord = (block / 8) % CHORD_COUNT as u32;
    p.params.modal_mut().expect("a MODAL Sound").structure =
        (chord as f32 + 0.5) / CHORD_COUNT as f32;
}

/// String and Sympathetic in turn, 4 blocks each.
pub(super) fn switch_storm(p: &mut PartAudio, block: u32) {
    p.params.modal_mut().expect("a MODAL Sound").mode = if (block / 4).is_multiple_of(2) {
        ResonatorMode::String
    } else {
        ResonatorMode::Sympathetic
    };
}

/// The Modal Sound with its model set to `mode`.
// Setup, never timed: one copy, not one a row.
#[inline(never)]
pub(super) fn modal(p: &mut PartAudio, mode: ResonatorMode) {
    *p.params = snapshot(EngineType::Modal);
    p.params.modal_mut().expect("a MODAL Sound").mode = mode;
}

/// 1 OP through CLEAN in `mode`.
pub(super) fn filter_mode(p: &mut PartAudio, mode: FilterMode) {
    let _ = one_op(p).filter.set_mode(mode);
}

/// FREQ stepped 100 Hz a block, 500 Hz to 3.7 kHz and round: every block
/// a new cutoff, so every block takes the moving path.
pub(super) fn sweep(p: &mut PartAudio, block: u32) {
    p.params.filter.cutoff = 500.0 + 100.0 * (block % 32) as f32;
}

/// 1 OP with OP5 tapped into `col` at 64.
pub(super) fn tap(p: &mut PartAudio, col: FixedCol) {
    one_op(p).taps.set(TapOp::Op5, col, 64);
}

/// 1 OP through the SVF in `mode` at LEVEL 1 (×4), RES 1 and CUTOFF 1000 Hz
/// (not the Sound's 20 kHz: the host sweep's worst for `saturate`).
pub(super) fn hot(p: &mut PartAudio, mode: FilterMode) {
    let f = &mut one_op(p).filter;
    let _ = f.set_mode(mode);
    (f.level, f.cutoff, f.resonance) = (1.0, 1000.0, 1.0);
}

/// 1 OP, no routes. Out of line: inlined, every row that builds on it
/// carried its own copy of the snapshot (about 700 B each).
#[inline(never)]
pub(super) fn one_op(p: &mut PartAudio) -> &mut ParamSnapshot {
    *p.params = algo(AlgoId::A1, 0b1, 0);
    &mut p.params
}

/// 1 OP with LFO 1, of type `t`, into MORPH at 127: one destination's
/// per-block offset.
pub(super) fn one_dest(p: &mut PartAudio, t: LfoType) {
    one_op(p).lfos[0].lfo_type = t;
    let morph = ParamAddr::new(BlockRef::Algo, AlgoParams::MORPH);
    *p.mod_state = matrix(&[(ModSource::Lfo1, morph, 127)]);
}

/// A VCA with LFO 1 (1 Hz sine, so moving) into ENV 2's LEVEL: the peak
/// ramps across every block.
pub(super) fn a_level(p: &mut PartAudio) {
    one_op(p);
    let level = ParamAddr::new(BlockRef::Env(EnvSlot::Env2), EnvParams::LEVEL);
    *p.mod_state = matrix(&[(ModSource::Env2, VCA, 127), (ModSource::Lfo1, level, 127)]);
}

/// `routes` as the Part's matrix: fixed columns, else registry columns.
pub(super) fn matrix(routes: &[(ModSource, ParamAddr, i8)]) -> ModState {
    let mut ms = ModState::with_sources(MAX_MOD_SOURCES);
    for &(s, a, amount) in routes {
        ms.set_route_addr(s.index(), a, amount);
    }
    ms
}

/// 1 OP with `sources` routed to the VCA at 127; with `b`, ENV 2 is type
/// B running that `Func` at that SHAPE (0.5 linear, 0.8 curved or tilted).
// Setup, never timed: one copy, not one a row.
#[inline(never)]
pub(super) fn on_vca(p: &mut PartAudio, sources: &[ModSource], b: Option<(Func, f32)>) {
    *p.params = algo(AlgoId::A1, 0b1, 0);
    if let Some((f, shape)) = b {
        let e2 = &mut p.params.envelopes[1];
        e2.env_type = EnvType::B;
        e2.func.set_func(f);
        e2.func.shape = shape;
    }
    let mut routes = [(ModSource::Env1, VCA, 127); 2];
    for (r, &s) in routes.iter_mut().zip(sources) {
        r.0 = s;
    }
    *p.mod_state = matrix(&routes[..sources.len()]);
}

/// ENV 2, type B running `f` at `shape`, alone on the VCA.
pub(super) fn b_on_vca(p: &mut PartAudio, f: Func, shape: f32) {
    on_vca(p, &[ModSource::Env2], Some((f, shape)));
}

/// LFO FREE with a FORM change's glide always running: every
/// `Glide::SAMPLES` one block runs LFV, so FREE takes over again and a
/// fresh glide starts before the last one ends. Each change also rebuilds
/// the coefficients that block.
pub(super) fn glide(p: &mut PartAudio, block: u32) {
    let every = u32::from(Glide::SAMPLES) / BLOCK_SIZE as u32;
    let form = if block.is_multiple_of(every) {
        LfoForm::Lfv
    } else {
        LfoForm::Free
    };
    p.params.envelopes[1].func.set_func(Func::Lfo(form));
}

/// ENV 2 alone on the VCA (type A, or B per `b`), LFO 1 (1 Hz sine, so
/// moving) into ENV 2's TIME, RISE, FALL and SHAPE: its coefficients
/// rebuild every block. At 32 the times move little, so no AD ends early.
pub(super) fn slide(p: &mut PartAudio, b: Option<(Func, f32)>) {
    on_vca(p, &[ModSource::Env2], b);
    let env2 = |q| ParamAddr::new(BlockRef::Env(EnvSlot::Env2), q);
    *p.mod_state = matrix(&[
        (ModSource::Env2, VCA, 127),
        (ModSource::Lfo1, env2(EnvParams::TIME), 32),
        (ModSource::Lfo1, env2(EnvParams::RISE), 32),
        (ModSource::Lfo1, env2(EnvParams::FALL), 32),
        (ModSource::Lfo1, env2(EnvParams::SHAPE), 32),
    ]);
}

/// Spec § Tests "Bench": 1 OP; ENV 2 type B, ENV mode, SHAPE off centre →
/// VCA; ENV 1 → CUTOFF; every source routed; all three LFOs FUNC. FOLD is
/// stored at 1, so the fold runs whatever LFO 3 does.
pub(super) fn mods(p: &mut PartAudio) {
    b_on_vca(p, Func::Env(EnvForm::Ad), 0.8);
    p.params.fx.set_type(FxType::Fold);
    p.params.fx.pots[0] = 1.0;
    for l in p.params.lfos.iter_mut() {
        l.lfo_type = LfoType::Func;
    }
    let res = ParamAddr::new(BlockRef::Filter, FilterParams::RESONANCE);
    let flt_level = ParamAddr::new(BlockRef::Filter, FilterParams::LEVEL);
    let fold = FixedCol::Fx.addr();
    let morph = ParamAddr::new(BlockRef::Algo, AlgoParams::MORPH);
    let level = ParamAddr::new(BlockRef::Out, OutParams::VOLUME);
    *p.mod_state = matrix(&[
        (ModSource::Env1, CUTOFF, 64),
        (ModSource::Env2, VCA, 64),
        (ModSource::Env3, res, 64),
        (ModSource::Lfo1, morph, 64),
        (ModSource::Lfo2, flt_level, 64),
        (ModSource::Lfo3, fold, 64),
        (ModSource::Vel, level, 64),
        (ModSource::Note, CUTOFF, 64),
    ]);
}
