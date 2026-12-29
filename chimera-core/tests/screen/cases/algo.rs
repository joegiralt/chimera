// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

pub const CASES: &[ScreenCase] = &[
    // The Algo cases walk from INIT Algo on Part 1, not NEW's TX BASS.
    ("engine_algo", |ui| {
        init_part(ui, PartId::ALL[0]);
        feed(ui, Input::turn(EncoderId::A, 2))
    }),
    ("algo_alg", |ui| {
        init_part(ui, PartId::ALL[0]);
        feed(ui, Input::turn(EncoderId::B, 16)); // ALG B = A17, from INIT's A1
        feed(ui, Input::turn(EncoderId::C, 50)); // MORPH 50: the diagrams blend
    }),
    // TRNSP's STAFF, focused: the note on the middle line, and an octave
    // down (-24 wraps to -12), the notehead clear of the hint.
    ("algo_staff_0", |ui| {
        init_part(ui, PartId::ALL[0]);
        feed(ui, Input::turn(EncoderId::D, 1));
        feed(ui, Input::turn(EncoderId::D, -1));
    }),
    ("algo_staff_down_24", |ui| {
        init_part(ui, PartId::ALL[0]);
        feed(ui, Input::turn(EncoderId::D, -24));
    }),
    ("algo_wave", |ui| {
        init_part(ui, PartId::ALL[0]);
        to_osc(ui);
        feed(ui, Input::turn(EncoderId::B, 5)); // operator 2's wave, a few steps in
    }),
    // Operators 5 and 6 are formants, so OSC gains FRM; the table ones dim.
    ("algo_formant_page", |ui| {
        use chimera_core::dsp::algo::kinds::OpKind;
        init_part(ui, PartId::ALL[0]);
        let algo = ui
            .project_mut()
            .edit_part(PartId::ALL[0])
            .sound
            .params
            .algo_mut()
            .expect("an ALGO Sound");
        for op in 4..6 {
            algo.try_set_kind(op, OpKind::Formant).unwrap();
        }
        to_osc(ui);
        to_osc_sub(ui, &chimera_core::ui::block_registry::ALGO_FORMANT);
        feed(ui, Input::turn(EncoderId::E, 9)); // operator 5 FRMT
    }),
    ("algo_level", |ui| {
        init_part(ui, PartId::ALL[0]);
        to_level_page(ui);
        feed(ui, Input::turn(EncoderId::B, 60)); // operator 2 LEVEL
    }),
    ("algo_ar", |ui| {
        use chimera_core::ui::block_registry::ALGO_AR;
        to_osc(ui);
        to_osc_sub(ui, &ALGO_AR);
        feed(ui, Input::turn(EncoderId::A, -20)); // operator 1 AR 11
    }),
    ("algo_d1l", |ui| {
        use chimera_core::ui::block_registry::{ALGO_D1L, ALGO_D1R};
        to_osc(ui);
        to_osc_sub(ui, &ALGO_D1R);
        feed(ui, Input::turn(EncoderId::B, 14)); // operator 2 D1R 14
        to_osc_sub(ui, &ALGO_D1L);
        feed(ui, Input::turn(EncoderId::B, -5)); // D1L 10
    }),
    ("algo_d2r", |ui| {
        use chimera_core::ui::block_registry::{ALGO_D1L, ALGO_D1R, ALGO_D2R};
        to_osc(ui);
        to_osc_sub(ui, &ALGO_D1R);
        feed(ui, Input::turn(EncoderId::A, 18)); // D1R 18
        to_osc_sub(ui, &ALGO_D1L);
        feed(ui, Input::turn(EncoderId::A, -3)); // D1L 12
        to_osc_sub(ui, &ALGO_D2R);
        feed(ui, Input::turn(EncoderId::A, 8)); // D2R 8
    }),
    ("algo_osc_last", |ui| {
        init_part(ui, PartId::ALL[0]);
        to_osc(ui);
        for _ in 0..12 {
            feed(ui, Input::press(ButtonId::Edit)); // FEEDBACK, the last sub-page
        }
        feed(ui, Input::turn(EncoderId::D, 3));
    }),
    // FINE on OP2 with DETUN off 0: the band reads the ratio and the cents
    // (ADR 0298).
    ("algo_fine_ratio", |ui| {
        use chimera_core::ui::block_registry::{ALGO_DETUNE, ALGO_FINE};
        init_part(ui, PartId::ALL[0]);
        to_osc(ui);
        to_osc_sub(ui, &ALGO_FINE);
        to_osc_sub(ui, &ALGO_DETUNE);
        feed(ui, Input::turn(EncoderId::B, 2));
        tap(ui, ButtonId::Seq); // back up to FINE
        feed(ui, Input::turn(EncoderId::B, 7));
    }),
    // ALG's chart after FDBK was turned on FBK's page (ADR 0298): OP1 at
    // 0.8 wears a soft loop, OP4 at 4.5 a bright one.
    ("algo_alg_loops", |ui| {
        use chimera_core::ui::block_registry::ALGO_FEEDBACK;
        init_part(ui, PartId::ALL[0]);
        to_osc(ui);
        to_osc_sub(ui, &ALGO_FEEDBACK);
        feed(ui, Input::turn(EncoderId::A, 8));
        feed(ui, Input::turn(EncoderId::D, 45));
        feed(ui, Input::press(ButtonId::Minus)); // back to ALG
    }),
    // OP3's page on INIT: its envelope and wave in the band.
    ("algo_op_page_3", |ui| {
        use chimera_core::ui::block_registry::ALGO_OP_PAGES;
        init_part(ui, PartId::ALL[0]);
        to_osc(ui);
        to_osc_sub(ui, &ALGO_OP_PAGES[2]);
    }),
    // OP2 a formant under a held C3: its cells, and the live grain with its
    // FC and BW_eff as the voice plays them.
    ("algo_op_page_frmt", |ui| {
        use chimera_core::dsp::algo::kinds::OpKind;
        use chimera_core::ui::block_registry::ALGO_OP_PAGES;
        init_part(ui, PartId::ALL[0]);
        let algo = ui
            .project_mut()
            .edit_part(PartId::ALL[0])
            .sound
            .params
            .algo_mut()
            .expect("an ALGO Sound");
        algo.try_set_kind(1, OpKind::Formant).unwrap();
        to_osc(ui);
        to_osc_sub(ui, &ALGO_OP_PAGES[1]);
        hold_note(ui, 48, 75);
    }),
    // OP3 a noise band, no note: its cells, and the bell at the stored
    // centre (C4).
    ("algo_op_page_nois", |ui| {
        use chimera_core::dsp::algo::kinds::OpKind;
        use chimera_core::ui::block_registry::ALGO_OP_PAGES;
        init_part(ui, PartId::ALL[0]);
        let algo = ui
            .project_mut()
            .edit_part(PartId::ALL[0])
            .sound
            .params
            .algo_mut()
            .expect("an ALGO Sound");
        algo.try_set_kind(2, OpKind::Noise).unwrap();
        to_osc(ui);
        to_osc_sub(ui, &ALGO_OP_PAGES[2]);
        feed(ui, Input::turn(EncoderId::C, 24)); // WIDTH
        feed(ui, Input::turn(EncoderId::D, 30)); // RES
    }),
    // The same with its LEVEL cell mid-turn: the UI hears no held note
    // until private #37, so the band has no playhead to show.
    ("algo_op_page_3_turned", |ui| {
        use chimera_core::ui::block_registry::ALGO_OP_PAGES;
        init_part(ui, PartId::ALL[0]);
        to_osc(ui);
        to_osc_sub(ui, &ALGO_OP_PAGES[2]);
        feed(ui, Input::turn(EncoderId::D, -20));
    }),
    ("algo_alg_morph_dimmed", |ui| {
        init_part(ui, PartId::ALL[0]);
        feed(ui, Input::turn(EncoderId::B, -8)); // ALG B = T1 = ALG A
        feed(ui, Input::turn(EncoderId::C, 1)); // MORPH focused, dimmed
    }),
];
