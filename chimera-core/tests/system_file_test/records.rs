// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

#[test]
fn unknown_record_kept_theme() {
    let f = system_file(&settings());
    for at in record_offsets(&f) {
        let g = with_record(&f, at, 0x0071, &[0xA5; 40]);
        assert_eq!(boot_bytes(&g), (settings(), None), "at {at}");
    }
}

/// What SYSTEM does with records it doesn't read, and with repeats.
#[test]
fn record_rules() {
    let f = system_file(&settings());
    let end = *record_offsets(&f).last().unwrap();
    let corrupt = Some(BootNote::Error(LoadError::File(FileError::Corrupt)));

    // A Sound record: skipped when non-critical, refused when critical.
    let g = with_record(&f, end, 0x0003, &[]);
    assert_eq!(boot_bytes(&g), (settings(), None));
    let g = with_record(&f, end, 0x8002, &[0]);
    assert_eq!(boot_bytes(&g), (SystemSettings::DEFAULT, corrupt));

    // A project's records, Origin and ORBIT's (non-critical) too, are
    // refused.
    for (tag, payload) in [
        (0x8007, vec![0; 17]),
        (0x8008, vec![0; 17]),
        (0x8009, vec![]),
        (0x000A, vec![0, 0]),
        (0x000B, vec![0; 4]),
        (0x0010, vec![8, 27]),
        (0x0011, vec![0; 40]),
        (0x0012, vec![0; 7]),
        (0x0013, vec![0; 37]),
        (0x0014, vec![0; 3]),
    ] {
        let g = with_record(&f, end, tag, &payload);
        assert_eq!(
            boot_bytes(&g),
            (SystemSettings::DEFAULT, corrupt),
            "{tag:#x}"
        );
    }

    // A second THEME block or last project is refused.
    let first = record_offsets(&f)[0];
    let theme_len = 4 + u16::from_le_bytes([f[first + 2], f[first + 3]]) as usize;
    let theme = f[first + 4..first + theme_len].to_vec();
    let g = with_record(&f, end, 0x0001, &theme);
    assert_eq!(boot_bytes(&g), (SystemSettings::DEFAULT, corrupt));
    let g = with_record(&f, end, 0x0006, &9u32.to_le_bytes());
    assert_eq!(boot_bytes(&g), (SystemSettings::DEFAULT, corrupt));

    // A last project of the wrong length is `Bounds`; one out of range is none.
    let no_last = system_file(&SystemSettings {
        last_project: None,
        ..settings()
    });
    let end = *record_offsets(&no_last).last().unwrap();
    let g = with_record(&no_last, end, 0x0006, &[7, 0]);
    let bounds = Some(BootNote::Error(LoadError::File(FileError::Bounds)));
    assert_eq!(boot_bytes(&g), (SystemSettings::DEFAULT, bounds));
    for id in [0, ProjectId::MAX + 1] {
        let g = with_record(&no_last, end, 0x0006, &id.to_le_bytes());
        let want = SystemSettings {
            last_project: None,
            ..settings()
        };
        assert_eq!(boot_bytes(&g), (want, None), "{id}");
    }

    // A Sound file under SYSTEM's name is not SYSTEM.
    let snd = common::codec_util::encode(&chimera_core::factory::factory_sound(0).unwrap());
    let wrong = Some(BootNote::Error(LoadError::File(FileError::WrongKind)));
    assert_eq!(boot_bytes(&snd), (SystemSettings::DEFAULT, wrong));
}
