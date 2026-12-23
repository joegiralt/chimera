// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! Every factory Sound's bill is an upper bound of what the unit read it
//! costs (private #448, private #883, ADR 0249): `Voice::cost` at or over a model built
//! only from the worst-block readings (the unit bench's notes,
//! rev V at 480 MHz, 2026-11-25, 096d58f2 at 12 voices, ADR 0343), term by term, each the worst
//! row that holds it. Run with `--nocapture` for the census: bill, model
//! and voices on rev V per Sound.
//!
//! Since the rows were read a voice runs only what its Sound reads (ADR
//! 0362, 0373, 0374), and its bill credits it (ADR 0404): the model takes
//! off what the 0.4.1 unit read each skipped stage saves (`saved`), so
//! a credit over its stage's saving fails here. A VA voice is billed by
//! its note (ADR 0405): its rows are the top voice's, so its bill there.

use chimera_core::addr::{BlockRef, ParamAddr};
use chimera_core::dsp::algo::kinds::OpKind;
use chimera_core::dsp::algo::params::AlgoParams;
use chimera_core::dsp::algo::plan::OPS;
use chimera_core::dsp::engines::EngineSlot;
use chimera_core::dsp::filter::k2040::K2040Voice;
use chimera_core::dsp::filter::{FilterKind, FilterMode};
use chimera_core::dsp::fx_bus::awake::{Fx, FxSet, bus_cost};
use chimera_core::dsp::modal::ResonatorMode;
use chimera_core::dsp::modulator::{EnvSlot, EnvType, FuncMode, LfoType};
use chimera_core::dsp::va::noise::NoiseKind;
use chimera_core::dsp::va::{VaMode, VaParams};
use chimera_core::dsp::voice::Voice;
use chimera_core::dsp::voice_fx::params::FxType;
use chimera_core::hw::{CPU_HZ_REV_V, MAX_VOICES, SampleBudget};
use chimera_core::modulation::{FixedCol, ModRouting, ModSource, ModState, VCA};
use chimera_core::params::{EngineType, EnvParams, ParamSnapshot};
use chimera_core::params::{FilterParams, OutParams};
use chimera_core::preset::Sound;
use chimera_desktop::factory_sounds::{build, source};
use std::path::Path;

// Worst-block rows, cycles a sample a voice: each row's costliest block
// at 1..12 voices (the 0.4 unit, rev V at 480 MHz, 2026-11-25, 096d58f2,
// ADR 0343), every effect at its worst and every send at ½, the slope
// (`W`) or, where a voice climbs with its note (VA, ALGO's FRMT and table
// rows), the costliest one voice added (the top's). Every row carries only
// its own routes (`matrix`, ADR 0218). What a block costs with no voice is
// not a voice's: it is the block's own (private #883); a Part's first voice is
// `PART_FIRST`'s.

/// 1 DEST (1 OP, CLEAN LP24, LFO 1 → MORPH) less one destination: the bare
/// one-operator voice, chain, pool, an LFO and CLEAN in it.
const BARE: u32 = 513 - DEST_FIRST;
/// The first destination's sum and offset: 1 CUTOFF − 1 OP.
const DEST_FIRST: u32 = 510 - 500;
/// (VEL 7R − VEL 1R) / 6, up: each further destination, outputs' ramps
/// and all (the widest span; VEL 4R's three read 12, VEL 7R's six 37).
const DEST: u32 = 7;
/// VEL VCA − BARE: the VCA's clamp with one plain source.
const VCA_OTHER: u32 = 537 - BARE;
/// 2 VCA − VEL VCA: each further plain source.
const VCA_MORE: u32 = 548 - 537;
/// A VCA − BARE: an ENV of type A on the VCA, the clamp in it.
const VCA_ENV_A: u32 = 556 - BARE;
/// B GLIDE − BARE: type B on the VCA, its costliest steady row.
const VCA_ENV_B: u32 = 658 - BARE;
/// BURST AD − BARE: type B in BURST.
const VCA_BURST: u32 = 722 - BARE;
/// A SLIDE − A VCA: a slot's TIME/RISE/FALL/SHAPE routes, their four
/// destinations in it.
const SLIDE: u32 = 598 - 556;
/// FUNC LFO − 1 DEST.
const FUNC: u32 = 517 - 513;
/// ALGO's table operators and links over 1 OP (ALGO's 509), scaled from
/// their bill: the worst table row over bill, each at the higher of its
/// slope and its top voice: WC (988 − 509) / (883 − 513) = 1.295.
const ALGO_SCALE: f64 = 1.30;
/// A formant or noise operator's charge over a table operator's, the same
/// way, less its tables at `ALGO_SCALE`: FRMT PM's costliest added voice
/// (950 − 509 − 1.30 × 68) / 410 = 0.86; NOIS's (539 − 509) / 35 = 0.86.
const FRMT_SCALE: f64 = 0.87;
const NOIS_SCALE: f64 = 0.86;
/// The filter kinds over CLEAN (SVF 499): 2040 R2, 2040 (EXP), LADDER, SEM;
/// DIRTY and NOTCH2 read under CLEAN.
const K2040_REV2: u32 = 567 - 499;
const K2040_EXP: u32 = 616 - 499;
const LADDER: u32 = 672 - 499;
const SEM: u32 = 530 - 499;
/// A moving filter, CUTOFF stepped every block or routed, over its kind's
/// steady row, the costlier: SVF MOVE − SVF, 2040 SWEEP − 2040 R2, LADDER
/// SWEEP − LADDER, SEM SWEEP − SEM.
const fn moving(k: FilterKind) -> u32 {
    match k {
        FilterKind::Svf => 509 - 499,
        // DIRTY's one loop reads its arrays every block: nothing moving adds.
        FilterKind::Dirty => 0,
        FilterKind::K2040 => 588 - 567,
        FilterKind::Ladder => 696 - 672,
        FilterKind::Sem => 554 - 530,
    }
}
/// FB at ½ over each kind's row: the moving path every block and FB (and
/// CLEAN's open top, ADR 0338).
const fn fb(k: FilterKind) -> u32 {
    match k {
        FilterKind::Svf => 846 - 499,
        FilterKind::Dirty => 577 - 465,
        FilterKind::K2040 => 809 - 616,
        FilterKind::Ladder => 844 - 672,
        FilterKind::Sem => 663 - 530,
    }
}
/// A CUTOFF route sweeping CLEAN LP4 through its open top, over the
/// moving path: ENV TOP − SVF MOVE (the 0.4.1 unit, rev V at 480 MHz,
/// 10b08f49, 12 voices, ADR 0371).
const SWEEP: u32 = 798 - 507;
/// STABILITY ½ over the chip's row, the costliest (2040 STAB − 2040).
const STAB: u32 = 620 - 616;
/// LP24 HOT − SVF: CLEAN's LEVEL clipper driven at LEVEL 1, RES 1.
const LEVEL: u32 = 551 - 499;
/// TAP FREQ − 1 OP less CLEAN's moving path (the filter's, counted
/// there), and TAP VCA − 1 OP. TAP FREQ plays CLEAN, its open top in it
/// (ADR 0338); a tap on another kind is read from it too, erring high.
const TAP_FREQ: u32 = 892 - 500 - (509 - 499);
const TAP_VCA: u32 = 543 - 500;
/// TAP FREQ's open top: TAP FREQ against its bill without it, 901 − 718,
/// up (ADR 0343).
const TAP_OPEN: u32 = 185;
/// The FX slot over 1 OP: FOLD, SOFT LO (SOFT's worst), FUZZ; FOLD TAP.
const FOLD: u32 = 582 - 500;
const SOFT: u32 = 593 - 500;
const FUZZ: u32 = 740 - 500;
const FOLD_TAP: u32 = 685 - 500;
/// A routed slot's ramp: SOFT RT, FOLD RT, FUZZ MOVE less 1 DEST and the
/// type at that P1 (SOFT, FOLD HALF, FUZZ).
const SOFT_RAMP: u32 = 629 - 513 - (587 - 500);
const FOLD_RAMP: u32 = 617 - 513 - (578 - 500);
const FUZZ_RAMP: u32 = 801 - 513 - FUZZ;
/// AMP's gate: LPG RT − A VCA.
const GATE: u32 = 662 - 556;
/// VA NOISE over VA, by KIND.
const fn noise(k: NoiseKind) -> u32 {
    match k {
        NoiseKind::White => 612 - 596,
        NoiseKind::Pink => 634 - 596,
        NoiseKind::Red => 627 - 596,
        NoiseKind::Digital => 624 - 596,
    }
}
/// MODAL's engine bills over its rows: each model's least bill over its
/// worst-block slope (B − W) at ADR 0343's bills, so its engine reads at
/// most its bill less that. STRING: STR+ 651 − 650; BOWED: BOW+ 681 − 681;
/// SYMPATHETIC: SYM+ 1031 − 1027; MODAL: RES 1953 − 989 (0.4's bill).
const fn modal_slack(m: ResonatorMode) -> u32 {
    match m {
        ResonatorMode::String => 651 - 650,
        // BOW+ bills 681 and reads 681.
        ResonatorMode::Bowed => 0,
        ResonatorMode::Sympathetic => 1031 - 1027,
        ResonatorMode::Modal => 1953 - 989,
    }
}
/// VA's WAVE crossing a segment every block: VA WAVE − VA.
const VA_WAVE: u32 = 723 - 596;
/// VA's MODE rows at their top voice, less the 2040 REV2 they play: the
/// voice to CLEAN's equal. MIX the costlier of the ALGO screen's and the
/// ROUTING screen's VA row.
const fn va_core(m: VaMode) -> u32 {
    let top = match m {
        VaMode::Mix => 629,
        VaMode::Sync => 685,
        VaMode::Ring => 647,
        VaMode::Xor => 652,
        VaMode::Bits => 655,
        VaMode::Fm => 745,
        VaMode::Am => 768,
        VaMode::Max => 664,
        VaMode::LoopFm => 635,
        VaMode::SoftSync => 733,
        VaMode::Phase => 686,
    };
    top - K2040_REV2
}

/// The ALGO terms as billed when the rows were read (0.4, 096d58f2), so
/// the model stays the readings' as the bills move: a table operator, a
/// link and FDBK; a FRMT's and a NOIS's charges over a table operator.
const OP: u32 = 60;
const LINK: u32 = 8;
const FEEDBACK: u32 = 1;
const fn frmt_charge(skirt: u8, linked: bool) -> u32 {
    match (skirt == 0, linked) {
        (true, false) => 220 + 40 - OP,
        (false, false) => 230 + 40 - OP,
        (true, true) => 400 + 60 - OP,
        (false, true) => 410 + 60 - OP,
    }
}
const fn nois_charge(linked: bool) -> u32 {
    if linked { 125 - OP } else { 95 - OP }
}
/// The bench's 1 OP (A1, OP1 a table at LEVEL 99): its tables' term.
const ONE_OP_TABLES: u32 = OP;

/// A patch's tables (every priced operator as a table, its links and
/// FDBK) and its FRMT and NOIS charges, at the readings' terms, as
/// `AlgoEngine::cost` counts them.
fn algo_shape(p: &AlgoParams, routed: &[bool; OPS]) -> (u32, u32, u32) {
    use chimera_core::dsp::algo::algorithms::ALGORITHMS;
    use chimera_core::dsp::algo::plan::MAX_EDGES;
    let (a, b) = p.algs();
    let (a, b) = (&ALGORITHMS[a.get() as usize], &ALGORITHMS[b.get() as usize]);
    let linked = p.linked();
    let (mut active, mut tables, mut frmt, mut nois) = (0u8, 0, 0, 0);
    for i in (0..OPS).filter(|&i| p.ops[i].level > 0 || routed[i]) {
        active |= 1 << i;
        tables += OP;
        let kind = p.kinds().get(i);
        match kind {
            OpKind::Formant => frmt += frmt_charge(p.ops[i].skirt, linked.has(i)),
            OpKind::Noise => nois += nois_charge(linked.has(i)),
            OpKind::Table(_) => {}
        }
        if !p.ops[i].feedback.is_off() && !matches!(kind, OpKind::Noise) {
            tables += FEEDBACK;
        }
    }
    let links: u32 = (0..OPS)
        .map(|i| ((a.mods[i] | b.mods[i]) & active).count_ones())
        .sum();
    tables += links.min(MAX_EDGES as u32) * LINK;
    (tables, frmt, nois)
}

/// ALGO's FREQ or Q tap: the filter moves, as a route moves it.
fn shaped(p: &ParamSnapshot) -> bool {
    p.engine() == EngineType::Algo && (p.taps.moving(FixedCol::Freq) || p.taps.moving(FixedCol::Q))
}

/// A CUTOFF or RES route (a FREQ or Q tap's move is in `TAP_FREQ`).
fn filter_moves(m: &ModState) -> bool {
    m.fixed_moves(FixedCol::Freq) || m.fixed_moves(FixedCol::Q)
}

fn moves(m: &ModState, b: BlockRef, q: chimera_core::block::ParamId) -> bool {
    m.moves_addr(ParamAddr::new(b, q))
}

/// The filter as read: its kind over CLEAN, then FB's moving path, or a
/// route's, STABILITY and CLEAN's (or DIRTY's) clipper.
fn filter_model(p: &ParamSnapshot, m: &ModState) -> u32 {
    let f = &p.filter;
    let k = f.kind();
    let still = match k {
        FilterKind::Svf | FilterKind::Dirty => 0,
        FilterKind::K2040 if f.voice == K2040Voice::Rev2 => K2040_REV2,
        FilterKind::K2040 => K2040_EXP,
        FilterKind::Ladder => LADDER,
        FilterKind::Sem => SEM,
    };
    let fb = f.fb != 0.0 || moves(m, BlockRef::Filter, FilterParams::FB);
    let path = if fb {
        self::fb(k)
    } else if filter_moves(m) || shaped(p) {
        moving(k)
    } else {
        0
    };
    // FB's and a tap's rows hold the open top already.
    let sweep = if k == FilterKind::Svf && !fb && !shaped(p) && Voice::sweeps_open_top(p, m) {
        SWEEP
    } else {
        0
    };
    let stab =
        k.has_chip() && (f.stability < 1.0 || moves(m, BlockRef::Filter, FilterParams::STAB));
    let open = f.level > 0.5 || moves(m, BlockRef::Filter, FilterParams::LEVEL);
    // DIRTY has no driven row: its bill.
    let level = match k {
        FilterKind::Svf if open => LEVEL,
        FilterKind::Dirty if open => k.level_cost().0,
        _ => 0,
    };
    still + path + sweep + if stab { STAB } else { 0 } + level
}

/// The pool as read: the VCA's sources, every destination but the VCA,
/// slides and FUNC LFOs.
fn routes_model(p: &ParamSnapshot, m: &ModState) -> u32 {
    let bits = m.routes_into(VCA);
    let mut vca = 0;
    let mut first = true;
    for s in ModSource::ALL
        .iter()
        .filter(|s| bits & (1 << s.index()) != 0)
    {
        let term = match s.env_slot() {
            None => VCA_OTHER,
            Some(slot) => {
                let e = &p.envelopes[slot.index()];
                match e.env_type {
                    EnvType::A => VCA_ENV_A,
                    EnvType::B if e.func.mode == FuncMode::Burst => VCA_BURST,
                    EnvType::B => VCA_ENV_B,
                }
            }
        };
        // The clamp once: each further source its own term less it.
        vca += if first {
            term
        } else {
            term - VCA_OTHER + VCA_MORE
        };
        first = false;
    }
    let fixed = [FixedCol::Freq, FixedCol::Q, FixedCol::Fx]
        .into_iter()
        .filter(|&c| m.fixed_moves(c))
        .count() as u32;
    let reg = (0..m.num_dests()).filter(|&d| m.moves(d)).count() as u32;
    let dests = fixed + reg;
    let dest = if dests == 0 {
        0
    } else {
        DEST_FIRST + (dests - 1) * DEST
    };
    let slides = EnvSlot::ALL
        .iter()
        .filter(|&&slot| {
            [
                EnvParams::TIME,
                EnvParams::RISE,
                EnvParams::FALL,
                EnvParams::SHAPE,
            ]
            .iter()
            .any(|&q| m.routes_into(ParamAddr::new(BlockRef::Env(slot), q)) != 0)
        })
        .count() as u32;
    let func = p
        .lfos
        .iter()
        .filter(|l| l.lfo_type == LfoType::Func)
        .count() as u32;
    vca + dest + slides * SLIDE + func * FUNC
}

/// The FX slot, ALGO's taps and AMP's gate as read.
fn rest_model(p: &ParamSnapshot, m: &ModState) -> u32 {
    let algo = p.engine() == EngineType::Algo;
    let tapped = algo && p.fx.ty() == FxType::Fold && p.taps.moving(FixedCol::Fx);
    let fx = if !Voice::fx_runs(p, m) {
        0
    } else if tapped {
        FOLD_TAP
    } else {
        use chimera_core::dsp::voice_fx::params::VoiceFxParams as X;
        let ramps = [X::P1, X::P2, X::P3, X::MIX]
            .iter()
            .any(|&q| moves(m, BlockRef::VoiceFx, q));
        match p.fx.ty() {
            FxType::Off => 0,
            FxType::Soft => SOFT + if ramps { SOFT_RAMP } else { 0 },
            FxType::Fold => FOLD + if ramps { FOLD_RAMP } else { 0 },
            FxType::Fuzz => FUZZ + if ramps { FUZZ_RAMP } else { 0 },
        }
    };
    let taps = if !algo {
        0
    } else if p.taps.moving(FixedCol::Freq) || p.taps.moving(FixedCol::Q) {
        // TAP FREQ plays CLEAN, its open top in it; another kind has none,
        // and no row reads one tapped: its share is the open top's reading.
        match p.filter.kind() {
            FilterKind::Svf => TAP_FREQ,
            _ => TAP_FREQ - TAP_OPEN,
        }
    } else if p.taps.moving(FixedCol::Vca) {
        TAP_VCA
    } else {
        0
    };
    let gate = p.out.gate.iter().any(|&g| g > 0.0) || moves(m, BlockRef::Out, OutParams::LPG);
    fx + taps + if gate { GATE } else { 0 }
}

/// What the unit read a voice of `s` costs, term by term. MODAL bills its
/// engine at or over its rows already (ADR 0218): its engine is the bill.
fn model(s: &Sound) -> u32 {
    let (p, m) = (&s.params, &s.mod_state);
    let core = match p.engine() {
        EngineType::Algo => {
            let (tables, frmt, nois) = algo_shape(p.algo(), &m.algo_levels_routed());
            let over = f64::from(tables) - f64::from(ONE_OP_TABLES);
            let scaled =
                over * ALGO_SCALE + f64::from(frmt) * FRMT_SCALE + f64::from(nois) * NOIS_SCALE;
            BARE + scaled.ceil() as u32
        }
        EngineType::Va => {
            let nz = p.va().noise > 0.0 || moves(m, BlockRef::Va, VaParams::NOISE);
            let wave = [VaParams::WAVE1, VaParams::WAVE2]
                .iter()
                .any(|&q| moves(m, BlockRef::Va, q));
            va_core(p.va().mode)
                + if nz { noise(p.va().noise_kind) } else { 0 }
                + if wave { VA_WAVE } else { 0 }
        }
        EngineType::Modal => {
            EngineSlot::cost(p, m).0 + Voice::CHAIN_COST.0 + ModRouting::BASE.0
                - modal_slack(p.modal().mode)
        }
        // DRUM's bill is a placeholder until the unit bench (slice 4);
        // PRISM's until its own (PRISM plan Task 9).
        EngineType::Tape | EngineType::Drum | EngineType::Prism => {
            EngineSlot::cost(p, m).0 + Voice::CHAIN_COST.0 + ModRouting::BASE.0
        }
    };
    core + filter_model(p, m) + routes_model(p, m) + rest_model(p, m)
}

/// What the stages a voice of `s` skips save, each the least its row
/// pair read on the 0.4.1 unit (rev V at 480 MHz, 2026-12-14, 901b722b
/// with ADR 0404's rows, 12 voices; the lower of the slopes' and the top
/// voices' difference). Read from the Sound alone, not from the bill's
/// credits. ALGO's rows; VA takes the ENV term (the modulators are the
/// voice's, not the engine's) and MODAL, TAPE and DRUM none.
fn saved(sound: &Sound) -> u32 {
    /// (3 ENV RD − 3 VEL RD) / 3: an ENV slot no route reads (ADR 0373).
    const ENV_UNREAD: u32 = (443 - 368) / 3;
    /// LP4 10K − 1 OP: CLEAN LP4 at rest, fully open (ADR 0374).
    const CLEAN_RESTS: u32 = 402 - 333;
    /// (A16+17 − A16+17 S) / 6, the least of the sine rows' slopes against
    /// their twins (1 OP 21, 6 OP 23): a sine among sines (ADR 0362). The
    /// top voices read alike either way, 151 or more under their bills.
    const SINE: u32 = (766 - 675) / 6;
    /// B GLIDE − B CURVE: type B in ENV mode on the VCA (ADR 0362).
    const B_ENV: u32 = 481 - 447;
    let (params, mods) = (&sound.params, &sound.mod_state);
    let algo = match params.engine() {
        EngineType::Algo => true,
        EngineType::Va => false,
        EngineType::Modal | EngineType::Tape | EngineType::Drum | EngineType::Prism => return 0,
    };
    let read = mods.sources_read();
    let on_vca = mods.routes_into(VCA);
    let slot_bit = |slot: EnvSlot| 1 << ModSource::of_env(slot).index();
    let unread = EnvSlot::ALL
        .into_iter()
        .filter(|&slot| read & slot_bit(slot) == 0)
        .count() as u32;
    if !algo {
        return unread * ENV_UNREAD;
    }
    let filter = &params.filter;
    let fb = filter.fb != 0.0 || moves(mods, BlockRef::Filter, FilterParams::FB);
    let rests = filter.kind() == FilterKind::Svf
        && filter.mode() == FilterMode::Lp24
        && filter.cutoff >= 20_000.0
        && !(fb || filter_moves(mods) || shaped(params));
    let b_envs = EnvSlot::ALL
        .into_iter()
        .filter(|&slot| on_vca & slot_bit(slot) != 0)
        .filter(|&slot| {
            let env = &params.envelopes[slot.index()];
            env.env_type == EnvType::B && env.func.mode == FuncMode::Env
        })
        .count() as u32;
    let routed = mods.algo_levels_routed();
    let sounding: Vec<OpKind> = (0..OPS)
        .filter(|&op| params.algo().ops[op].level > 0 || routed[op])
        .map(|op| params.algo().kinds().get(op))
        .collect();
    let sine = OpKind::Table(chimera_core::dsp::algo::waves::WaveId::W1);
    // The one-table loop never runs under a fast pitch route's ramps.
    let ramped = chimera_core::dsp::engines::pitch_ramps(mods);
    let sines = if !ramped && sounding.iter().all(|&kind| kind == sine) {
        sounding.len() as u32
    } else {
        0
    };
    unread * ENV_UNREAD + if rests { CLEAN_RESTS } else { 0 } + b_envs * B_ENV + sines * SINE
}

/// What a VA voice at the top note bills over its lowest notes' (ADR
/// 0405); nothing on another engine.
fn va_climb(sound: &Sound) -> u32 {
    if sound.params.engine() != EngineType::Va {
        return 0;
    }
    let top = chimera_core::MidiNote::new(127).unwrap();
    Voice::high_note_extra(&sound.params, &sound.mod_state, 0, 0, top, 1.0).0
}

/// Voices of `bill` a sample on rev V beside the bus with `on` awake, the
/// control reserve and one Part's first voice (QUAD, no ORBIT): the pool
/// caps it.
fn voices(bill: u32, on: FxSet) -> (u32, u32) {
    let room = SampleBudget::for_cpu(CPU_HZ_REV_V).as_cost().0
        - bus_cost(on).0
        - chimera_core::budget::CONTROL_RESERVE.0
        - chimera_core::budget::PART_FIRST.0;
    let n = room / bill;
    (n.min(MAX_VOICES as u32), n)
}

fn factory() -> Vec<(String, Sound)> {
    let dir = Path::new(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../tools/factory-sounds"
    ));
    build::sounds(dir, None)
        .unwrap()
        .iter()
        .map(|s| (s.name.as_str().to_string(), source::to_sound(s).unwrap()))
        .collect()
}

/// Sounds the model reads over their bill, each with the margin it may
/// not fall under: NYLON, 1 under on its routes (ADR 0343). VOWEL BUZZ and
/// THROAT SING (a 2040 tapped and routed, read from CLEAN's tap row, ADR
/// 0262) closed with the ENV slots they leave unread (ADR 0404). A bill
/// cut that widens one fails here; closing one moves it out.
const KNOWN_UNDER: &[(&str, i64)] = &[("NYLON", -1)];

#[test]
fn every_factory_sound_is_billed_at_or_over_its_reading() {
    let mut under = Vec::new();
    for (name, s) in factory() {
        let low = Voice::cost(&s.params, &s.mod_state).0;
        let bill = low + va_climb(&s);
        let read = model(&s) - saved(&s);
        let margin = i64::from(bill) - i64::from(read);
        let (v, room) = voices(low, FxSet::ALL);
        // The effects its own sends wake, and none (ADR 0361).
        let own = Fx::ALL
            .into_iter()
            .zip(&s.params.out.sends)
            .fold(FxSet::EMPTY, |set, (fx, send)| {
                set.with_if(fx, send.get() > 0.0)
            });
        let ((sent, _), (asleep, _)) = (voices(low, own), voices(low, FxSet::EMPTY));
        let (top, _) = voices(bill, FxSet::ALL);
        println!(
            "BILL\t{name}\t{:?}\tbill {bill}\tmodel {read}\tmargin {margin}\tvoices {v} ({room} by room), {sent} its sends alone, {asleep} effects off, {top} at its top note",
            s.params.engine(),
        );
        let floor = KNOWN_UNDER.iter().find(|k| k.0 == name).map_or(0, |k| k.1);
        if margin < floor {
            under.push(format!(
                "{name}: bill {bill}, model {read}, margin {margin} under {floor}"
            ));
        }
    }
    assert!(
        under.is_empty(),
        "billed under the unit's reading:\n{}",
        under.join("\n")
    );
}

/// A pinned gap is a factory Sound still under its model: one that has
/// closed (margin 0 or more) comes off the list.
#[test]
fn every_known_gap_is_still_open() {
    let all = factory();
    for (k, floor) in KNOWN_UNDER {
        assert!(*floor < 0, "{k}: pinned at {floor}");
        let (_, s) = all
            .iter()
            .find(|(n, _)| n == k)
            .unwrap_or_else(|| panic!("{k}: no such Sound"));
        let bill = Voice::cost(&s.params, &s.mod_state).0 + va_climb(s);
        let margin = i64::from(bill) - i64::from(model(s) - saved(s));
        assert!(
            margin < 0,
            "{k}: margin {margin}, closed: take it off KNOWN_UNDER"
        );
    }
}

/// NOIS's term bills at or over its reading (ADR 0343; ADR 0262 left it
/// 2 and 9 short): its charge over a table operator at `NOIS_SCALE`, the
/// table operator it replaces at `ALGO_SCALE`.
#[test]
fn nois_term_covers_its_reading() {
    use chimera_core::dsp::algo::engine::AlgoEngine;
    for linked in [false, true] {
        let read = f64::from(OP) * ALGO_SCALE + f64::from(nois_charge(linked)) * NOIS_SCALE;
        let bill = AlgoEngine::nois_cost(linked);
        assert!(
            f64::from(bill) >= read,
            "linked {linked}: bill {bill}, read {read}"
        );
    }
}

/// Each model's costliest first voice over its worst slope on the 0.4 rows
/// (W1 − W0 − W, ADR 0343), the knob-move rows of ADR 0262 point 4 left
/// out: ALGO's CLEAN MOVE, VA's NZ RED, MODAL's by model; TAPE and DRUM
/// unread (`None`).
fn first_read(params: &ParamSnapshot) -> Option<u32> {
    Some(match params.engine() {
        EngineType::Algo => 277,
        EngineType::Va => 221,
        EngineType::Modal => match params.modal().mode {
            ResonatorMode::String => 191,
            ResonatorMode::Bowed => 241,
            ResonatorMode::Sympathetic => 166,
            ResonatorMode::Modal => 371,
        },
        // Unread: the bench's rows don't cover them.
        EngineType::Tape | EngineType::Drum | EngineType::Prism => return None,
    })
}

/// A Part's first voice bills its fixed overhead (`PART_FIRST`) and its
/// model's extra (`EngineSlot::first_voice`): at or over its reading.
#[test]
fn every_factory_sounds_first_voice_is_billed_at_or_over_its_reading() {
    use chimera_core::budget::PART_FIRST;
    for (name, sound) in factory() {
        let Some(read) = first_read(&sound.params) else {
            continue;
        };
        let billed = PART_FIRST.0 + EngineSlot::first_voice(&sound.params).0;
        assert!(
            billed >= read,
            "{name}: first voice billed {billed}, read {read}"
        );
    }
}

/// 1 OP (A1, OP1 a table at LEVEL 99) as the bench's routing rows play it.
fn one_op() -> ParamSnapshot {
    let mut params = ParamSnapshot::for_engine(EngineType::Algo);
    for (idx, op) in params
        .algo_mut()
        .expect("an ALGO Sound")
        .ops
        .iter_mut()
        .enumerate()
    {
        op.level = if idx == 0 { 99 } else { 0 };
    }
    params
}

/// The bench's quiet destinations, in its order.
fn quiet_dests() -> [ParamAddr; 7] {
    use chimera_core::dsp::algo::params::AlgoParams;
    let out = |id| ParamAddr::new(BlockRef::Out, id);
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

fn matrix(routes: &[(ModSource, ParamAddr, i8)]) -> ModState {
    let mut mods = ModState::with_sources(chimera_core::modulation::MAX_MOD_SOURCES);
    for &(source, addr, amount) in routes {
        mods.set_route_addr(source.index(), addr, amount);
    }
    mods
}

/// The routing rows the credits reach, billed at or over their readings
/// on the 0.4.1 unit (rev V at 480 MHz, 2026-12-14, 901b722b with ADR
/// 0404's rows, 12 voices: the higher of the worst slope and the top
/// voice). 3 LFO, VEL 4R and VEL 7R read 25 and 15 over their bills at ADR
/// 0343; they closed when ADR 0373 stopped the modulators no route reads.
#[test]
fn routing_rows_are_billed_at_or_over_their_readings() {
    let dests = quiet_dests();
    let on_three = |sources: [ModSource; 3]| {
        matrix(&[
            (sources[0], dests[0], 32),
            (sources[1], dests[1], 32),
            (sources[2], dests[2], 32),
        ])
    };
    let lfos = matrix(&[
        (ModSource::Lfo1, dests[0], 127),
        (ModSource::Lfo2, dests[1], 64),
        (ModSource::Lfo3, dests[2], 64),
    ]);
    let vel = |count: usize| {
        let mut routes = vec![(ModSource::Env2, VCA, 127)];
        routes.extend(
            dests[..count]
                .iter()
                .map(|&dest| (ModSource::Vel, dest, 32)),
        );
        matrix(&routes)
    };
    let none = || matrix(&[]);
    let with = |edit: fn(&mut ParamSnapshot)| {
        let mut params = one_op();
        edit(&mut params);
        params
    };
    let rows = [
        ("1 OP", one_op(), none(), 333),
        (
            "1 DEST",
            one_op(),
            matrix(&[(ModSource::Lfo1, dests[0], 127)]),
            349,
        ),
        ("3 VEL RD", one_op(), on_three([ModSource::Vel; 3]), 368),
        (
            "3 ENV RD",
            one_op(),
            on_three([ModSource::Env1, ModSource::Env2, ModSource::Env3]),
            444,
        ),
        ("3 LFO", one_op(), lfos, 411),
        ("A VCA", one_op(), vel(0), 401),
        ("VEL 1R", one_op(), vel(1), 416),
        ("VEL 4R", one_op(), vel(4), 450),
        ("VEL 7R", one_op(), vel(7), 451),
        ("LP4 10K", with(|p| p.filter.cutoff = 10_000.0), none(), 402),
        (
            "LADDER",
            with(|p| p.filter.set_kind(FilterKind::Ladder)),
            none(),
            584,
        ),
        (
            "SEM",
            with(|p| p.filter.set_kind(FilterKind::Sem)),
            none(),
            449,
        ),
    ];
    for (row, params, mods, read) in rows {
        let bill = Voice::cost(&params, &mods).0;
        println!(
            "ROW\t{row}\tbill {bill}\tread {read}\tover {}",
            i64::from(bill) - i64::from(read)
        );
        assert!(bill >= read, "{row}: billed {bill}, read {read}");
    }
}

/// `VA MODE`'s readings from notes 48, 72, 96, 108 and 116: SYNC, RING,
/// XOR, BITS, FM, AM, MAX, LOOPFM, SOFT SYNC, PHASE.
const VA_ROWS: [[u32; 5]; 10] = [
    [554, 566, 582, 614, 643],
    [589, 570, 593, 609, 643],
    [569, 592, 591, 615, 649],
    [564, 571, 605, 614, 646],
    [604, 601, 641, 678, 685],
    [607, 616, 652, 682, 705],
    [582, 570, 587, 612, 648],
    [546, 553, 556, 562, 566],
    [570, 585, 630, 655, 704],
    [597, 615, 641, 692, 699],
];

/// VA's MODEs by their note (ADR 0405): off WAVE's anchors at AMOUNT 1,
/// twelve voices a semitone apart from each low note, billed at the
/// row's top note at or over its reading (the ROUTING bench's `VA MODE`
/// pages, as the rows above; MIX the ALGO bench's `VA OFF NOTE`).
#[test]
fn va_rows_are_billed_at_or_over_their_readings_by_note() {
    use VaMode::{Am, Bits, Fm, LoopFm, Max, Mix, Phase, Ring, SoftSync, Sync, Xor};
    const LOWS: [u8; 5] = [48, 72, 96, 108, 116];
    let rows = [
        (Mix, [549, 568, 576, 610, 625]),
        (Sync, VA_ROWS[0]),
        (Ring, VA_ROWS[1]),
        (Xor, VA_ROWS[2]),
        (Bits, VA_ROWS[3]),
        (Fm, VA_ROWS[4]),
        (Am, VA_ROWS[5]),
        (Max, VA_ROWS[6]),
        (LoopFm, VA_ROWS[7]),
        (SoftSync, VA_ROWS[8]),
        (Phase, VA_ROWS[9]),
    ];
    let none = matrix(&[]);
    for (mode, reads) in rows {
        // The bench's row: the slave a fifth up in the SYNCs.
        let mut params = ParamSnapshot::for_engine(EngineType::Va);
        let settings = params.va_mut().expect("a VA Sound");
        (settings.mode, settings.amount) = (mode, 1.0);
        if matches!(mode, Sync | SoftSync) {
            params.va_mut().expect("a VA Sound").coarse[1] = 7;
        }
        for (low, read) in LOWS.into_iter().zip(reads) {
            let top = chimera_core::MidiNote::new(low + 11).unwrap();
            let climb = Voice::high_note_extra(&params, &none, 0, 0, top, 1.0);
            let bill = Voice::cost(&params, &none).0 + climb.0;
            assert!(
                bill >= read,
                "{mode:?} from {low}: billed {bill}, read {read}"
            );
        }
    }
}
