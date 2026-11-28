// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

/// Part 1 on INIT Algo with a mixed map, MIDI MAP open on its sixth
/// binding (row 6: row 0 is the controller map).
pub(super) fn midi_map_mixed(ui: &mut UiState) {
    use chimera_core::addr::{BlockRef, ParamAddr};
    use chimera_core::dsp::modal::ModalParams;
    use chimera_core::midi_map::{
        Binding, ButtonMode, Cc14Msb, CcKind, Feedback, Input as In, LearnCc, Mappable, MidiMap,
        NrpnKind, Span,
    };
    use chimera_core::params::FilterParams;
    use chimera_core::part::PartParams;
    use chimera_midi::rel::ByteEncoding;
    use chimera_midi::take::Takeover;
    use chimera_midi::value::{U7, U14};
    init_part(ui, PartId::ALL[0]);
    let at = |b, id| Mappable::new(ParamAddr::new(b, id)).unwrap();
    let cc = |n| LearnCc::new(n).unwrap();
    let nrpn = U14::from_parts(U7::new(10).unwrap(), U7::new(3).unwrap());
    let e = |input, target, (min, max), feedback| Binding {
        input,
        target,
        span: Span { min, max },
        feedback,
    };
    let entries = [
        e(
            In::cc(74).unwrap(),
            at(BlockRef::Filter, FilterParams::CUTOFF),
            (0, 255),
            Feedback::Off,
        ),
        e(
            In::Cc14(Cc14Msb::new(2).unwrap(), Takeover::Pickup),
            at(BlockRef::Part, PartParams::PAN),
            (0, 255),
            Feedback::Value,
        ),
        e(
            In::Nrpn(nrpn, NrpnKind::IncDec),
            at(BlockRef::Filter, FilterParams::RESONANCE),
            (0, 255),
            Feedback::Value,
        ),
        e(
            In::Pressure(Takeover::Scale),
            at(BlockRef::Filter, FilterParams::STAB),
            (255, 0),
            Feedback::Off,
        ),
        e(
            In::Cc(cc(16), CcKind::Button(ButtonMode::Toggle)),
            at(BlockRef::Modal, ModalParams::STRUCTURE),
            (0, 255),
            Feedback::Off,
        ),
        e(
            In::Cc(cc(21), CcKind::Relative(ByteEncoding::TwosComplement)),
            at(BlockRef::Part, PartParams::LEVEL),
            (40, 200),
            Feedback::Value,
        ),
    ];
    let mut m = MidiMap::EMPTY;
    for x in entries {
        m.learn(x.input, x.target).unwrap();
        let n = m.len() - 1;
        m.set(n, x);
    }
    ui.project_mut().edit_part(PartId::ALL[0]).sound.map = m;
    to_leaf(ui, &["PART"]);
    plus(ui, chimera_core::ui::settings::tree::PART.len() - 1);
    feed(ui, Input::press(ButtonId::Edit));
    feed(ui, Input::turn(EncoderId::A, 6));
}

/// INIT's Part 1, its default map, MIDI MAP open with the bar on its last
/// row, `+ NEW BINDING` (ADR 0288).
pub(super) fn midi_map_new_row(ui: &mut UiState) {
    to_leaf(ui, &["PART"]);
    plus(ui, chimera_core::ui::settings::tree::PART.len() - 1);
    feed(ui, Input::press(ButtonId::Edit));
    feed(ui, Input::turn(EncoderId::A, -1));
}

/// An INIT VA Part 1 on map MY TB303 (ADR 0323), read from a card: ENV 1
/// and 2's cells, LFO 1's, then ALGO's (dimmed on VA), then whatever cells
/// fill it to `rows`. The bar on the first ALGO row; past 16 rows, on
/// `+ NEW BINDING`.
pub(super) fn midi_map_flat(ui: &mut UiState, rows: usize) {
    use chimera_core::addr::{BlockRef, ParamAddr};
    use chimera_core::block::ParamId;
    use chimera_core::dsp::algo::params::AlgoParams;
    use chimera_core::dsp::lfo::LfoParams;
    use chimera_core::dsp::modulator::{EnvSlot, LfoSlot};
    use chimera_core::midi_map::ctl::{self, ControllerMap};
    use chimera_core::midi_map::{Binding, Feedback, Input as In, Mappable, Span};
    use chimera_core::name::SoundName;
    use chimera_core::params::EnvParams;
    init_part_engine(ui, PartId::ALL[0], EngineType::Va);
    let head = [
        (BlockRef::Env(EnvSlot::Env1), EnvParams::ATTACK),
        (BlockRef::Env(EnvSlot::Env1), EnvParams::DECAY),
        (BlockRef::Env(EnvSlot::Env1), EnvParams::SUSTAIN),
        (BlockRef::Env(EnvSlot::Env1), EnvParams::RELEASE),
        (BlockRef::Lfo(LfoSlot::Lfo1), LfoParams::RATE),
        (BlockRef::Lfo(LfoSlot::Lfo1), LfoParams::DEPTH),
        (BlockRef::Algo, AlgoParams::MORPH),
        (BlockRef::Algo, AlgoParams::VOWEL),
    ];
    let rest = BlockRef::ALL
        .into_iter()
        .filter(|b| b.in_sound())
        .flat_map(|b| (0..64).map(move |p| (b, ParamId(p))));
    let ccs = (3..=119u8).filter(|&c| !matches!(c, 7 | 10 | 11 | 71..=74 | 91 | 93 | 94));
    let mut m = ControllerMap::EMPTY;
    for ((b, p), cc) in head
        .into_iter()
        .chain(rest)
        .filter(|&(b, p)| Mappable::new(ParamAddr::new(b, p)).is_some())
        .zip(ccs.filter_map(In::cc))
    {
        if m.len() >= rows {
            break;
        }
        let target = Mappable::new(ParamAddr::new(b, p)).unwrap();
        let _ = m.push(Binding {
            input: cc,
            target,
            span: Span::FULL,
            feedback: Feedback::Off,
        });
    }
    let n = SoundName::new("MY TB303").unwrap();
    let mut s = MemStore::new(1);
    let mut card = Card::new();
    let mut buf = Box::new(ctl::FileBuf::new());
    let saved = card.run(&mut s, |s, r| ctl::save(s, r, &n, &mut buf, &m));
    saved.unwrap().result.unwrap();
    let mut rig = Rig::new(ui, s);
    rig.ui.project_mut().set_controller(PartId::ALL[0], Some(n));
    rig.to(&["PART", "MIDI MAP"]);
    rig.work();
    rig.work();
    rig.bar_to(0);
    if rows > 16 {
        let last = rig.ui.map_band().rows - 1;
        rig.bar_to(last);
    } else {
        rig.bar_to(7);
    }
}

/// `midi_map_mixed`'s Part with map EC4 picked: CC 30 MORPH and CC 74
/// RESO (shadowed by the Sound's CC 74), read from a card; the bar on the
/// map's first row.
pub(super) fn midi_map_layer(ui: &mut UiState) {
    use chimera_core::addr::{BlockRef, ParamAddr};
    use chimera_core::dsp::algo::params::AlgoParams;
    use chimera_core::midi_map::ctl::{self, ControllerMap};
    use chimera_core::midi_map::{Input as In, Mappable, MidiMap};
    use chimera_core::name::SoundName;
    use chimera_core::params::FilterParams;
    midi_map_mixed(ui);
    let n = SoundName::new("EC4").unwrap();
    let mut own = MidiMap::EMPTY;
    for (cc, a) in [
        (30, ParamAddr::new(BlockRef::Algo, AlgoParams::MORPH)),
        (
            74,
            ParamAddr::new(BlockRef::Filter, FilterParams::RESONANCE),
        ),
    ] {
        own.learn(In::cc(cc).unwrap(), Mappable::new(a).unwrap())
            .unwrap();
    }
    let mut m = ControllerMap::EMPTY;
    m.absorb(&own).unwrap();
    let mut s = MemStore::new(1);
    let mut card = Card::new();
    let mut buf = Box::new(ctl::FileBuf::new());
    let saved = card.run(&mut s, |s, r| ctl::save(s, r, &n, &mut buf, &m));
    saved.unwrap().result.unwrap();
    let mut rig = Rig::new(ui, s);
    rig.ui.project_mut().set_controller(PartId::ALL[0], Some(n));
    rig.work();
    // From the top, so row 0 stays in view.
    rig.bar_to(0);
    rig.bar_to(1);
}

/// INIT Algo's PIT, FINE touched, bound to CC 21 with PICKUP; CC 21 at 0
/// heard, below FINE: the knob must go up.
pub(super) fn pickup_hint(ui: &mut UiState) {
    use chimera_core::addr::{BlockRef, ParamAddr};
    use chimera_core::midi_in::CtrlEvent;
    use chimera_core::midi_map::{
        Binding, CcKind, Feedback, Input as In, LearnCc, Mappable, MidiMap, Span,
    };
    use chimera_midi::ctl::{Ctl, FreeCc};
    use chimera_midi::take::Takeover;
    use chimera_midi::value::U7;
    init_part(ui, PartId::ALL[0]);
    to_pitch(ui, EngineType::Algo);
    feed(ui, Input::turn(EncoderId::B, -25)); // FINE -25, focused
    let fine = ParamAddr::new(BlockRef::Pitch, chimera_core::block::ParamId(1));
    let e = Binding {
        input: In::Cc(
            LearnCc::new(21).unwrap(),
            CcKind::Absolute(Takeover::Pickup),
        ),
        target: Mappable::new(fine).unwrap(),
        span: Span::FULL,
        feedback: Feedback::Off,
    };
    let mut m = MidiMap::EMPTY;
    m.learn(e.input, e.target).unwrap();
    ui.project_mut().edit_part(PartId::ALL[0]).sound.map = m;
    let ch = ui.project().part(PartId::ALL[0]).mix.channel;
    let c = Ctl::Cc {
        cc: FreeCc::new(21).unwrap(),
        value: U7::new(0).unwrap(),
    };
    ui.hear_ccs(core::iter::once(CtrlEvent::Ctl(ch, c)), Ms(10_000), true);
    assert_eq!(ui.pickup(), Some(chimera_midi::ctl::Dir::Up));
}
