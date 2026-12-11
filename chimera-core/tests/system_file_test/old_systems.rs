// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

/// A SYSTEM from before SYNC, the v1 fixture, reads as EXT, the default.
#[test]
fn a_system_from_before_sync_is_ext() {
    let p = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/v1")
        .join(SYSTEM_FIXTURE);
    let f = std::fs::read(p).unwrap();
    assert_eq!(boot_bytes(&f).0.midi.sync, SyncMode::Ext);
}

/// A SYSTEM from before HINTS, either v1 fixture, shows them: ON, the
/// default (ADR 0086).
#[test]
fn a_system_from_before_hints_shows_them() {
    for name in [SYSTEM_FIXTURE, SYSTEM_MIDI_FIXTURE] {
        let p = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures/v1")
            .join(name);
        let f = std::fs::read(p).unwrap();
        assert!(boot_bytes(&f).0.theme.hints, "{name}");
    }
}

/// A SYSTEM from before INVERT, either v1 fixture, is dark (ADR 0126).
#[test]
fn a_system_from_before_invert_is_dark() {
    for name in [SYSTEM_FIXTURE, SYSTEM_MIDI_FIXTURE] {
        let p = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures/v1")
            .join(name);
        let f = std::fs::read(p).unwrap();
        assert!(!boot_bytes(&f).0.theme.invert, "{name}");
    }
}

/// A SYSTEM from before PAD FOLLOW, either v1 fixture, is IDLE (ADR 0268).
#[test]
fn a_system_from_before_pad_follow_is_idle() {
    for name in [SYSTEM_FIXTURE, SYSTEM_MIDI_FIXTURE] {
        let p = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures/v1")
            .join(name);
        let f = std::fs::read(p).unwrap();
        assert_eq!(boot_bytes(&f).0.theme.pad_follow, PadFollow::Idle, "{name}");
    }
}

/// A SYSTEM from before ALGO PAGES, either v1 fixture, loads PARAMS (ADR
/// 0300), and each choice round-trips.
#[test]
fn a_system_from_before_algo_pages_is_params() {
    use chimera_core::ui::theme_settings::AlgoFirst;
    for name in [SYSTEM_FIXTURE, SYSTEM_MIDI_FIXTURE] {
        let p = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures/v1")
            .join(name);
        let f = std::fs::read(p).unwrap();
        assert_eq!(
            boot_bytes(&f).0.theme.algo_first,
            AlgoFirst::Parameter,
            "{name}"
        );
    }
    for a in AlgoFirst::ALL {
        let mut s = MemStore::new(1);
        let want = SystemSettings {
            theme: ThemeSettings {
                algo_first: a,
                ..ThemeSettings::DEFAULT
            },
            ..SystemSettings::DEFAULT
        };
        save(&mut s, &want);
        assert_eq!(boot(&mut s).0.theme.algo_first, a);
    }
}

/// PAD FOLLOW's every choice round-trips.
#[test]
fn pad_follow_round_trips() {
    for f in PadFollow::ALL {
        let mut s = MemStore::new(1);
        let want = SystemSettings {
            theme: ThemeSettings {
                pad_follow: f,
                ..ThemeSettings::DEFAULT
            },
            ..SystemSettings::DEFAULT
        };
        save(&mut s, &want);
        assert_eq!(boot(&mut s).0.theme.pad_follow, f);
    }
}

/// HINTS OFF round-trips, and alone is a change to write.
#[test]
fn hints_off_round_trips() {
    let mut s = MemStore::new(1);
    let off = SystemSettings {
        theme: ThemeSettings {
            hints: false,
            saver: Saver::from_index(3),
            ..ThemeSettings::DEFAULT
        },
        ..SystemSettings::DEFAULT
    };
    save(&mut s, &off);
    assert!(!boot(&mut s).0.theme.hints);
    assert_ne!(
        chimera_core::storage::body_crc(&off),
        chimera_core::storage::body_crc(&SystemSettings::DEFAULT)
    );
}

#[test]
fn system_fixture_loads() {
    let p = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/v1")
        .join(SYSTEM_FIXTURE);
    let f = std::fs::read(p).unwrap();
    assert_eq!(boot_bytes(&f), (system_fixture_settings(), None));
}

/// The frozen SYSTEM with MIDI CONFIG's record, SYNC INT: it reads as
/// written, and what it read writes and reads back the same. Not byte for
/// byte since HINTS: the fixture predates it, a write carries it (ADR 0086).
#[test]
fn system_midi_fixture_round_trips() {
    let p = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/v1")
        .join(SYSTEM_MIDI_FIXTURE);
    let f = std::fs::read(p).unwrap();
    let (got, note) = boot_bytes(&f);
    assert_eq!((got, note), (system_midi_fixture_settings(), None));
    assert_eq!(got.midi.sync, SyncMode::Int);
    let again = system_file(&got);
    assert!(again.len() > f.len(), "HINTS added");
    assert_eq!(boot_bytes(&again), (got, None));
}

/// SYSTEM files written before SAVER have no such record: they load with
/// the screensaver at its default, 5 min, the rest as written.
#[test]
fn an_old_system_file_gets_the_default_screensaver() {
    for f in [
        include_bytes!("../fixtures/v1/system.sys").as_slice(),
        include_bytes!("../fixtures/v1/system_midi.sys").as_slice(),
    ] {
        let (got, note) = boot_bytes(f);
        assert_eq!(note, None);
        assert_eq!(got.theme.saver, Saver::DEFAULT);
        assert_eq!(got.theme.saver.ms(), Some(300_000));
    }
    let (got, _) = boot_bytes(include_bytes!("../fixtures/v1/system.sys"));
    assert_eq!(got.theme.accent, Accent::Rose, "the rest as written");
}

/// PAGES STACK round-trips, and alone is a change to write; a SYSTEM from
/// before PAGES, either v1 fixture, draws the ROW (ADR 0145).
#[test]
fn pages_round_trips_and_an_old_system_is_row() {
    let mut s = MemStore::new(1);
    let stack = SystemSettings {
        theme: ThemeSettings {
            pages: Pages::Stack,
            ..ThemeSettings::DEFAULT
        },
        ..SystemSettings::DEFAULT
    };
    save(&mut s, &stack);
    assert_eq!(boot(&mut s).0, stack);
    assert_ne!(
        chimera_core::storage::body_crc(&stack),
        chimera_core::storage::body_crc(&SystemSettings::DEFAULT)
    );
    for f in [
        include_bytes!("../fixtures/v1/system.sys").as_slice(),
        include_bytes!("../fixtures/v1/system_midi.sys").as_slice(),
    ] {
        assert_eq!(boot_bytes(f).0.theme.pages, Pages::Row);
    }
}

/// Every SAVER step, OFF and the new minutes included, round-trips; an
/// old file's 60 s (index 5) still reads 60 s.
#[test]
fn every_saver_step_round_trips() {
    for i in 0..9 {
        let mut s = MemStore::new(1);
        let want = SystemSettings {
            theme: ThemeSettings {
                saver: Saver::from_index(i),
                ..ThemeSettings::DEFAULT
            },
            ..SystemSettings::DEFAULT
        };
        save(&mut s, &want);
        assert_eq!(boot(&mut s).0.theme.saver, Saver::from_index(i), "{i}");
    }
    assert_eq!(Saver::from_index(5).ms(), Some(60_000));
}

/// TEXT LARGE round-trips, and alone is a change to write; a SYSTEM from
/// before TEXT, either v1 fixture, reads NORMAL (ADR 0154).
#[test]
fn text_size_round_trips_and_an_old_system_is_normal() {
    let mut s = MemStore::new(1);
    let large = SystemSettings {
        theme: ThemeSettings {
            text: TextSize::Large,
            ..ThemeSettings::DEFAULT
        },
        ..SystemSettings::DEFAULT
    };
    save(&mut s, &large);
    assert_eq!(boot(&mut s).0, large);
    assert_ne!(
        chimera_core::storage::body_crc(&large),
        chimera_core::storage::body_crc(&SystemSettings::DEFAULT)
    );
    for f in [
        include_bytes!("../fixtures/v1/system.sys").as_slice(),
        include_bytes!("../fixtures/v1/system_midi.sys").as_slice(),
    ] {
        assert_eq!(boot_bytes(f).0.theme.text, TextSize::Normal);
    }
}

/// A SYSTEM from before CONTROL CHANNELS, either v1 fixture, has MIXER,
/// SEQUENCER and AUTO OFF (ADR 0254), the rest of its MIDI CONFIG kept.
#[test]
fn a_system_from_before_control_channels_has_them_off() {
    use chimera_core::ui::midi_settings::Control;
    for (name, want) in [
        (SYSTEM_FIXTURE, system_fixture_settings()),
        (SYSTEM_MIDI_FIXTURE, system_midi_fixture_settings()),
    ] {
        let p = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures/v1")
            .join(name);
        let midi = boot_bytes(&std::fs::read(p).unwrap()).0.midi;
        for c in Control::ALL {
            assert_eq!(midi.channel_of(c), None, "{name}: {c:?}");
        }
        assert_eq!(
            (midi.sync, midi.tune),
            (want.midi.sync, want.midi.tune),
            "{name}"
        );
    }
}

/// AUDIO ROUTING › USB AUDIO's USB IN (ADR 0260) round-trips by its
/// ident; a SYSTEM from before it, either v1 fixture, plays the host at 0
/// dB, the default.
#[test]
fn usb_in_round_trips_and_an_old_system_is_unity() {
    let d = MidiSettings::DEFAULT;
    assert_eq!(d.usb_in(), 7, "0 dB");
    let spec = d
        .specs()
        .iter()
        .find(|p| p.id == MidiSettings::USB_IN)
        .unwrap();
    assert_eq!(
        (spec.label, spec.ident, spec.default),
        ("USB IN", "USB_IN", 7.0)
    );
    let mut m = d;
    m.write(MidiSettings::USB_IN, 3.0);
    assert_eq!((m.usb_in(), m.get(MidiSettings::USB_IN)), (3, 3.0));
    assert_eq!(
        (m.echo(), m.param_out()),
        (d.echo(), d.param_out()),
        "its own bits"
    );
    m.write(MidiSettings::USB_IN, 99.0);
    assert_eq!(m.usb_in(), 7);
    m.write(MidiSettings::USB_IN, 0.0);
    let mut s = MemStore::new(1);
    let off = SystemSettings {
        midi: m,
        ..SystemSettings::DEFAULT
    };
    save(&mut s, &off);
    assert_eq!(boot(&mut s).0.midi.usb_in(), 0);
    for f in [
        include_bytes!("../fixtures/v1/system.sys").as_slice(),
        include_bytes!("../fixtures/v1/system_midi.sys").as_slice(),
    ] {
        assert_eq!(boot_bytes(f).0.midi.usb_in(), 7);
    }
}

/// A SYSTEM from before CAMERA, either v1 fixture, loads OFF (ADR 0398),
/// and each choice round-trips.
#[test]
fn a_system_from_before_camera_is_off() {
    use chimera_core::ui::theme_settings::Camera;
    for name in [SYSTEM_FIXTURE, SYSTEM_MIDI_FIXTURE] {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures/v1")
            .join(name);
        let bytes = std::fs::read(path).unwrap();
        assert_eq!(boot_bytes(&bytes).0.theme.camera, Camera::Off, "{name}");
    }
    for camera in Camera::ALL {
        let mut store = MemStore::new(1);
        let want = SystemSettings {
            theme: ThemeSettings {
                camera,
                ..ThemeSettings::DEFAULT
            },
            ..SystemSettings::DEFAULT
        };
        save(&mut store, &want);
        assert_eq!(boot(&mut store).0.theme.camera, camera);
    }
}
