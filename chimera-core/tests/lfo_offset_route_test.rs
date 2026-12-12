// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! LFO OFST through `Instrument` (private #917, ADR 0399): a new OFST,
//! as a CC or NRPN publishes it, eases to its place like DEPTH, never
//! a step. It reaches the audio only as a knob (`dsp::knobs::plan`).

mod common;

use chimera_core::addr::{BlockRef, ParamAddr};
use chimera_core::dsp::lfo::LfoParams;
use chimera_core::dsp::modulator::LfoSlot;
use chimera_core::hw::{CPU_HZ_REV_V, SampleBudget};
use chimera_core::params::EngineType;

#[test]
fn a_new_ofst_eases_to_its_place() {
    let ofst = ParamAddr::new(BlockRef::Lfo(LfoSlot::Lfo1), LfoParams::OFFSET);
    let mut rig = common::InstRig::with_budget(SampleBudget::for_cpu(CPU_HZ_REV_V));
    *rig.shared.parts[0].params = common::init_params(EngineType::Va);
    rig.note_on(0, 48);
    rig.render(4);
    let (rest, moving) = rig.inst.knob(0, ofst).expect("OFST is a knob");
    assert!(!moving);
    rig.shared.parts[0].params.lfos[0].offset = 1.0;
    let mut places = vec![rest];
    for _ in 0..200 {
        rig.render(1);
        places.push(rig.inst.knob(0, ofst).expect("OFST is a knob").0);
    }
    let last = *places.last().unwrap();
    assert!(last > rest + 0.4, "OFST got there: {rest} → {last}");
    let step = places
        .windows(2)
        .map(|pair| pair[1] - pair[0])
        .fold(0.0_f32, f32::max);
    assert!(
        step < 0.25 * (last - rest),
        "no step: {step} of {}",
        last - rest
    );
    assert!(places.windows(2).all(|pair| pair[1] >= pair[0]), "one way");
}
