// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! A project an earlier release saved holds that release's default kit on
//! every Part (chimera#107): nothing to lose, as today's default.

use chimera_core::project::SlotId;
use chimera_core::project::test_support::save_part_to;

use super::*;

/// NEW with Part 1 on INIT DRUM, its kits untouched, as each release that
/// had kits wrote it (its tag's own code, `codec_util::encode_project`):
/// 0.4.0 from `preenfm3-v0.4.0`, 0.4.1 from its NIMBLE default (ADR 0387).
/// A new `Kit::DEFAULT` adds one here and its CRC to `SHIPPED_DEFAULTS`.
const SHIPPED: [(&str, &[u8]); 2] = [
    ("0.4.0", include_bytes!("../fixtures/new_0.4.0.prj")),
    ("0.4.1", include_bytes!("../fixtures/new_0.4.1.prj")),
];
/// An ALGO Part of NEW.
const P4: PartId = PartId::ALL[3];
const SLOT: SlotId = SlotId::ALL[16];

/// `file` loaded, a DRUM Sound and its kit in `SLOT`; that kit.
fn loaded(file: &[u8]) -> (Box<Project>, TemplateCrc, Kit) {
    open();
    let (mut proj, template) = Project::boxed();
    common::codec_util::decode_project_lossy(file, &mut proj).unwrap();
    init(&mut proj, template, P2, EngineType::Drum);
    edit_kit(&mut proj, P2);
    let kit = *proj.kit(P2);
    save_part_to(&mut proj, P2, SLOT);
    assert_eq!(
        proj.part(P4).sound.engine(),
        EngineType::Algo,
        "P4 keeps its kit out of play"
    );
    (proj, template, kit)
}

fn from_slot(part: PartId) -> PartSource {
    PartSource {
        part,
        from: PartFrom::Slot(SLOT),
    }
}

/// The unit's report: the ALGO Part played another kit than the slot's.
/// On the DRUM Part, no SAVE PART FIRST either.
#[test]
fn a_slots_kit_lands_over_a_shipped_default_unasked() {
    for (release, file) in SHIPPED {
        for part in [P1, P4] {
            let (mut proj, template, kit) = loaded(file);
            let confirmed = ReplaceGuard::check(&proj, template, from_slot(part))
                .map_err(|n| n.prompt())
                .expect(release);
            proj.replace_part(confirmed).expect(release);
            assert_eq!(*proj.kit(part), kit, "{release} {part:?}");
        }
    }
}

#[test]
fn a_shipped_default_in_play_is_no_edit() {
    for (release, file) in SHIPPED {
        let (proj, _, _) = loaded(file);
        assert_eq!(part_status(&proj, P1), PartStatus::Clean, "{release}");
    }
}

#[test]
fn a_library_load_over_a_shipped_default_asks_nothing() {
    let mut st = card();
    let file = sound_file(&mut st, EngineType::Drum);
    for (release, project) in SHIPPED {
        let (proj, template, _) = loaded(project);
        for part in [P1, P4] {
            let asked = ask(&proj, template, part, file).err();
            assert_eq!(asked, None, "{release} {part:?}");
        }
    }
}

#[test]
fn a_program_change_lands_the_slots_kit_over_a_shipped_default() {
    for (release, file) in SHIPPED {
        let (mut proj, _, kit) = loaded(file);
        for part in [P1, P4] {
            proj.program_load_clean(from_slot(part)).expect(release);
            assert_eq!(*proj.kit(part), kit, "{release} {part:?}");
        }
    }
}
