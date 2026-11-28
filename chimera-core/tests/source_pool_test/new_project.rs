// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

/// NEW frees the sources: three paths to `reset_new`, an arena full of
/// sources, no panic, and NEW pristine with no source left.
#[test]
fn new_frees_the_sources() {
    let fill = |q: &mut Project| {
        let mut i = 0;
        while q.pool().free() > Cost::of(2048) {
            i += 1;
            let room = q.pool().free().bytes() as usize - 16;
            let r = sref(0x9000 + i, 0);
            q.source_store(r, &vec![i as u8; room.min(20_000)]).unwrap();
        }
        assert!(q.pool().source_used() > Cost::of(140 * 1024));
    };
    let fresh = |q: &Project, t: TemplateCrc| {
        assert_eq!(q.pool().source_used(), Cost::default(), "no orphan left");
        assert_eq!(project_status(q, t), ProjectStatus::Pristine);
    };
    let link = LoadLink::new();

    // NEW.
    let (mut q, t) = Project::boxed();
    fill(&mut q);
    let go = new_go(&q, t);
    let out = load_project(&mut Card::new(), &mut MemStore::new(1), &mut q, go, &link);
    assert!(out.swap.is_some());
    fresh(&q, t);

    // A failed load: pass 2 sees another card.
    let (mut src, _) = Project::boxed();
    let mut mem = MemStore::new(1);
    let mut card = Card::new();
    assert!(matches!(
        save_at(&mut card, &mut mem, &mut src, 1),
        ProjectNote::Saved(_)
    ));
    let id = ProjectId::new(1).unwrap();
    let mut s = FlipOnSecondRead::new(mem, project_file(id).side(Side::A));
    let (mut q, t) = Project::boxed();
    fill(&mut q);
    let vol = s.mount().unwrap();
    let go = ReplaceGuard::check(&q, t, ProjectSource::File { id, vol })
        .unwrap_or_else(|n| n.into_pending().anyway(&q));
    let out = load_project(&mut card, &mut s, &mut q, go, &link);
    assert_eq!(out.note, Some(ProjectNote::LoadFailed(Subject::File(id))));
    fresh(&q, t);

    // Boot's fallback: the last project isn't on the card.
    let (mut q, t) = Project::boxed();
    fill(&mut q);
    let mut s = MemStore::new(1);
    let last = Some(ProjectId::new(7).unwrap());
    assert!(boot_project(&mut Card::new(), &mut s, last, &mut q).is_some());
    fresh(&q, t);
}

/// A source still sounding at NEW is retired, not freed under its voice.
#[test]
fn new_retires_a_sounding_source() {
    let (mut q, t) = Project::boxed();
    let r = sref(77, 8000);
    let id = store(&mut q, r);
    let cost = q.pool().source(id).unwrap().cost();
    let mut au = Audio::of(&q);
    au.note_on(id, audio(r).len());
    au.block();
    let go = new_go(&q, t);
    let _ = load_project(
        &mut Card::new(),
        &mut MemStore::new(1),
        &mut q,
        go,
        &LoadLink::new(),
    );
    assert!(q.pool().source(id).is_none(), "out of the index");
    assert_eq!(pending(&q), cost, "its bytes kept");
    assert_eq!(project_status(&q, t), ProjectStatus::Pristine);
    while au.sounding() != 0 {
        au.block();
        q.sources_pass_with(|| false);
    }
    assert_eq!(au.voices[0].out, audio(r), "never cut");
    au.block();
    pass(&mut q, &mut au);
    assert_eq!(q.pool().source_used(), Cost::default());
}

/// F10: an unused absent entry alone is nothing to offer; a purge with
/// nothing unused moves nothing, `rev` included.
#[test]
fn absent_alone_is_not_offered() {
    let (mut p, _) = Project::boxed();
    let r = sref(88, 100);
    p.source_absent(r).unwrap();
    assert_eq!(p.unused_sources().count, 0);
    assert_eq!(p.purge_unused_sources(0), Purged::default());
    assert!(
        p.pool().find_source(r).is_none(),
        "the absent entry goes with a purge"
    );
    let rev = p.rev();
    assert_eq!(p.purge_unused_sources(0), Purged::default());
    assert_eq!(p.rev(), rev, "nothing unused: no bump");
}
