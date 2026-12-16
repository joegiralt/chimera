// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! A card that holds the stock PreenFM3 libraries boots (ADR 0409,
//! chimera-releases#16): 510 directories, 17,345 files, nine levels.

#[path = "../common/image.rs"]
mod image;
#[path = "../common/tree.rs"]
mod tree;
// `tree`'s random trees draw from it.
#[path = "../common/probe.rs"]
mod probe;

mod card;
mod unit;

use card::{Deepest, GB8, GB16, GB32, Plain, SparseDisk, empty_card, lose, stock_card};
use chimera_core::console::{SweepAsk, ask_sweep};
use chimera_core::errand::Errand;
use chimera_core::project::test_support::{full, save_at};
use chimera_core::project::{Project, ProjectNote, boot_project};
use chimera_core::storage::{Card, ProjectId, SystemSync, boot_sweep};
use chimera_fat::FatStore;
use chimera_hal::store::{Dir, FileName, Files, Mark, Store, StoreError, Sweep, SweepRun};
use std::rc::Rc;
use std::time::Duration;
use unit::{ACCESS, MidBlock, power_on, power_on_slow};

/// The arena's gap at boot, which lends the sweep its bitmap.
const GAP: usize = 153_600;

/// A project saved on `disk`.
fn save(disk: &Rc<SparseDisk>) -> ProjectId {
    let mut project = full().0;
    let mut store = FatStore::new(Plain(disk.clone()));
    let note = save_at(&mut Card::new(), &mut store, &mut project, 1);
    assert!(matches!(note, ProjectNote::Saved(_)), "{note:?}");
    project.meta().file().expect("saved").id()
}

fn mark(disk: &Rc<SparseDisk>) -> Mark {
    let mut store = FatStore::new(Plain(disk.clone()));
    let vol = store.mount().unwrap();
    store.mark(vol).unwrap()
}

/// The saved project's file: the only one of its size.
fn project_file(disk: &Rc<SparseDisk>) -> FileName {
    let mut store = FatStore::new(Plain(disk.clone()));
    let vol = store.mount().unwrap();
    let mut found = None;
    store
        .list(vol, Dir::Projects, &mut |file, _| found = Some(file))
        .unwrap();
    found.expect("a project on the card")
}

/// What a boot did: `None` for a project that loaded.
#[derive(Debug)]
struct Boot {
    sweep: SweepRun,
    note: Option<String>,
    ms: u64,
    reads: u32,
}

/// `synth`'s card work, in its order.
fn boot(disk: &Rc<SparseDisk>, mid_block: MidBlock, last: ProjectId) -> Boot {
    let (mut store, clock) = power_on(disk, mid_block);
    let mut card = Card::new();
    SystemSync::boot(&mut card, &mut store);
    let sweep = boot_sweep(&mut store, Sweep::Free, &mut vec![0; GAP], || ());
    let mut project = Project::boxed().0;
    let note = boot_project(&mut card, &mut store, Some(last), &mut project);
    let seen = Boot {
        sweep,
        note: note.map(|note| note.line().as_str().to_string()),
        ms: clock.ms(),
        reads: clock.reads.get(),
    };
    // `--nocapture` gives ADR 0409's figures.
    println!("{mid_block:?} {seen:?}");
    seen
}

const CARDS: [MidBlock; 2] = [MidBlock::Finishes, MidBlock::TakesCommand];
const TREES: [Deepest; 2] = [Deepest::First, Deepest::Last];

const SIZES: [u32; 3] = [GB8, GB16, GB32];

/// The clusters the mark takes.
const MARK_CLUSTERS: u32 = 1;

/// A card Chimera saved on and never swept, as every stock card is after
/// its first save: the project loads at every boot, and only the first
/// spends time on a sweep.
#[test]
fn a_full_stock_card_boots() {
    for clusters in SIZES {
        for deepest in TREES {
            for mid_block in CARDS {
                let disk = stock_card(clusters, deepest);
                let last = save(&disk);
                assert_eq!(mark(&disk), Mark::Missing);
                let held = disk.held();
                for number in 1..=4 {
                    let seen = boot(&disk, mid_block, last);
                    let what = format!("{clusters} clusters, {deepest:?}, boot {number}: {seen:?}");
                    assert_eq!(seen.note, None, "{what}");
                    let most = if number == 1 { 15_500 } else { 500 };
                    assert!(seen.ms < most, "{what}");
                    assert!(number == 1 || seen.reads < 1_000, "{what}");
                }
                assert_eq!(disk.held(), held + MARK_CLUSTERS, "nothing freed");
            }
        }
    }
}

/// A sweep the user asks for has the time to walk all of it: it frees what
/// was lost, changes no other block, and the mark is clean.
#[test]
fn an_asked_sweep_finishes_on_a_full_stock_card() {
    for clusters in SIZES {
        let disk = stock_card(clusters, Deepest::Last);
        let last = save(&disk);
        boot(&disk, MidBlock::Finishes, last);
        let ask = || {
            let mut store = FatStore::new(Plain(disk.clone()));
            ask_sweep(Errand::HOST, false, &mut store)
        };
        assert_eq!(ask(), SweepAsk::Requested);
        let seen = boot(&disk, MidBlock::Finishes, last);
        assert_eq!(mark(&disk), Mark::Clean, "{seen:?}");
        assert!(seen.ms < 40_000, "{seen:?}");

        let whole = disk.image();
        lose(&disk, 5);
        assert_eq!(ask(), SweepAsk::Requested);
        let seen = boot(&disk, MidBlock::Finishes, last);
        assert!(
            matches!(seen.sweep, SweepRun::Ran { seen: Ok(swept), .. } if swept.freed == 5),
            "{seen:?}"
        );
        assert!(disk.image() == whole, "only the lost clusters changed");
        assert_eq!(seen.note, None);
    }
}

/// A card with nothing but Chimera's files on it, up to 32 GB, sweeps by
/// itself: after its first save, and after a cut.
#[test]
fn an_ordinary_card_is_swept_at_the_boot_after_a_cut() {
    for clusters in SIZES {
        for lost in [0, 5] {
            let disk = empty_card(clusters);
            let last = save(&disk);
            lose(&disk, lost);
            let seen = boot(&disk, MidBlock::Finishes, last);
            assert!(
                matches!(seen.sweep, SweepRun::Ran { seen: Ok(swept), .. } if swept.freed == lost),
                "{clusters} clusters: {seen:?}"
            );
            assert_eq!(mark(&disk), Mark::Clean, "{clusters} clusters");
            assert_eq!(seen.note, None, "{clusters} clusters");
        }
    }
}

/// Any operation may run out of time with a block half out of the card, or
/// not yet begun. The card is there at the next mount, wherever the time
/// ran out, however long the card takes to its first byte.
#[test]
fn a_read_cut_off_mid_block_is_not_no_card() {
    let disk = empty_card(GB16);
    save(&disk);
    let file = project_file(&disk);
    let slow = [5, 20, 90].map(Duration::from_millis);
    let mut missed = Vec::new();
    for mid_block in CARDS {
        for access in [ACCESS].into_iter().chain(slow) {
            let mut cut_off = 0;
            let mut lost = 0;
            for cap in 1..=100 {
                let (mut store, _) = power_on_slow(&disk, mid_block, access);
                let vol = store.mount().unwrap();
                store.cap(Some(cap));
                let timed_out = (0..4).any(|_| {
                    let read = store.read(vol, file, &mut probe::Sink::default());
                    read == Err(StoreError::Timeout)
                });
                store.cap(None);
                cut_off += u32::from(timed_out);
                lost += u32::from(store.mount() != Ok(vol));
            }
            assert!(cut_off > 20, "{access:?}: {cut_off} reads cut off");
            if lost > 0 {
                missed.push(format!("{mid_block:?} {access:?}: {lost} of 100"));
            }
        }
    }
    assert!(missed.is_empty(), "no card after a cut read: {missed:?}");
}

/// The simulated unit reads at the owner's unit's speed (ADR 0410).
#[test]
fn a_block_takes_what_the_unit_measured() {
    let disk = empty_card(GB16);
    let last = save(&disk);
    let seen = boot(&disk, MidBlock::Finishes, last);
    let SweepRun::Ran {
        seen: Ok(swept), ..
    } = seen.sweep
    else {
        panic!("{seen:?}");
    };
    let (compare, count) = (swept.stats.compare_ms, swept.stats.count_ms);
    assert!((3_700..4_000).contains(&compare), "compare {compare} ms");
    assert!((1_750..1_950).contains(&count), "count {count} ms");
}
