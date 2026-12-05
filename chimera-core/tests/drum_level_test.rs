// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! DRUM's level (ADR 0382): a hit sits with a VA INIT note, and the
//! figures the ADR states (`--ignored --nocapture`, release): each INIT
//! pad's single hit, the whole kit at once, and the held chord's duck
//! under the groove. `drum_db` trims the DRUM Part's OUT LEVEL, the same
//! gain as `DRUM_OUT_GAIN` at the VCA, to show the level before it.

mod common;

use chimera_core::MidiChannel;
use chimera_core::dsp::SendLevel;
use chimera_core::dsp::drum::types::Kit;
use chimera_core::dsp::drum::view::KitWriter;
use chimera_core::hw::BLOCK_SIZE;
use chimera_core::params::{EngineType, INIT_VOLUME, ParamSnapshot};
use chimera_core::part::DacPair;
use chimera_core::part_eq::smart::{Amount, Role, SmartEq, Switch};
use chimera_core::preset::Sound;
use chimera_core::project::PartId;
use common::inst_rig::InstRig;

const BPS: usize = 48_000 / BLOCK_SIZE;

static WRITER: std::sync::LazyLock<std::sync::Mutex<KitWriter>> =
    std::sync::LazyLock::new(|| std::sync::Mutex::new(KitWriter::take().unwrap()));

#[derive(Clone, Copy)]
struct Setup {
    smart: Option<u8>,
    drum_db: f32,
    /// Both Parts' trim, dB: −24 reads the mix under the limiter's knee.
    all_db: f32,
    stems: bool,
}

fn rig(writer: &mut KitWriter, kit: &Kit, setup: Setup) -> InstRig {
    chimera_core::bank2::DOOR_CELL.open_host_if_linked();
    for part in PartId::ALL {
        writer.publish(part, kit);
        let _: Option<chimera_core::dsp::drum::view::Struck> = writer.take_hit(part);
    }
    let mut rig = InstRig::with_budget(common::drum::PLAY_BUDGET);
    let va = Sound::init(EngineType::Va);
    if let Some(amount) = setup.smart {
        rig.shared.fx.comp.smart = SmartEq::new(Switch::On, Amount::from_code(amount).unwrap());
    }
    for (index, part) in rig.shared.parts.iter_mut().enumerate() {
        part.mix.channel = MidiChannel::new(match index {
            0 => 0,
            1 => 1,
            _ => 15,
        })
        .unwrap();
        match index {
            0 => {
                *part.params = ParamSnapshot::for_engine(EngineType::Drum);
                part.params.out.volume =
                    INIT_VOLUME * 10f32.powf((setup.drum_db + setup.all_db) / 20.0);
                part.mix.role = Role::Front;
                if setup.stems {
                    part.mix.output = DacPair::P2;
                }
            }
            1 => {
                *part.params = va.params.clone();
                *part.mod_state = va.mod_state.clone();
                part.params.out.volume *= 10f32.powf(setup.all_db / 20.0);
                part.mix.role = Role::Back;
            }
            _ => {}
        }
        part.params.out.sends = [SendLevel::OFF; 3];
    }
    rig
}

/// Pair 1 and pair 2, each interleaved L/R.
fn render(
    rig: &mut InstRig,
    blocks: usize,
    mut each: impl FnMut(&mut InstRig, usize),
) -> (Vec<f32>, Vec<f32>) {
    let (mut one, mut two) = (Vec::new(), Vec::new());
    for count in 0..blocks {
        each(rig, count);
        rig.render(1);
        one.extend_from_slice(&rig.out()[0]);
        two.extend_from_slice(&rig.out()[1]);
    }
    (one, two)
}

fn db(x: f64) -> f64 {
    20.0 * x.max(1e-9).log10()
}

fn mono(lr: &[f32]) -> Vec<f64> {
    lr.chunks(2)
        .map(|p| 0.5 * (f64::from(p[0]) + f64::from(p[1])))
        .collect()
}

fn peak(lr: &[f32]) -> f64 {
    db(f64::from(lr.iter().fold(0.0f32, |m, x| m.max(x.abs()))))
}

fn rms(x: &[f64]) -> f64 {
    db((x.iter().map(|v| v * v).sum::<f64>() / x.len().max(1) as f64).sqrt())
}

const GROOVE: [(u8, &str); 6] = [
    (1, "X.....x.X......."),
    (2, "....X.......X..."),
    (8, "x.X.x.X.x.X.x..."),
    (9, "..............X."),
    (4, "............X..."),
    (6, "..........x....."),
];

fn groove(
    writer: &mut KitWriter,
    kit: &Kit,
    setup: Setup,
    drums: bool,
    chord: bool,
) -> (Vec<f32>, Vec<f32>) {
    let mut played = rig(writer, kit, setup);
    let step = BPS / 8;
    render(&mut played, step * 32 + BPS, |rig, count| {
        if count == 0 && chord {
            for note in [48, 51, 55, 58, 62] {
                rig.note_on_vel(1, note, 90);
            }
        }
        if drums && count % step == 0 && count / step < 32 {
            let at = (count / step) % 16;
            for (pad, row) in GROOVE {
                let vel = match row.as_bytes()[at] {
                    b'X' => 127,
                    b'x' => 80,
                    _ => continue,
                };
                rig.note_on_vel(0, 35 + pad, vel);
            }
        }
    })
}

fn one_hit(writer: &mut KitWriter, kit: &Kit, pad: u8, drum_db: f32) -> Vec<f32> {
    let setup = Setup {
        smart: None,
        drum_db,
        all_db: 0.0,
        stems: false,
    };
    let mut played = rig(writer, kit, setup);
    render(&mut played, BPS / 2, |rig, count| {
        if count == 0 {
            rig.note_on_vel(0, 35 + pad, 127);
        }
    })
    .0
}

fn va_note(writer: &mut KitWriter) -> Vec<f32> {
    let setup = Setup {
        smart: None,
        drum_db: 0.0,
        all_db: 0.0,
        stems: false,
    };
    let mut played = rig(writer, &Kit::init(), setup);
    render(&mut played, BPS, |rig, count| {
        if count == 0 {
            rig.note_on_vel(1, 60, 100);
        }
    })
    .0
}

/// INIT's kick at velocity 127 peaks within 3 dB of VA INIT's C4 at
/// velocity 100 (it sat 10.9 dB under before ADR 0382).
#[test]
fn a_kick_sits_with_a_va_note() {
    let mut writer = common::drum::locked(&WRITER);
    let kick = peak(&one_hit(&mut writer, &Kit::init(), 1, 0.0));
    let note = peak(&va_note(&mut writer));
    assert!(
        (kick - note).abs() <= 3.0,
        "kick {kick:.1} dBFS, VA note {note:.1}"
    );
}

/// The ADR's figures.
#[test]
#[ignore = "QA figures for ADR 0382: --ignored --nocapture"]
fn drum_level_figures() {
    let mut writer = common::drum::locked(&WRITER);
    let before = -20.0 * f64::from(chimera_core::dsp::engines::DRUM_OUT_GAIN).log10();
    let before = before as f32;
    println!("VA INIT C4 v100 peak {:.1}", peak(&va_note(&mut writer)));
    let kit = Kit::init();
    for pad in 1..=12u8 {
        let machine = kit
            .pad(chimera_core::dsp::drum::types::PadId::ALL[usize::from(pad - 1)])
            .machine();
        println!(
            "pad {pad:2} {machine:?}: {:.1} dBFS (before {:.1})",
            peak(&one_hit(&mut writer, &kit, pad, 0.0)),
            peak(&one_hit(&mut writer, &kit, pad, before))
        );
    }
    for drum_db in [before, 0.0] {
        let probe = |writer: &mut KitWriter, trim: f32| {
            let mut played = rig(
                writer,
                &kit,
                Setup {
                    smart: None,
                    drum_db: drum_db + trim,
                    all_db: 0.0,
                    stems: false,
                },
            );
            peak(
                &render(&mut played, BPS / 2, |rig, count| {
                    if count == 0 {
                        for pad in 1..=12u8 {
                            rig.note_on_vel(0, 35 + pad, 127);
                        }
                    }
                })
                .0,
            )
        };
        let out = probe(&mut writer, 0.0);
        let unlimited = probe(&mut writer, -24.0) + 24.0;
        println!(
            "12 pads at {drum_db:+.1}: {out:.1} dBFS out, {unlimited:.1} unlimited, {:.1} dB limited",
            unlimited - out
        );
    }
    // The limiter's duck on the whole mix (the chord with it), per eighth:
    // the groove over the chord against the same mix read 24 dB down,
    // under the knee, no SMART EQ (its levels would move with the trim).
    for (drum_db, drums) in [(before, false), (before, true), (0.0, true)] {
        let read = |writer: &mut KitWriter, all_db: f32| {
            let setup = Setup {
                smart: None,
                drum_db,
                all_db,
                stems: false,
            };
            mono(&groove(writer, &kit, setup, drums, true).0)
        };
        let (out, under) = (read(&mut writer, 0.0), read(&mut writer, -24.0));
        let eighth = 48_000 / 4;
        let ducks: Vec<f64> = out
            .chunks(eighth)
            .zip(under.chunks(eighth))
            .map(|(o, u)| rms(u) + 24.0 - rms(o))
            .collect();
        let mean = ducks.iter().sum::<f64>() / ducks.len() as f64;
        let deepest = ducks.iter().fold(0.0f64, |m, d| m.max(*d));
        println!(
            "groove at {drum_db:+.1} (drums {drums}): the limiter ducks the mix {mean:.1} dB on average, {deepest:.1} at the deepest eighth"
        );
    }
    // SMART EQ 95's own cut of the chord (drums FRONT, chord BACK): the
    // chord's pair with the drums on another, against the chord alone.
    let setup = Setup {
        smart: Some(95),
        drum_db: 0.0,
        all_db: 0.0,
        stems: true,
    };
    let with = mono(&groove(&mut writer, &kit, setup, true, true).0);
    let alone = mono(&groove(&mut writer, &kit, setup, false, true).0);
    let eighth = 48_000 / 4;
    let deepest = with
        .chunks(eighth)
        .zip(alone.chunks(eighth))
        .map(|(w, a)| rms(a) - rms(w))
        .fold(0.0f64, f64::max);
    println!(
        "SMART EQ 95 cuts the chord {:.1} dB overall, {deepest:.1} at the deepest eighth",
        rms(&alone) - rms(&with)
    );
}
