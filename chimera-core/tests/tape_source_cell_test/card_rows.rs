// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

#[test]
fn rows_pool_then_card() {
    let (a, b, c, d) = (
        source(1, 600, "A"),
        source(2, 700, "B"),
        source(3, 800, "C"),
        source(4, 900, "D"),
    );
    let mut rig = Rig::new(&[]);
    rig.pool(&[&a, &b]);
    let card = [
        (c.0.sref.stem(), file_len(&c.0)),
        (a.0.sref.stem(), file_len(&a.0)),
        (d.0.sref.stem(), file_len(&d.0)),
    ];
    let got: Vec<_> = rows(rig.ui.project().pool(), &card).collect();
    let pool = rig.ui.project().pool();
    let id = |h: &SourceHead| pool.find_source(h.sref).unwrap();
    let cost = |h: &SourceHead| card_cost(file_len(h)).unwrap();
    assert_eq!(
        got,
        [
            SourceRow::Pool(id(&a.0)),
            SourceRow::Pool(id(&b.0)),
            SourceRow::Divider,
            SourceRow::Card {
                stem: c.0.sref.stem(),
                cost: cost(&c.0)
            },
            SourceRow::Card {
                stem: d.0.sref.stem(),
                cost: cost(&d.0)
            },
        ]
    );
    // No card row, no divider.
    assert_eq!(rows(pool, &card[1..2]).count(), 2);
}

#[test]
fn card_row_costs_from_size() {
    for frames in [64, 1_000, 27_648, 100_001] {
        let (h, d) = source(5, frames, "X");
        let size = file_len(&h);
        let want = Cost::of(16 + held_for_file_len(size).unwrap() as usize);
        assert_eq!(card_cost(size), Some(want), "{frames}");
        assert_eq!(
            want,
            Cost::of(16 + held(&h, &d).len()),
            "{frames}: the pool's cost"
        );
    }
    // Listing them reads no file.
    let mut rig = Rig::new(&[choir()]);
    rig.turn(1);
    assert_eq!(rig.s.reads.len(), 1, "one head read, nothing else");
    assert_eq!(rig.s.reads[0], (0, 4_096));
}

#[test]
fn focus_band_reads_the_source() {
    let mut rig = Rig::new(&[choir()]);
    rig.turn(1);
    assert!(matches!(rig.ui.source_state(), SourceState::Card { .. }));
    assert_eq!(rig.band(), "CHOIR · 24K · 1.2 S · 41K");
    // Another page and back: off the card row, the Part's source again.
    feed(&mut rig.ui, Input::press(ButtonId::Plus));
    feed(&mut rig.ui, Input::press(ButtonId::Minus));
    assert_eq!(rig.ui.source_state(), SourceState::None);
    rig.turn(1);
    rig.load();
    assert!(matches!(rig.ui.source_state(), SourceState::Held { .. }));
    assert_eq!(rig.band(), "CHOIR · 24K · 1.2 S · 41K");
}

#[test]
fn load_steps_4k_a_pass() {
    let (h, _) = choir();
    let size = file_len(&h);
    assert!(
        (40 * 1024..44 * 1024).contains(&size),
        "a 41 KB source: {size}"
    );
    let mut rig = Rig::new(&[choir()]);
    rig.turn(1);
    rig.s.reads.clear();
    assert_eq!(rig.load(), 11);
    assert_eq!(rig.s.reads.len(), 11);
    for (k, &(at, took)) in rig.s.reads.iter().enumerate() {
        assert_eq!(at, k as u32 * 4_096, "pass {k}");
        assert!(took <= 4_096, "pass {k}: {took}");
    }
}

#[test]
fn loaded_row_moves_above_divider() {
    let (h, _) = choir();
    let mut rig = Rig::new(&[choir()]);
    rig.turn(1);
    rig.load();
    let pool = rig.ui.project().pool();
    let id = pool.find_source(h.sref).expect("published");
    let card = [(h.sref.stem(), file_len(&h))];
    assert_eq!(rows(pool, &card).collect::<Vec<_>>(), [SourceRow::Pool(id)]);
    let s = rig.sound();
    assert_eq!(s.source_ref(), Some(h.sref), "the Part plays it");
    assert_eq!(s.params.tape().root, f32::from(h.root));
    assert_eq!(s.params.tape().period, 91.0);
    assert!(pool.source_view(h.sref).is_some());
}

/// private #742: SOURCE on a card row it hasn't loaded plays nothing, as its
/// label says; off the row, the Part's own source plays again.
#[test]
fn an_unloaded_card_row_plays_nothing() {
    let arp = source(1, 6_000, "ARP");
    let mut rig = Rig::new(&[choir()]);
    rig.pool(&[&arp]);
    let id = rig.ui.project().pool().find_source(arp.0.sref).unwrap();
    let heard = |rig: &Rig| {
        let mut out = AudioShared::default();
        out.update_from_project(rig.ui.project(), 0, &mut KnobPublisher::new());
        rig.ui.publish_ui(&mut out);
        out.parts[0].source
    };
    rig.turn(1); // ARP
    assert_eq!(heard(&rig), Some(id));
    rig.turn(1); // CHOIR, on the card
    assert_eq!(rig.band(), "CHOIR · 24K · 1.2 S · 41K");
    assert_eq!(heard(&rig), None, "an unloaded row plays nothing");
    rig.turn(-1); // ARP again
    assert_eq!(heard(&rig), Some(id));
    rig.turn(1);
    // Another page: off the row, ARP reads and plays.
    feed(&mut rig.ui, Input::press(ButtonId::Plus));
    assert_eq!(heard(&rig), Some(id));
}

/// A card row that won't fit whole, on a Part that needs it whole (PING:
/// slice 1 § 5.6), alerts; MIX + PLUS loads nothing and says why.
#[test]
fn wont_fit_alerts() {
    let mut rig = Rig::new(&[choir()]);
    rig.tape(|t| t.set_way(Way::Ping));
    // Fill the pool until the CHOIR won't fit.
    let mut seed = 20;
    while rig.ui.project().pool().free() >= card_cost(file_len(&choir().0)).unwrap() {
        let filler = source(seed, 20_000, "FILL");
        rig.pool(&[&filler]);
        seed += 1;
    }
    rig.turn(100); // past the fillers, the last row
    let SourceState::Card { cost, free, .. } = rig.ui.source_state() else {
        panic!("on the card row: {:?}", rig.ui.source_state());
    };
    assert!(cost > free);
    let words = wont_fit_words(cost, free);
    assert!(
        words.as_str().starts_with("WON'T FIT · NEEDS 41K, "),
        "{}",
        words.as_str()
    );
    // The band draws it in ALERT.
    let fb = screen::render_ui(&rig.ui);
    let alert = chimera_core::ui::theme::ALERT;
    let y = chimera_core::ui::hint::FOCUS_Y;
    assert!((y - 8..=y).any(|y| (12..200).any(|x| fb.at(x, y) == alert)));
    let before = MeterView::of(rig.ui.project().pool(), None);
    rig.mix_plus();
    assert!(!rig.ui.card_pending(), "loads nothing");
    assert_eq!(MeterView::of(rig.ui.project().pool(), None), before);
    assert_eq!(rig.band(), PING_NEEDS_RAM);
}

/// Review Focus 1: a load that doesn't finish (MENU at each pass; the card
/// failing its reads or gone at each pass) leaves the gap and the meter as
/// they were, publishes nothing, and the Part plays its old source; an
/// error reads CARD READ FAILED.
#[test]
fn unfinished_load_leaves_the_arena() {
    let (h, _) = choir();
    let old = source(40, 3_000, "OLD");
    for how in ["menu", "fail", "absent", "short"] {
        for pass in 0..11 {
            let mut rig = Rig::new(&[choir()]);
            rig.pool(&[&old]);
            rig.ui.project_mut().edit_part(P1).sound.source = Some(TapeSource::from(old.0.sref));
            rig.turn(1);
            assert!(matches!(rig.ui.source_state(), SourceState::Card { .. }));
            let pool = rig.ui.project().pool();
            let (free, meter) = (pool.free(), MeterView::of(pool, None));
            rig.mix_plus();
            for _ in 0..pass {
                rig.work();
            }
            assert!(rig.ui.card_pending(), "{how} {pass}: still loading");
            match how {
                "menu" => tap(&mut rig.ui, ButtonId::Menu),
                "fail" => rig.s.fail_reads = true,
                "short" => rig.s.ends_at = 0,
                _ => rig.s.inner.eject(),
            }
            rig.work();
            assert!(!rig.ui.card_pending(), "{how} {pass}: ended");
            let pool = rig.ui.project().pool();
            assert_eq!(pool.free(), free, "{how} {pass}: the gap");
            assert_eq!(MeterView::of(pool, None), meter, "{how} {pass}: the meter");
            assert_eq!(
                pool.find_source(h.sref),
                None,
                "{how} {pass}: nothing published"
            );
            assert_eq!(rig.sound().source_ref(), Some(old.0.sref), "{how} {pass}");
            if how != "menu" {
                assert_eq!(rig.band(), READ_FAILED, "{how} {pass}");
            } else {
                assert!(!rig.ui.in_settings(), "MENU's tap only cancels");
            }
        }
    }
}

#[test]
fn source_memory_recalls() {
    let (a, b) = (source(1, 6_000, "A"), source(2, 7_000, "B"));
    // START 0.2, END 0.6; then END before START (reversed).
    for (start, end) in [(0.2, 0.6), (0.7, 0.1)] {
        let mut rig = Rig::new(&[a.clone(), b.clone()]);
        rig.pool(&[&a, &b]);
        rig.turn(1); // A
        assert_eq!(rig.sound().source_ref(), Some(a.0.sref));
        {
            let p = rig.ui.project_mut().edit_part(P1);
            let settings = p.sound.params.tape_mut().expect("a TAPE Sound");
            (settings.start, settings.end) = (start, end);
            (p.sound.params.pitch.pitch, p.sound.params.pitch.fine) = (7.0, -3.0);
        }
        rig.turn(1); // B, unseen
        let s = rig.sound();
        assert_eq!(s.source_ref(), Some(b.0.sref));
        assert_eq!((s.params.tape().start, s.params.tape().end), (0.0, 1.0));
        assert_eq!(
            (s.params.pitch.pitch, s.params.pitch.fine),
            (7.0, -3.0),
            "kept"
        );
        rig.ui.project_mut().edit_part(P1).sound.params.pitch.pitch = -5.0;
        rig.turn(-1); // A again
        let s = rig.sound();
        assert_eq!(s.source_ref(), Some(a.0.sref));
        assert_eq!((s.params.tape().start, s.params.tape().end), (start, end));
        assert_eq!((s.params.pitch.pitch, s.params.pitch.fine), (7.0, -3.0));
        // A known head's ROOT comes with it.
        assert_eq!(s.params.tape().root, f32::from(a.0.root));
    }
}

#[test]
fn source_memory_is_ram_only() {
    // 33 sources turned: the first one's entry is the one gone.
    let mut m = SourceMemo::EMPTY;
    let mut s = Sound::init(EngineType::Tape);
    for crc in 1..=33 {
        let r = SourceRef {
            crc,
            frames: 64,
            rate: 24_000,
        };
        m.turn(&mut s, r, None);
        s.params.tape_mut().expect("a TAPE Sound").start = crc as f32 / 100.0;
    }
    m.keep(&s);
    assert_eq!(
        m.get(chimera_core::storage::Stem::new(1)),
        None,
        "the oldest went"
    );
    assert_eq!(
        m.get(chimera_core::storage::Stem::new(2)),
        Some(Memo {
            crc: core::num::NonZeroU32::new(2).unwrap(),
            start: 0.02,
            end: 1.0,
            pitch: 0,
            fine: 0
        })
    );
    assert!(m.get(chimera_core::storage::Stem::new(33)).is_some());

    // A save holds no memory, and a load starts it empty.
    let (a, b) = (source(1, 6_000, "A"), source(2, 7_000, "B"));
    let at_a = || {
        let mut rig = Rig::new(&[a.clone(), b.clone()]);
        rig.pool(&[&a, &b]);
        rig.turn(1);
        rig
    };
    let plain = at_a();
    let mut kept = at_a();
    kept.ui
        .project_mut()
        .edit_part(P1)
        .sound
        .params
        .tape_mut()
        .expect("a TAPE Sound")
        .start = 0.5;
    kept.turn(1);
    kept.turn(-1);
    assert_eq!(kept.sound().params.tape().start, 0.5, "remembered");
    kept.ui
        .project_mut()
        .edit_part(P1)
        .sound
        .params
        .tape_mut()
        .expect("a TAPE Sound")
        .start = 0.0;
    assert_eq!(
        project_crc(plain.ui.project()),
        project_crc(kept.ui.project()),
        "no new record"
    );
    // NEW loaded: A → B → A on Part 1 finds no memory of A.
    kept.ui
        .project_mut()
        .edit_part(P1)
        .sound
        .params
        .tape_mut()
        .expect("a TAPE Sound")
        .start = 0.5;
    kept.turn(1);
    kept.load_new();
    load_init(&mut kept.ui, EngineType::Tape);
    kept.pool(&[&a, &b]);
    kept.turn(1);
    assert_eq!(
        kept.sound().params.tape().start,
        0.0,
        "the memo starts empty"
    );
}

/// A card row that takes the gap exactly fits: MIX + PLUS loads it.
#[test]
fn exactly_free_fits() {
    let mut rig = Rig::new(&[choir()]);
    let cost = card_cost(file_len(&choir().0)).unwrap();
    let free = rig.ui.project().pool().free();
    let fill = (free.bytes() - cost.bytes()) as usize - 16;
    let r = SourceRef {
        crc: 0xF111,
        frames: 64,
        rate: 24_000,
    };
    rig.ui
        .project_mut()
        .source_store(r, &vec![0; fill])
        .unwrap();
    assert_eq!(rig.ui.project().pool().free(), cost);
    rig.turn(100);
    assert!(matches!(rig.ui.source_state(), SourceState::Card { .. }));
    let fb = screen::render_ui(&rig.ui);
    let y = chimera_core::ui::hint::FOCUS_Y;
    let alert = chimera_core::ui::theme::ALERT;
    assert!(
        !(y - 8..=y).any(|y| (12..200).any(|x| fb.at(x, y) == alert)),
        "no WON'T FIT"
    );
    rig.load();
    assert_eq!(rig.sound().source_ref(), Some(choir().0.sref));
}

/// The gap a load stages in never moves under it: a pending hole stays
/// open while it loads (no compaction), and a source stored mid-load
/// fails it, publishing nothing.
#[test]
fn a_moved_gap_fails_the_load() {
    use chimera_core::ui::animation::UiTick;
    let (h, _) = choir();
    let (a, b) = (source(1, 6_000, "A"), source(2, 7_000, "B"));
    let mut rig = Rig::new(&[choir()]);
    rig.pool(&[&a, &b]);
    let purged = rig.ui.project_mut().purge_unused_sources(0);
    assert!(purged.freed.bytes() > 0, "A and B pending holes");
    rig.turn(100);
    rig.mix_plus();
    while rig.ui.card_pending() {
        rig.ui.update(UiTick::for_test());
        rig.work();
    }
    assert!(
        rig.ui.project().pool().find_source(h.sref).is_some(),
        "loaded beside the holes"
    );

    let mut rig = Rig::new(&[choir()]);
    rig.turn(1);
    rig.mix_plus();
    rig.work();
    rig.pool(&[&a]);
    rig.work();
    assert!(!rig.ui.card_pending());
    assert_eq!(rig.ui.project().pool().find_source(h.sref), None);
    assert_eq!(rig.band(), READ_FAILED);
}

/// Library spec § Load: the last chunk stages the source and says what
/// it is; only `adopt` publishes it.
#[test]
fn the_last_chunk_does_not_publish_before_adopt() {
    use chimera_core::ui::source_cell::{SourceLoad, StagedStep};
    let (h, d) = choir();
    let mut rig = Rig::new(&[choir()]);
    let srcs = rig.ui.project().pool().source_count();
    let mut l = SourceLoad::start(rig.ui.project_mut(), h.sref.stem(), file_len(&h)).unwrap();
    let ui = &mut rig.ui;
    let last = loop {
        let step = rig
            .card
            .run(&mut rig.s, |s, r| {
                Ok::<_, StoreError>(l.step_staged(s, r, ui.project_mut()))
            })
            .unwrap()
            .result
            .unwrap();
        if step != StagedStep::More {
            break step;
        }
    };
    let StagedStep::Staged(need) = last else {
        panic!("{last:?}");
    };
    assert_eq!((need.r, need.held), (h.sref, held(&h, &d).len()));
    assert!(need.readable());
    let pool = rig.ui.project().pool();
    assert_eq!(pool.source_count(), srcs);
    assert_eq!(pool.find_source(h.sref), None);
}
