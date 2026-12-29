// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! Factory Sounds sound as they did before ADR 0049: its norm moves them,
//! and each one's data compensates (carrier LEVELs in whole steps ahead of
//! the SVF, then VOLUME; SQR BASS's LEVEL and DRIVE). The reference is
//! every eighth block's RMS of the golden harness's render at 937b89f
//! (origin/main before private #188/#189), taken again through ADR 0060's voice DC
//! blocker at Task 17: with the blocker off, each of these renders matched
//! 937b89f's within 1e-5. MORPH PAD's row is 937b89f's (private #192).

mod common;
use chimera_core::dsp::fx_bus::FxBus;
use chimera_core::factory::factory_sound;
use chimera_core::hw::SampleBudget;
use chimera_core::instrument::{AudioShared, DacBlocks, Instrument};
use chimera_core::note_queue::{NoteEvent, NoteKind};
use chimera_core::params::EngineType;
use chimera_core::preset::Sound;
use chimera_core::scope::ScopeWriter;
use chimera_core::source_table::GateView;
use chimera_core::{MidiNote, Velocity};
use chimera_hal::{BLOCK_SIZE, SAMPLE_RATE};
use common::Rig;
use common::sweep::{BPS, lufs};
use common::tape::{OneSource, held_plain};
use common::{Case, render_case, scope_writer};

/// The factory Sounds before the formant demos joined the bank.
const V1_FACTORY: usize = 8;

const OLD_RMS: [[f32; 50]; V1_FACTORY] = [
    [
        2.1380855e-1,
        2.4835792e-1,
        3.4522408e-1,
        3.1386667e-1,
        3.0331495e-1,
        3.0947098e-1,
        1.9404732e-1,
        3.3002678e-1,
        3.0229113e-1,
        2.4953894e-1,
        1.8475074e-1,
        1.353636e-1,
        2.6040182e-1,
        2.5659615e-1,
        1.725733e-1,
        1.07744016e-1,
        1.15975484e-1,
        2.1541972e-1,
        2.1273306e-1,
        1.180727e-1,
        7.551632e-2,
        1.10710755e-1,
        1.8120702e-1,
        1.7290856e-1,
        8.21251e-2,
        6.7112565e-2,
        3.604956e-2,
        1.6683595e-2,
        5.440351e-3,
        5.919311e-4,
        2.6431534e-4,
        2.40441e-4,
        1.3404082e-5,
        0e0,
        0e0,
        0e0,
        0e0,
        0e0,
        0e0,
        0e0,
        0e0,
        0e0,
        0e0,
        0e0,
        0e0,
        0e0,
        0e0,
        0e0,
        0e0,
        0e0,
    ],
    [
        3.9234626e-1,
        3.6214617e-1,
        4.2219463e-1,
        2.4269313e-1,
        3.5590488e-1,
        3.8025162e-1,
        3.559677e-1,
        3.9075118e-1,
        2.2648126e-1,
        3.869593e-1,
        3.432635e-1,
        3.6150455e-1,
        3.4685338e-1,
        2.408763e-1,
        3.8952115e-1,
        3.0839258e-1,
        3.6880887e-1,
        2.956547e-1,
        2.7306432e-1,
        3.68646e-1,
        2.8533584e-1,
        3.6562368e-1,
        2.4756871e-1,
        3.047972e-1,
        3.325642e-1,
        2.7328405e-1,
        1.9862948e-1,
        7.6800205e-2,
        6.5095246e-2,
        3.1444546e-2,
        1.864038e-2,
        1.2321358e-2,
        5.1865447e-3,
        4.355363e-3,
        1.8039382e-3,
        1.3195673e-3,
        7.2327204e-4,
        3.6862984e-4,
        2.7856234e-4,
        1.0945151e-4,
        8.9745765e-5,
        4.1080453e-5,
        0e0,
        0e0,
        0e0,
        0e0,
        0e0,
        0e0,
        0e0,
        0e0,
    ],
    [
        2.02266e-2,
        2.810225e-1,
        4.1025668e-1,
        2.883778e-1,
        2.3834796e-1,
        2.874191e-1,
        3.0200005e-1,
        2.1196055e-1,
        1.7562467e-1,
        1.9754648e-1,
        2.96384e-1,
        2.6802292e-1,
        1.5026258e-1,
        1.461437e-1,
        1.6404496e-1,
        2.8160834e-1,
        2.1791576e-1,
        1.17339715e-1,
        1.1692728e-1,
        2.0739853e-1,
        2.6961356e-1,
        1.6528025e-1,
        1.15775675e-1,
        1.03840105e-1,
        2.045496e-1,
        2.613904e-1,
        1.0805814e-1,
        3.9783232e-2,
        1.0182691e-1,
        1.1315846e-1,
        8.602958e-2,
        6.1792225e-2,
        2.8972387e-2,
        4.113738e-2,
        2.542643e-2,
        2.2554157e-2,
        1.5652087e-2,
        1.0055144e-2,
        1.0560478e-2,
        5.681628e-3,
        6.018112e-3,
        3.6174073e-3,
        2.975552e-3,
        2.5341157e-3,
        1.4482426e-3,
        1.560928e-3,
        8.32318e-4,
        8.3644973e-4,
        5.8428466e-4,
        4.036089e-4,
    ],
    [
        3.5970047e-1,
        3.4183103e-1,
        3.6006203e-1,
        3.2171056e-1,
        3.975124e-1,
        2.4648431e-1,
        3.7539527e-1,
        2.9986122e-1,
        3.4784466e-1,
        2.6914996e-1,
        3.9298347e-1,
        3.1719404e-1,
        2.9151767e-1,
        3.2565182e-1,
        3.1853935e-1,
        3.0134192e-1,
        2.7221546e-1,
        3.2845852e-1,
        2.8368178e-1,
        3.3494514e-1,
        3.7257484e-1,
        2.9607636e-1,
        3.301876e-1,
        3.1660023e-1,
        2.3806009e-1,
        2.9757056e-1,
        2.4865183e-1,
        2.3363453e-1,
        1.9093135e-1,
        2.653331e-1,
        1.7640464e-1,
        1.5883014e-1,
        1.5102938e-1,
        1.7807963e-1,
        1.0821113e-1,
        1.5816136e-1,
        1.3677801e-1,
        1.2907651e-1,
        1.4714421e-1,
        1.2399916e-1,
        1.23084985e-1,
        9.152095e-2,
        9.6982725e-2,
        7.71506e-2,
        6.6467635e-2,
        7.790263e-2,
        6.0455598e-2,
        7.129087e-2,
        7.2388686e-2,
        6.5550156e-2,
    ],
    [
        1.898297e-1,
        1.1823082e-1,
        2.9184076e-1,
        4.012508e-1,
        3.279981e-1,
        1.6717821e-1,
        1.3480534e-1,
        3.2152554e-1,
        3.7155253e-1,
        3.0953535e-1,
        1.4385357e-1,
        1.574389e-1,
        3.1164622e-1,
        3.364297e-1,
        2.8886345e-1,
        1.2391599e-1,
        1.8372282e-1,
        2.9274818e-1,
        2.93306e-1,
        2.647633e-1,
        1.1009121e-1,
        2.1222396e-1,
        2.717334e-1,
        2.3885344e-1,
        2.3687918e-1,
        1.0207229e-1,
        1.3794962e-1,
        7.908637e-2,
        4.1475683e-2,
        2.2163237e-2,
        6.9629094e-3,
        9.323266e-3,
        4.4850186e-3,
        2.4806594e-3,
        1.2399845e-3,
        5.071361e-4,
        5.7225843e-4,
        2.4205167e-4,
        1.482564e-4,
        6.902607e-5,
        3.772596e-5,
        3.483985e-5,
        0e0,
        0e0,
        0e0,
        0e0,
        0e0,
        0e0,
        0e0,
        0e0,
    ],
    [
        5.0410527e-1,
        6.5112066e-1,
        7.867469e-1,
        7.664713e-1,
        7.41829e-1,
        5.925302e-1,
        7.086336e-1,
        7.527495e-1,
        7.5865084e-1,
        6.547602e-1,
        5.8032745e-1,
        7.099642e-1,
        7.265142e-1,
        7.4424267e-1,
        6.0937804e-1,
        5.640424e-1,
        6.857273e-1,
        6.9699454e-1,
        7.060013e-1,
        5.590405e-1,
        5.6584805e-1,
        6.5329516e-1,
        6.611076e-1,
        6.697464e-1,
        5.3762263e-1,
        5.6982374e-1,
        2.6109886e-1,
        9.164409e-2,
        2.9697724e-2,
        8.308653e-3,
        3.016186e-3,
        1.2817822e-3,
        2.7297318e-4,
        0e0,
        0e0,
        0e0,
        0e0,
        0e0,
        0e0,
        0e0,
        0e0,
        0e0,
        0e0,
        0e0,
        0e0,
        0e0,
        0e0,
        0e0,
        0e0,
        0e0,
    ],
    // MORPH PAD at 937b89f, kept: private #192.
    [
        5.27846e-4,
        1.0683838e-2,
        1.8057385e-2,
        1.8176895e-2,
        3.8353473e-2,
        6.3182e-2,
        7.430803e-2,
        6.277944e-2,
        5.7830237e-2,
        1.01752765e-1,
        1.4294194e-1,
        1.331128e-1,
        7.855874e-2,
        7.769265e-2,
        1.4638416e-1,
        1.8646537e-1,
        1.4408259e-1,
        7.7417076e-2,
        8.178594e-2,
        1.4034936e-1,
        1.7736214e-1,
        1.1498417e-1,
        8.665826e-2,
        9.303578e-2,
        1.5750964e-1,
        1.5751997e-1,
        9.043639e-2,
        7.89533e-2,
        1.0352835e-1,
        1.4505382e-1,
        1.1931222e-1,
        7.078634e-2,
        6.2095374e-2,
        9.812555e-2,
        1.10549e-1,
        9.1917865e-2,
        5.2574236e-2,
        5.2368533e-2,
        7.378041e-2,
        7.65256e-2,
        6.2169243e-2,
        3.747811e-2,
        4.305173e-2,
        5.106987e-2,
        5.0411142e-2,
        3.911141e-2,
        2.5964292e-2,
        3.3938464e-2,
        3.6515653e-2,
        3.260382e-2,
    ],
    [
        1.5416174e-1,
        1.4627007e-1,
        1.2559047e-1,
        1.3351244e-1,
        1.7978446e-1,
        1.6992179e-1,
        1.3799685e-1,
        1.0099025e-1,
        1.2412664e-1,
        1.6127066e-1,
        1.6664907e-1,
        1.1744669e-1,
        9.6319206e-2,
        1.0672582e-1,
        1.448023e-1,
        1.5738748e-1,
        1.1345026e-1,
        8.8735595e-2,
        9.083497e-2,
        1.2792826e-1,
        1.4002994e-1,
        8.382166e-2,
        7.342678e-2,
        8.5259564e-2,
        1.2335663e-1,
        1.2693955e-1,
        9.633213e-2,
        4.4237215e-2,
        1.729686e-2,
        1.52635155e-2,
        2.4231046e-2,
        1.7291447e-2,
        7.3277457e-3,
        2.7883153e-3,
        3.5011745e-3,
        3.518581e-3,
        2.3825716e-3,
        1.3219612e-3,
        8.6493697e-4,
        7.380089e-4,
        5.828364e-4,
        3.9737436e-4,
        0e0,
        0e0,
        0e0,
        0e0,
        0e0,
        0e0,
        0e0,
        0e0,
    ],
];

fn block_rms(out: &[f32]) -> Vec<f32> {
    out.chunks(64)
        .step_by(8)
        .map(|b| (b.iter().map(|&x| x as f64 * x as f64).sum::<f64>() / 64.0).sqrt() as f32)
        .collect()
}

/// Sounds whose data can't restore the old render exactly (private #192): the
/// largest per-block change allowed, in dB, just above the measured one.
/// MORPH PAD only, over this harness's first 0.53 s of its sweep (1.06 dB,
/// 1.12 through ADR 0060's blocker); `morph_pad_over_its_whole_lfo_sweep`
/// bounds the whole of it.
/// SQR BASS: the filter's C1 `saturate` (ADR 0063) no longer clips its
/// resonant state at 1, 0.55 dB at most. The rest: CLEAN's ACCURATE tan
/// and exact divides (private #57) move the cutoff a little, 0.09 dB at most.
/// CLEAN's k law (ADR 0096) gives RES a little more `k` swing: 4 (RES 0.3)
/// 0.065 dB, 5 (SQR BASS, RES 0.4) 0.73; the others' RES 0 moves k from
/// 2.01 to 2, within their old allowances. CLEAN LP4 fully open (ADR 0327)
/// passes their top: 0 0.2 dB, 1 0.15, 2 0.46, 3 0.36, 7 0.4.
const KNOWN: [(usize, f32); V1_FACTORY] = [
    (0, 0.2),
    (1, 0.15),
    (2, 0.46),
    (3, 0.36),
    (4, 0.07),
    (5, 0.74),
    (6, 1.15),
    (7, 0.4),
];

#[test]
fn factory_sounds_render_as_before_the_new_norm() {
    for (i, old) in OLD_RMS.iter().enumerate() {
        let now = block_rms(&render_case(Case::Factory(i as u8)));
        let known = KNOWN.iter().find(|k| k.0 == i).map(|k| k.1);
        for (k, (a, b)) in now.iter().zip(old).enumerate() {
            match known {
                None => assert!(
                    (a - b).abs() <= 1e-5,
                    "factory {i} block {}: {a} vs {b}",
                    8 * k
                ),
                Some(db) if *b > 1e-4 => {
                    let d = (20.0 * (a / b).log10()).abs();
                    assert!(d <= db, "factory {i} block {}: {d} dB", 8 * k);
                }
                Some(_) => assert!((a - b).abs() <= 1e-4, "factory {i} block {}", 8 * k),
            }
        }
    }
}

/// MORPH PAD held for 3840 blocks (5.1 s): LFO 1 at 0.2 Hz sweeps MORPH
/// 40 ± 40 once. Every 32nd block's RMS at 937b89f.
const PAD_OLD_RMS: [f32; 120] = [
    4.8131473e-2,
    1.0301667e-1,
    1.1276606e-1,
    8.025646e-2,
    7.3838495e-2,
    1.2526001e-1,
    1.632081e-1,
    1.583226e-1,
    1.1326131e-1,
    6.8743594e-2,
    6.77427e-2,
    8.928609e-2,
    1.327384e-1,
    1.4499006e-1,
    1.0113658e-1,
    5.078941e-2,
    4.9340937e-2,
    5.1424924e-2,
    1.048845e-1,
    1.2277842e-1,
    8.840446e-2,
    4.1471407e-2,
    4.0106736e-2,
    4.535565e-2,
    8.37062e-2,
    1.0329095e-1,
    8.0515824e-2,
    4.4275e-2,
    4.3296624e-2,
    4.566457e-2,
    8.274403e-2,
    1.0239413e-1,
    7.979029e-2,
    4.475513e-2,
    4.0855497e-2,
    4.2172205e-2,
    9.146881e-2,
    1.2012152e-1,
    1.0165167e-1,
    4.8094787e-2,
    4.7282316e-2,
    4.8430786e-2,
    1.0053945e-1,
    1.4357643e-1,
    1.3073437e-1,
    8.6166635e-2,
    6.612656e-2,
    6.556197e-2,
    1.09867565e-1,
    1.5514813e-1,
    1.6084184e-1,
    1.2355238e-1,
    7.543961e-2,
    7.8094065e-2,
    1.1767399e-1,
    1.709024e-1,
    1.8968394e-1,
    1.5347375e-1,
    9.161724e-2,
    8.954249e-2,
    1.2511513e-1,
    1.7865513e-1,
    2.039419e-1,
    1.7220467e-1,
    1.1188728e-1,
    9.285282e-2,
    1.2259225e-1,
    1.7076296e-1,
    1.9510551e-1,
    1.6373128e-1,
    1.1314e-1,
    8.078446e-2,
    1.0318177e-1,
    1.5416571e-1,
    1.7305474e-1,
    1.4417794e-1,
    1.0362775e-1,
    6.0823236e-2,
    7.892019e-2,
    1.3448557e-1,
    1.5219827e-1,
    1.3177598e-1,
    9.753226e-2,
    4.8241206e-2,
    6.1097562e-2,
    1.1885717e-1,
    1.410364e-1,
    1.3261859e-1,
    1.0346143e-1,
    5.099165e-2,
    5.4205485e-2,
    1.1172779e-1,
    1.4085798e-1,
    1.4571238e-1,
    1.2222345e-1,
    6.747993e-2,
    6.1005585e-2,
    1.1435016e-1,
    1.5043916e-1,
    1.6811658e-1,
    1.4772e-1,
    9.188909e-2,
    7.846897e-2,
    1.2167929e-1,
    1.6546977e-1,
    1.9209032e-1,
    1.680533e-1,
    1.12580836e-1,
    9.203938e-2,
    1.2135799e-1,
    1.7443244e-1,
    2.0429465e-1,
    1.6925205e-1,
    1.1613819e-1,
    9.082187e-2,
    1.0368175e-1,
    1.6606511e-1,
    1.9574153e-1,
    1.5616623e-1,
    1.0647763e-1,
];

fn pad_sweep() -> Vec<f32> {
    let s = factory_sound(6).unwrap();
    let mut v = Rig::new(SAMPLE_RATE);
    v.note_on(
        MidiNote::new(60).unwrap(),
        Velocity::new(100).unwrap(),
        &s.params,
    );
    let mut blk = [0.0f32; BLOCK_SIZE];
    let mut r = Vec::new();
    for b in 0..3840 {
        v.render(&mut blk, &s.params, &s.mod_state);
        if b % 32 == 31 {
            r.push((blk.iter().map(|&x| x as f64 * x as f64).sum::<f64>() / 64.0).sqrt() as f32);
        }
    }
    r
}

/// MORPH PAD, accepted by ear (private #192): the old scale followed MORPH (six
/// carriers at A1, one at A17) and ADR 0049's does not, so over the whole
/// sweep it plays within PAD_DB of before: louder towards A1 (MORPH 0),
/// quieter towards A17 (MORPH 80). ADR 0060's blocker adds up to 0.07 dB
/// at the loud end (1.35 before).
const PAD_DB: (f32, f32) = (-1.95, 1.45);

#[test]
fn morph_pad_over_its_whole_lfo_sweep() {
    let db: Vec<f32> = pad_sweep()
        .iter()
        .zip(&PAD_OLD_RMS)
        .map(|(a, b)| 20.0 * (a / b).log10())
        .collect();
    let (lo, hi) = db
        .iter()
        .fold((f32::MAX, f32::MIN), |(l, h), &d| (l.min(d), h.max(d)));
    assert!(lo >= PAD_DB.0 && hi <= PAD_DB.1, "{lo:.3}..{hi:.3} dB");
    // The sweep reaches both ends: the bound is met, not idle.
    assert!(
        lo < PAD_DB.0 + 0.1 && hi > PAD_DB.1 - 0.1,
        "{lo:.3}..{hi:.3} dB"
    );
}

/// TAPE's reference source (TAPE spec § 9, Task 19): MORPH KEYS' C4 at
/// velocity 100, 0.75 s of P1 as `(L + R)/2`, its peak at −0.5 dBFS as the
/// importer leaves every source; held at 48 kHz, root C4. The factory set's
/// `KEYS C4` is this render through the importer: a sustained tone near the
/// set's median crest, where ALGO INIT's sine sits 8 dB over it.
fn reference_source() -> Vec<u8> {
    let mut r = TapeRig::new(None);
    let keys = (0..V1_FACTORY)
        .filter_map(factory_sound)
        .find(|s| s.name.as_str() == "MORPH KEYS")
        .unwrap();
    *r.shared.parts[0].params = keys.params;
    *r.shared.parts[0].mod_state = keys.mod_state;
    let mut x = Vec::new();
    for b in 0..BPS * 3 / 4 {
        x.extend(r.block(b == 0).chunks(2).map(|f| 0.5 * (f[0] + f[1])));
    }
    let peak = x.iter().fold(0f32, |m, v| m.max(v.abs()));
    let g = 10f32.powf(-0.5 / 20.0) / peak;
    x.iter_mut().for_each(|v| *v *= g);
    held_plain(&x, 48_000)
}

/// P1 over `BPS` blocks from a note at C4, velocity 100: ADR 0063's
/// measure, `level`'s window.
struct TapeRig {
    inst: Box<Instrument>,
    fx: Box<FxBus>,
    dac: Box<DacBlocks>,
    scope: ScopeWriter,
    shared: Box<AudioShared>,
    src: Option<OneSource>,
}

impl TapeRig {
    fn new(src: Option<OneSource>) -> TapeRig {
        TapeRig {
            inst: Box::new(Instrument::new(
                SAMPLE_RATE,
                SampleBudget::for_cpu(u32::MAX),
            )),
            fx: Box::new(FxBus::new()),
            dac: Box::new(DacBlocks::new()),
            scope: scope_writer(),
            shared: Box::default(),
            src,
        }
    }

    /// One block, with the note's onset if `on`: P1's interleaved pair.
    fn block(&mut self, on: bool) -> Vec<f32> {
        let ev = NoteEvent {
            channel: self.shared.parts[0].mix.channel,
            note: MidiNote::new(60).unwrap(),
            kind: NoteKind::On(Velocity::new(100).unwrap()),
        };
        let empty = GateView::empty();
        let view = self.src.as_mut().map(|s| s.view());
        let v = view.as_ref().unwrap_or(&empty);
        if on {
            self.inst.handle_with(ev, &self.shared, v);
        }
        self.inst.render_with(
            &mut self.fx,
            &mut self.dac,
            &self.shared,
            &mut self.scope,
            v,
        );
        self.dac.out()[0].to_vec()
    }

    fn lufs(&mut self) -> f32 {
        let mut p1 = Vec::new();
        for b in 0..=BPS {
            let x = self.block(b == 0);
            if b > 0 {
                p1.extend(x);
            }
        }
        lufs(&p1)
    }
}

/// ADR 0063 for TAPE (Task 19): TAPE INIT on the reference source sits at
/// the factory median, ALGO INIT's C4, within ±0.25 dB, by TAPE's
/// `out_gain`.
#[test]
fn tape_init_on_the_reference_sits_at_the_median() {
    let mut algo = TapeRig::new(None);
    *algo.shared.parts[0].params = Sound::init(EngineType::Algo).params;
    let median = algo.lufs();
    let one = OneSource::new(&reference_source());
    let id = one.id;
    let mut tape = TapeRig::new(Some(one));
    let s = Sound::init(EngineType::Tape);
    *tape.shared.parts[0].params = s.params;
    tape.shared.parts[0]
        .params
        .tape_mut()
        .expect("a TAPE Sound")
        .period = 48_000.0 / 261.625_58;
    // The whole reference looped, as Task 19 calibrated: INIT's LENGTH 0.8
    // (ADR 0180) would loop its louder attack.
    tape.shared.parts[0]
        .params
        .tape_mut()
        .expect("a TAPE Sound")
        .size = 1.0;
    *tape.shared.parts[0].mod_state = s.mod_state;
    tape.shared.parts[0].source = Some(id);
    let d = tape.lufs() - median;
    println!("ALGO INIT {median:.2} LUFS; TAPE INIT on the reference {d:+.2} dB");
    assert!(d.abs() <= 0.25, "TAPE INIT {d:+.2} dB off the median");
}
