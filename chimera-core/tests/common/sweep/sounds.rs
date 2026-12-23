// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

/// The Sounds each parameter is swept on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Patch {
    AlgoInit,
    ModalInit(ResonatorMode),
    /// MORPH PAD (all six operators) with every modulator routed.
    BusyAlgo,
    /// Modal STRING with BODY and the ensemble on and every modulator routed.
    BusyModal,
    Factory(u8),
    /// VA's INIT: where its own params are swept.
    VaInit,
    /// TAPE's INIT, no source: where its own params are swept (a Sound
    /// holds one engine's settings, ADR 0413).
    TapeInit,
    /// PRISM's INIT with its four tones on: where every tone's params are
    /// swept.
    PrismTones,
    /// Operator 1 alone on the triangle: smooth, so any step in it stands out.
    Probe,
    /// Formant and noise operators on A1, at LEVEL 99: three FRMT and a
    /// NOIS, else two and two (`FORMANT_N_UNLINKED`: A1 links nothing). Played at C3.
    Formant,
}

impl Patch {
    pub fn name(self) -> String {
        match self {
            Patch::AlgoInit => "ALGO INIT".into(),
            Patch::ModalInit(m) => format!("MODAL {} INIT", model_name(m)),
            Patch::BusyAlgo => "BUSY ALGO".into(),
            Patch::BusyModal => "BUSY MODAL".into(),
            Patch::Probe => "TRI PROBE".into(),
            Patch::Formant => "FORMANT".into(),
            Patch::VaInit => "VA INIT".into(),
            Patch::TapeInit => "TAPE INIT".into(),
            Patch::PrismTones => "PRISM TONES".into(),
            Patch::Factory(i) => format!(
                "F{i} {}",
                chimera_core::factory::factory_sound(i as usize)
                    .map(|s| s.name.as_str().to_string())
                    .unwrap_or_default()
            ),
        }
    }

    /// The sweep's note: C3 for the formant fixture (Ruling 11).
    pub fn note(self) -> MidiNote {
        MidiNote::clamped(if self == Patch::Formant { 48 } else { 60 })
    }

    pub fn engine(self) -> EngineType {
        self.sound().engine()
    }

    pub fn mode(self) -> Option<ResonatorMode> {
        let s = self.sound();
        (s.engine() == EngineType::Modal).then_some(s.params.modal().mode)
    }

    pub fn sound(self) -> Sound {
        match self {
            Patch::AlgoInit => Sound::init(EngineType::Algo),
            Patch::ModalInit(m) => {
                let mut s = Sound::init(EngineType::Modal);
                s.params.modal_mut().expect("a MODAL Sound").mode = m;
                s
            }
            Patch::BusyAlgo => {
                let mut s = chimera_core::factory::factory_sound(6).expect("MORPH PAD");
                s.params.filter.resonance = 0.4;
                s.params.fx.set_type(FxType::Fold);
                s.params.fx.pots[0] = 0.2;
                route_all(&mut s, ParamAddr::new(BlockRef::Algo, AlgoParams::MORPH));
                s
            }
            Patch::BusyModal => {
                let mut s = Sound::init(EngineType::Modal);
                let m = s.params.modal_mut().expect("a MODAL Sound");
                (m.body, m.ens_mix, m.ens_depth) = (0.6, 0.5, 0.5);
                s.params.filter.resonance = 0.3;
                s.params.fx.set_type(FxType::Soft);
                s.params.fx.pots[0] = 0.2;
                route_all(&mut s, ParamAddr::new(BlockRef::Modal, ModalParams::BRIGHT));
                s
            }
            Patch::Factory(i) => chimera_core::factory::factory_sound(i as usize).expect("factory"),
            Patch::VaInit => Sound::init(EngineType::Va),
            Patch::TapeInit => Sound::init(EngineType::Tape),
            Patch::PrismTones => {
                let mut sound = Sound::init(EngineType::Prism);
                let prism = sound.params.prism_mut().expect("a PRISM Sound");
                for tone in &mut prism.tones {
                    tone.on = true;
                }
                sound
            }
            Patch::Probe => {
                let mut s = Sound::init(EngineType::Algo);
                *s.params.algo_mut().expect("an ALGO Sound") =
                    AlgoParams::single(chimera_core::dsp::algo::waves::WaveId::TRI);
                s
            }
            Patch::Formant => {
                use chimera_core::dsp::algo::algorithms::AlgoId;
                use chimera_core::dsp::algo::kinds::{Kinds, OpKind};
                use chimera_core::dsp::algo::params::AlgoOpParams;
                const F: OpKind = OpKind::Formant;
                const N: OpKind = OpKind::Noise;
                const W1: OpKind = OpKind::Table(chimera_core::dsp::algo::waves::WaveId::W1);
                const KINDS: Kinds = if chimera_core::budget::FORMANT_N_UNLINKED >= 3 {
                    Kinds::new([F, F, F, N, W1, W1])
                } else {
                    Kinds::new([F, F, N, N, W1, W1])
                };
                let on = AlgoOpParams {
                    level: 99,
                    ..AlgoOpParams::default()
                };
                let mut ops = [AlgoOpParams::default(); 6];
                ops[..4].fill(on);
                for (o, f) in ops.iter_mut().zip([69, 83, 111, 123]) {
                    o.frmt = f;
                }
                let mut s = Sound::init(EngineType::Algo);
                *s.params.algo_mut().expect("an ALGO Sound") =
                    AlgoParams::new(AlgoId::A1, AlgoId::A1, 0, KINDS, ops);
                s
            }
        }
    }
}

pub fn model_name(m: ResonatorMode) -> &'static str {
    match m {
        ResonatorMode::String => "STRING",
        ResonatorMode::Modal => "BANK",
        ResonatorMode::Bowed => "BOWED",
        ResonatorMode::Sympathetic => "SYMP",
    }
}

/// Every modulator routed: ENV 1 and LFO 1 → CUTOFF, ENV 2 → VCA (the amp
/// follows ENV 2), ENV 3 → PITCH, LFO 2 → `engine_dest`, LFO 3 → the FX
/// slot's P1, VEL → LEVEL.
fn route_all(s: &mut Sound, engine_dest: ParamAddr) {
    let ms = &mut s.mod_state;
    let cutoff = ParamAddr::new(BlockRef::Filter, FilterParams::CUTOFF);
    let routes = [
        (ModSource::Env1, cutoff, 40),
        (ModSource::Lfo1, cutoff, 20),
        (ModSource::Env2, VCA, 127),
        (
            ModSource::Env3,
            ParamAddr::new(BlockRef::Pitch, chimera_core::params::PitchParams::PITCH),
            6,
        ),
        (ModSource::Lfo2, engine_dest, 30),
        (
            ModSource::Lfo3,
            ParamAddr::new(BlockRef::VoiceFx, VoiceFxParams::P1),
            30,
        ),
        (
            ModSource::Vel,
            ParamAddr::new(BlockRef::Out, OutParams::VOLUME),
            20,
        ),
    ];
    for (src, addr, amt) in routes {
        assert!(
            ms.set_route_addr(src.index(), addr, amt),
            "room for the route"
        );
    }
    s.params.lfos[1].rate = 3.0;
    s.params.lfos[2].rate = 7.0;
}

/// Every effect on at a typical setting, the compressor working.
pub fn fx_on() -> FxParams {
    FxParams {
        chorus: ChorusParams {
            mode: 1,
            mix: 0.5,
            ..Default::default()
        },
        delay: DelayParams {
            mix: 0.5,
            ..Default::default()
        },
        reverb: ReverbParams {
            mix: 0.5,
            ..Default::default()
        },
        comp: CompParams {
            ratio: chimera_core::dsp::comp::Ratio::ALL[3],
            makeup: 0.1,
            ..Default::default()
        },
        ..Default::default()
    }
}
