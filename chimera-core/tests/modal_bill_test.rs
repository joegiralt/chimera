// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! MODAL's bills against the 0.4 unit's rows (ADR 0343).

use chimera_core::dsp::voice::Voice;
use chimera_core::modulation::ModState;
use chimera_core::params::{EngineType, ParamSnapshot};

/// MODAL's SYMP and BOWED bill the 0.4 unit's rows at 12 voices (ADR 0343,
/// superseding ADR 0275's one-voice readings, which held the Part's first
/// voice): INIT MODAL bare, the whole voice at or over its row's worst
/// slope (MDL BOW 639, MDL SYM0 689); the models at their terms.
#[test]
fn modal_symp_and_bowed_bill_the_0_4_readings() {
    use chimera_core::dsp::modal::{ModalEngine, ResonatorMode};
    for (mode, read, model) in [
        (ResonatorMode::Bowed, 639, 550),
        (ResonatorMode::Sympathetic, 689, 685),
    ] {
        let mut params = ParamSnapshot::for_engine(EngineType::Modal);
        (
            params.modal_mut().expect("a MODAL Sound").mode,
            params.modal_mut().expect("a MODAL Sound").body,
            params.modal_mut().expect("a MODAL Sound").ens_mix,
        ) = (mode, 0.0, 0.0);
        let voice = Voice::cost(&params, &ModState::new()).0;
        assert!(voice >= read, "{mode:?}: {voice} under its reading {read}");
        assert_eq!(ModalEngine::cost(params.modal()).0, model, "{mode:?}");
    }
}
