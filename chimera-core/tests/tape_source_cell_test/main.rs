// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! TAPE's SOURCE cell (spec § 3, ADR 0093, TAPE Task 17): turned through
//! the pool's sources, a divider, then the card's; MIX + PLUS loads a card
//! row 4 KiB a UI pass behind BUSY, and MENU cancels it; per-source memory
//! in RAM. The Digitakt's SAMPLE SLOT, with the Octatrack's audio pool.

#[path = "../common/mod.rs"]
mod common;
#[path = "../screen/mod.rs"]
mod screen;

use chimera_core::dsp::tape_engine::{Takes, Tron, Way};
use core::ops::ControlFlow;

use chimera_core::dsp::knobs::KnobPublisher;
use chimera_core::dsp::tape_engine::TapeMachine;
use chimera_core::dsp::tape_engine::heads::{Bounds, Sizing, window_end, window_start};
use chimera_core::dsp::tape_engine::params::TapeEngineParams;
use chimera_core::dsp::tape_engine::read::Shape;
use chimera_core::dsp::tape_engine::read::{HeadSpec, head_table};
use chimera_core::instrument::AudioShared;
use chimera_core::name::SoundName;
use chimera_core::params::EngineType;
use chimera_core::preset::Sound;
use chimera_core::project::SourceId;
use chimera_core::project::arena::Cost;
use chimera_core::project::{
    LoadLink, PartId, ProjectSource, ReplaceGuard, SourceRef, project_crc,
};
use chimera_core::storage::source_file;
use chimera_core::storage::{
    Card, CardEvent, SourceHead, SourceLayout, SourceZones, SystemSettings, SystemSync, TapeSource,
    WholeShape, Zone, held_for_file_len, source_crc, source_file_min_len, write_descriptor,
    write_source, zone_set_crc,
};
use chimera_core::stream::layout::StreamFile;
use chimera_core::stream::registry::StreamRegistry;
use chimera_core::stream::stage::heads_for;
use chimera_core::ui::UiState;
use chimera_core::ui::animation::{FRAME_MS, UiTick};
use chimera_core::ui::busy::ToastStep;
use chimera_core::ui::meter::MeterView;
use chimera_core::ui::settings::CardCx;
use chimera_core::ui::source_cell::{
    FRAGMENTED, LoadKind, Memo, PING_NEEDS_RAM, READ_FAILED, SOURCE_MISSING, STREAMS_FULL,
    SourceMemo, SourceRow, card_cost, load_kind, rows, wont_fit_words,
};
use chimera_core::ui::view::SourceState;
use chimera_hal::card_bus::CardFault;
use chimera_hal::store::{
    ByteSink, DeleteSource, Dir, FileName, FileRuns, MAX_RUNS, ReadSink, Runs, RunsError, Store,
    StoreError, VolumeId,
};
use chimera_hal::store::{Seal, synthetic_runs};
use chimera_hal::testkit::MemStore;
use chimera_hal::units::Bytes;
use chimera_hal::units::{BlockCount, Lba};
use chimera_hal::{ButtonId, EncoderId};
use screen::{Input, feed, load_init, tap};

mod card_rows;
#[cfg(all(feature = "card-put", feature = "tuning"))]
mod changed;
mod faults;
mod offered;
mod streamed;

const P1: PartId = PartId::ALL[0];

/// A plain source of `frames` at 24 kHz.
fn source(seed: u8, frames: u32, name: &str) -> (SourceHead, Vec<u8>) {
    // Under the firmware's features streamed loads go through bank 2's door.
    chimera_core::bank2::DOOR_CELL.open_host_if_linked();
    let data: Vec<u8> = (0..3 * frames.div_ceil(2) as usize)
        .map(|i| (i as u32).wrapping_mul(37).wrapping_add(seed as u32) as u8)
        .collect();
    let head = SourceHead {
        sref: SourceRef {
            crc: source_crc(WholeShape::Plain, 1, &data),
            frames,
            rate: 24_000,
        },
        shape: Shape::Plain,
        count: 1,
        root: 5_700 + seed as u16,
        period_q16: 91 << 16,
        name: SoundName::new(name).unwrap(),
    };
    (head, data)
}

/// What the arena holds for it.
fn held(h: &SourceHead, data: &[u8]) -> Vec<u8> {
    let l = SourceLayout::whole(*h).unwrap();
    let mut b = vec![0; l.held_len()];
    let at = write_descriptor(&l, &mut b);
    b[at..].copy_from_slice(data);
    b
}

/// The spec's CHOIR: 1.2 s at 24 kHz, 41K on the meter.
fn choir() -> (SourceHead, Vec<u8>) {
    source(9, 27_648, "CHOIR")
}

/// MemStore, its source reads logged (offset, bytes the sink took), and
/// failing with `Io` while `fail_reads`.
struct Log {
    inner: MemStore,
    reads: Vec<(u32, u32)>,
    fail_reads: bool,
    /// TAPES won't list, and how often it was asked then.
    fail_list: bool,
    lists_failed: u32,
    /// A source's delete fails once its name is off the card.
    delete_breaks: bool,
    /// Source reads from here on give no bytes: a file shorter than listed.
    ends_at: u32,
    /// `runs` finds every file in 33 runs.
    fragmented: bool,
    /// The card IRQ's read fault, as `read_fault` reports it.
    fault: CardFault,
    /// What a `recover` gives: `Ok` mounts, clearing the fault.
    recovery: Result<(), StoreError>,
    recovers: u32,
    /// A streamed source's row, watched: whether it was still in the
    /// registry when the fault cleared (private #610: the card IRQ reads again
    /// from then on, so another card's rows must be gone first).
    watch: Option<(&'static StreamRegistry, SourceId)>,
    live_at_clear: Option<bool>,
    /// The last volume a mount found: another one raises `Moved`, as
    /// `FatStore`'s mount does (private #1083).
    last: Option<VolumeId>,
}

impl Log {
    /// The fault clears: from here on the card IRQ reads.
    fn clear(&mut self) {
        self.fault = CardFault::Clear;
        self.live_at_clear = self.watch.map(|(r, id)| r.get(id).is_some());
    }
}

struct Counted<'a>(&'a mut dyn ReadSink, u32);

impl ReadSink for Counted<'_> {
    fn begin(&mut self, len: u32) -> ControlFlow<()> {
        self.0.begin(len)
    }
    fn chunk(&mut self, b: &[u8]) -> ControlFlow<()> {
        self.1 += b.len() as u32;
        self.0.chunk(b)
    }
}

impl Store for Log {
    fn mount(&mut self) -> Result<VolumeId, StoreError> {
        let v = self.inner.mount()?;
        // As `FatStore`: a pending read fault stays (its recover follows).
        if self.last.is_some_and(|l| l != v) && self.fault == CardFault::Clear {
            self.fault = CardFault::Moved;
        }
        self.last = Some(v);
        Ok(v)
    }
    fn read_fault(&self) -> CardFault {
        self.fault
    }
    fn recover(&mut self) -> Result<VolumeId, StoreError> {
        self.recovers += 1;
        self.recovery?;
        self.mount()
    }
    fn clear_read_fault(&mut self) {
        self.clear();
    }
    fn list(
        &mut self,
        v: VolumeId,
        d: Dir,
        f: &mut dyn FnMut(FileName, u32),
    ) -> Result<(), StoreError> {
        if d == Dir::Tapes && self.fail_list {
            self.lists_failed += 1;
            return Err(StoreError::Io);
        }
        self.inner.list(v, d, f)
    }
    fn read(&mut self, v: VolumeId, f: FileName, s: &mut dyn ReadSink) -> Result<(), StoreError> {
        self.read_at(v, f, 0, s)
    }
    fn read_at(
        &mut self,
        v: VolumeId,
        f: FileName,
        at: u32,
        s: &mut dyn ReadSink,
    ) -> Result<(), StoreError> {
        if f.dir() == Dir::Tapes && self.fail_reads {
            return Err(StoreError::Io);
        }
        let mut c = Counted(s, 0);
        if f.dir() == Dir::Tapes && at >= self.ends_at {
            let _ = c.begin(0);
            self.reads.push((at, 0));
            return Ok(());
        }
        let r = self.inner.read_at(v, f, at, &mut c);
        if f.dir() == Dir::Tapes {
            self.reads.push((at, c.1));
        }
        r
    }
    fn write(
        &mut self,
        v: VolumeId,
        f: FileName,
        b: &mut dyn FnMut(&mut dyn ByteSink) -> Result<(), StoreError>,
    ) -> Result<u32, StoreError> {
        self.inner.write(v, f, b)
    }
    fn delete(&mut self, v: VolumeId, f: FileName) -> Result<(), StoreError> {
        self.inner.delete(v, f)
    }
    fn make_dir(&mut self, v: VolumeId, d: Dir) -> Result<(), StoreError> {
        self.inner.make_dir(v, d)
    }
    fn seal(&mut self, v: VolumeId, f: FileName) -> Result<(), StoreError> {
        self.inner.seal(v, f)
    }
    fn runs(&mut self, v: VolumeId, f: FileName) -> Result<FileRuns, RunsError> {
        if !self.fragmented {
            return self.inner.runs(v, f);
        }
        let mut r = Runs::new();
        for i in 0..MAX_RUNS as u32 + 1 {
            r.push(Lba::new(10 * i), BlockCount::ONE);
        }
        Err(RunsError::Fragmented(r.finish().unwrap_err()))
    }
}

impl DeleteSource for Log {
    fn delete_source(&mut self, vol: VolumeId, file: FileName) -> Result<(), StoreError> {
        self.inner.delete_source(vol, file)?;
        match self.delete_breaks {
            true => Err(StoreError::Io),
            false => Ok(()),
        }
    }
}

struct Rig {
    ui: Box<UiState>,
    s: Log,
    card: Card,
    sync: SystemSync,
    set: SystemSettings,
    link: LoadLink,
}

impl Rig {
    /// Part 1 on TAPE's init at SRC, `on_card` written to the card.
    fn new(on_card: &[(SourceHead, Vec<u8>)]) -> Rig {
        let mut s = Log {
            inner: MemStore::new(1),
            reads: Vec::new(),
            fail_reads: false,
            fail_list: false,
            lists_failed: 0,
            delete_breaks: false,
            ends_at: u32::MAX,
            fragmented: false,
            fault: CardFault::Clear,
            recovery: Ok(()),
            recovers: 0,
            watch: None,
            live_at_clear: None,
            last: None,
        };
        let mut card = Card::new();
        for (h, d) in on_card {
            let w = card.run(&mut s, |s, r| write_source(s, r, h, d)).unwrap();
            w.result.unwrap();
        }
        let (sync, set, _) = SystemSync::boot(&mut card, &mut s);
        let mut ui = Box::new(UiState::new());
        load_init(&mut ui, EngineType::Tape);
        s.reads.clear();
        Rig {
            ui,
            s,
            card,
            sync,
            set,
            link: LoadLink::new(),
        }
    }

    /// One frame's card work.
    fn work(&mut self) {
        let link = &self.link;
        let cx = CardCx {
            card: &mut self.card,
            store: &mut self.s,
            sync: &mut self.sync,
            settings: &mut self.set,
        };
        let _ = self
            .ui
            .card_work(chimera_core::errand::Errand::HOST, cx, link, |swap, _| {
                let _ = swap.settle(link, || false);
            });
    }

    /// `i`, then card work until none is queued but a load.
    fn feed(&mut self, i: Input) {
        feed(&mut self.ui, i);
        while self.ui.card_pending() && !self.loading() {
            self.work();
        }
    }

    fn turn(&mut self, d: i8) {
        self.feed(Input::turn(EncoderId::A, d));
    }

    fn mix_plus(&mut self) {
        feed(&mut self.ui, Input::chord(ButtonId::Mix, ButtonId::Plus));
    }

    fn loading(&self) -> bool {
        self.ui.source_loading()
    }

    /// Passes until the load ends.
    fn load(&mut self) -> usize {
        self.mix_plus();
        let mut n = 0;
        while self.ui.card_pending() {
            self.work();
            n += 1;
        }
        n
    }

    fn load_new(&mut self) {
        let ui = &mut *self.ui;
        let go = match ReplaceGuard::check(ui.project(), ui.template(), ProjectSource::New) {
            Ok(go) => go,
            Err(ask) => ask.into_pending().anyway(ui.project()),
        };
        let link = &self.link;
        let _ = ui.load_project(
            &mut self.card,
            &mut self.s,
            &mut self.sync,
            &mut self.set,
            go,
            link,
            |swap, _| {
                let _ = swap.settle(link, || false);
            },
        );
    }

    fn toast(&mut self) -> Option<String> {
        match self.ui.step_toast(0) {
            ToastStep::Show(line) => Some(line.as_str().into()),
            ToastStep::Idle | ToastStep::Ended => None,
        }
    }

    fn sound(&self) -> &Sound {
        &self.ui.project().part(P1).sound
    }

    fn band(&self) -> String {
        let mut b = chimera_core::ui::fmt::FmtBuf::new();
        self.ui.source_state().text(&mut b);
        b.as_str().into()
    }

    /// Pool sources `held` directly, as a project load leaves them.
    fn pool(&mut self, src: &[&(SourceHead, Vec<u8>)]) {
        for (h, d) in src {
            self.ui
                .project_mut()
                .source_store(h.sref, &held(h, d))
                .unwrap();
        }
    }
}

fn file_len(h: &SourceHead) -> u32 {
    source_file_min_len(h.sref).unwrap()
}

// Streamed loads (slice 1 § 5.6): a source too big for the arena loads as
// its descriptor, head table and heads; the rest stays on the card.

/// 6.25 s at 24 kHz: 225 KB whole, more than the arena.
fn bed(seed: u8) -> (SourceHead, Vec<u8>) {
    source(seed, 150_000, "BED")
}

impl Rig {
    fn tape(&mut self, f: impl FnOnce(&mut TapeEngineParams)) {
        f(self
            .ui
            .project_mut()
            .edit_part(P1)
            .sound
            .params
            .tape_mut()
            .expect("a TAPE Sound"));
    }

    fn params(&self) -> TapeEngineParams {
        *self.sound().params.tape()
    }

    fn registry(&self) -> &'static StreamRegistry {
        self.ui.project().pool().streams().expect("a registry")
    }

    /// One UI frame: its tick, then its card work.
    fn frame(&mut self) {
        self.ui.update(UiTick::for_test());
        self.work();
    }
}

/// The streamed source's row: its head table's heads, each holding the
/// file's samples at its frames.
fn assert_heads(rig: &Rig, src: &(SourceHead, Vec<u8>), want: &[HeadSpec]) {
    let pool = rig.ui.project().pool();
    assert!(pool.streamed(src.0.sref), "streamed");
    let held = pool.held(src.0.sref).expect("held");
    let t = head_table(held).expect("a head table");
    assert_eq!(t.iter().collect::<Vec<_>>(), want);
    for i in 0..t.len() {
        let (h, at) = t.get(i).unwrap();
        let o = 3 * (h.first() / 2) as usize;
        assert_eq!(
            &held[at..at + h.byte_len()],
            &src.1[o..o + h.byte_len()],
            "head {i}"
        );
    }
}
