// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

pub const CASES: &[ScreenCase] = &[
    ("sound_browser", |ui| {
        let mut s = Sound::init(EngineType::Algo);
        s.name = chimera_core::name::Name::new("WARM BASS").unwrap();
        ui.project_mut().pool_store(SlotId::ALL[0], &s).unwrap();
        let mut s = Sound::init(EngineType::Modal);
        s.name = chimera_core::name::Name::new("GLASS PLUCK").unwrap();
        ui.project_mut().pool_store(SlotId::ALL[1], &s).unwrap();
        feed(ui, Input::chord(ButtonId::Edit, ButtonId::B1));
        feed(ui, Input::turn(EncoderId::A, 1));
    }),
    // Part 1 edited past the pool's free bytes: MIX + EDIT is refused,
    // and the band says by how much (sound-pool plan Task 6).
    ("sound_browser_pool_full", |ui| {
        use chimera_core::project::test_support::dense;
        feed(ui, Input::chord(ButtonId::Edit, ButtonId::B1));
        dense(ui.project_mut().edit_part(PartId::ALL[0]).sound, 7);
        for s in SlotId::ALL {
            if ui.project().pool().get(s).is_some() {
                continue;
            }
            let mut x = Sound::init(EngineType::Algo);
            dense(&mut x, s.index() as u64);
            let p = ui.project_mut();
            if p.pool_store(s, &x).is_err()
                && p.pool_store(s, &Sound::init(EngineType::Algo)).is_err()
            {
                break;
            }
        }
        feed(ui, Input::chord(ButtonId::Mix, ButtonId::Edit));
    }),
    // Long user names (ADR 0154's NORMAL pair for the LARGE case).
    ("sound_browser_long", long_names),
    ("library_empty", |ui| {
        library_tab(ui, MemStore::new(1), |_| {})
    }),
    ("library_no_card", |ui| {
        let mut st = MemStore::new(1);
        st.eject();
        library_tab(ui, st, |_| {})
    }),
    // The newest row: a dirty build's stamp.
    ("library_sounds", |ui| library_tab(ui, lib_card(), |_| {})),
    // The second: this build.
    ("library_this_build", |ui| {
        library_tab(ui, lib_card(), |r| r.feed(Input::turn(EncoderId::A, 1)))
    }),
    // The third, cut short: greyed, its message, no stamp.
    ("library_cut_short", |ui| {
        library_tab(ui, lib_card(), |r| r.feed(Input::turn(EncoderId::A, 2)))
    }),
    // Page 1 of 60, the cursor on OLDER ›.
    ("library_older", |ui| {
        library_tab(ui, lib_many(60), |r| r.feed(Input::turn(EncoderId::A, 60)))
    }),
    // Page 2, the cursor on ‹ NEWER.
    ("library_newer", |ui| {
        library_tab(ui, lib_many(60), |r| {
            r.feed(Input::turn(EncoderId::A, 60));
            r.feed(Input::press(ButtonId::Edit));
            for _ in 0..3 {
                r.feed(Input::turn(EncoderId::A, 0));
            }
        })
    }),
    ("library_wont_fit", |ui| {
        pool_nearly_full(ui);
        library_tab(ui, lib_card(), |_| {})
    }),
    ("library_pool_full", |ui| {
        pool_nearly_full(ui);
        library_tab(ui, lib_card(), |r| r.feed(Input::press(ButtonId::Edit)))
    }),
    ("library_naming", |ui| {
        library_tab(ui, lib_card(), |r| {
            r.feed(Input::chord(ButtonId::Mix, ButtonId::Edit))
        })
    }),
    // FACTORY: three tabs in the title, the row's description on line 2
    // and the set's stamp on line 3.
    ("factory_described", |ui| {
        factory_tab(ui, factory_card(), |_| {})
    }),
    ("factory_empty", |ui| {
        factory_tab(ui, MemStore::new(1), |_| {})
    }),
    ("factory_no_card", |ui| {
        let mut st = MemStore::new(1);
        st.eject();
        factory_tab(ui, st, |_| {})
    }),
    // A TAPE factory file, lowest id first: listed like any.
    ("factory_tape_row", |ui| {
        let mut st = factory_card();
        factory_file(
            &mut st,
            9_000_001,
            "OLD TAPE",
            EngineType::Tape,
            "A TAPE SOUND FROM THE TAPE SET",
        );
        factory_tab(ui, st, |_| {})
    }),
];
