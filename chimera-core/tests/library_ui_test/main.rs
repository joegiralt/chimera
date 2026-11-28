// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! The Sound library in the UI (library spec § Browser, § Save, § Load):
//! the PROJECT/LIBRARY tab on B, the card jobs behind BUSY, the guard's
//! prompt, NAMING and SETTINGS › PART › SAVE TO LIBRARY; a pending load
//! blocks every other card start, and MENU cancels it.

#[path = "../common/mod.rs"]
mod common;
#[path = "../screen/mod.rs"]
mod screen;

use chimera_core::dsp::tape_engine::read::{DESC_LEN, Shape};
use chimera_core::factory;
use chimera_core::name::SoundName;
use chimera_core::params::EngineType;
use chimera_core::preset::Sound;
use chimera_core::project::test_support::set_free_to;
use chimera_core::project::{
    LoadLink, PartId, ProjectStatus, SoundStatus, SourceRef, save_library_sound, sound_status,
};
use chimera_core::storage::{
    BuildStamp, Card, FileKind, Generation, Header, LibId, RecordTag, SourceHead, SystemSettings,
    SystemSync, WholeShape, encode_library_sound, source_crc, write_file, write_source,
};
use chimera_core::ui::UiState;
use chimera_core::ui::busy::ToastStep;
use chimera_core::ui::library::BrowserTab as Tab;
use chimera_core::ui::nav::Location;
use chimera_core::ui::settings::part::Offer;
use chimera_core::ui::settings::prompt::LibraryAnswer;
use chimera_core::ui::settings::{AskKind, CardCx};
use chimera_hal::store::{ByteSink, Dir, FileName, ReadSink, Store, StoreError, VolumeId};
use chimera_hal::testkit::MemStore;
use chimera_hal::{ButtonId, EncoderId};
use common::codec_util::{VecSink, fix_crc, record_offsets};
use common::tape::{held_plain, sine};
use screen::{Input, feed, tap};

mod library_loads;
mod tape_loads;

// The card changed over USB between the listing and EDIT (review focus
// 4): the console's `rm` and `put --over` against a listed page.
#[cfg(feature = "card-put")]
mod console_edits;
mod factory_tab;
mod kit;

const P1: PartId = PartId::ALL[0];
const ST: BuildStamp = BuildStamp::new("0.1.0", "02e440e2", false);

/// MemStore, its reads and listings counted.
struct Counted {
    inner: MemStore,
    reads: usize,
    /// TAPES listings so far; past `hide_tapes` they list nothing.
    tapes: usize,
    hide_tapes: usize,
    /// Reads past this many fail with `Io`.
    fail_after: usize,
    /// Writes and deletes so far.
    writes: usize,
}

impl Store for Counted {
    fn clear_read_fault(&mut self) {}
    fn mount(&mut self) -> Result<VolumeId, StoreError> {
        self.inner.mount()
    }
    fn list(
        &mut self,
        v: VolumeId,
        d: Dir,
        f: &mut dyn FnMut(FileName, u32),
    ) -> Result<(), StoreError> {
        self.reads += 1;
        if d == Dir::Tapes {
            self.tapes += 1;
            if self.tapes > self.hide_tapes {
                return Ok(());
            }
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
        self.reads += 1;
        if self.reads > self.fail_after {
            return Err(StoreError::Io);
        }
        self.inner.read_at(v, f, at, s)
    }
    fn write(
        &mut self,
        v: VolumeId,
        f: FileName,
        b: &mut dyn FnMut(&mut dyn ByteSink) -> Result<(), StoreError>,
    ) -> Result<u32, StoreError> {
        self.writes += 1;
        self.inner.write(v, f, b)
    }
    fn delete(&mut self, v: VolumeId, f: FileName) -> Result<(), StoreError> {
        self.writes += 1;
        self.inner.delete(v, f)
    }
    fn make_dir(&mut self, v: VolumeId, d: Dir) -> Result<(), StoreError> {
        self.inner.make_dir(v, d)
    }
    fn seal(&mut self, v: VolumeId, f: FileName) -> Result<(), StoreError> {
        self.inner.seal(v, f)
    }
    fn runs(
        &mut self,
        v: VolumeId,
        f: FileName,
    ) -> Result<chimera_hal::store::FileRuns, chimera_hal::store::RunsError> {
        self.inner.runs(v, f)
    }
}

struct Rig {
    ui: Box<UiState>,
    st: Counted,
    card: Card,
    sync: SystemSync,
    set: SystemSettings,
    link: LoadLink,
}

/// Bank 2's door open, as the unit plays it, for every test here: under
/// `bank2` the cell is the process's, and a closed one beside an open one
/// made these flip (private #1060 item 6). The closed door's own tests are
/// `kit_library_closed_test`.
fn open_door() {
    chimera_core::bank2::DOOR_CELL.open_host_if_linked();
}

impl Rig {
    fn new() -> Rig {
        open_door();
        let mut st = Counted {
            inner: MemStore::new(1),
            reads: 0,
            tapes: 0,
            hide_tapes: usize::MAX,
            fail_after: usize::MAX,
            writes: 0,
        };
        let mut card = Card::new();
        let (sync, set, _) = SystemSync::boot(&mut card, &mut st);
        Rig {
            ui: Box::new(UiState::new()),
            st,
            card,
            sync,
            set,
            link: LoadLink::new(),
        }
    }

    /// One pass of card work.
    fn one_pass(&mut self) {
        let link = &self.link;
        let cx = CardCx {
            card: &mut self.card,
            store: &mut self.st,
            sync: &mut self.sync,
            settings: &mut self.set,
        };
        let _ = self
            .ui
            .card_work(chimera_core::errand::Errand::HOST, cx, link, |swap, _| {
                let _ = swap.settle(link, || false);
            });
    }

    /// Passes until no card work is pending.
    fn work(&mut self) {
        for _ in 0..200 {
            if !self.ui.card_pending() {
                return;
            }
            self.one_pass();
        }
        panic!("card work never ended");
    }

    fn feed(&mut self, i: Input) {
        feed(&mut self.ui, i);
    }

    fn press(&mut self, b: ButtonId) {
        self.feed(Input::press(b));
    }

    fn turn(&mut self, e: EncoderId, d: i8) {
        self.feed(Input::turn(e, d));
    }

    /// Part 1's Sound rung, the LIBRARY tab.
    fn open_library(&mut self) {
        self.feed(Input::chord(ButtonId::Edit, ButtonId::B1));
        self.turn(EncoderId::B, 1);
        assert_eq!(self.ui.lib_tab(), Tab::Library);
    }

    /// Part 1's Sound rung, the FACTORY tab.
    fn open_factory(&mut self) {
        self.feed(Input::chord(ButtonId::Edit, ButtonId::B1));
        self.turn(EncoderId::B, 2);
        assert_eq!(self.ui.lib_tab(), Tab::Factory);
    }

    /// The listed page's ids, in its order, and its paging rows.
    fn page(&self) -> (Vec<u32>, bool, bool) {
        let p = self.ui.library_page_for_test().expect("listed");
        let ids = p.entries().iter().flatten().map(|e| e.id.get()).collect();
        (ids, p.prev, p.next)
    }

    fn toast(&mut self) -> String {
        match self.ui.step_toast(0) {
            ToastStep::Show(l) => l.as_str().into(),
            s => panic!("no toast: {s:?}"),
        }
    }

    fn reads(&self) -> usize {
        self.st.reads
    }

    fn sounds(&mut self) -> Vec<u32> {
        let v = self.st.inner.mount().unwrap();
        let mut ids = Vec::new();
        let _ = self.st.inner.list(v, Dir::Sounds, &mut |f, _| {
            if f.ext() == b"A" {
                let stem = core::str::from_utf8(f.stem()).unwrap();
                ids.push(stem[1..].parse().unwrap());
            }
        });
        ids.sort_unstable();
        ids
    }

    /// `s` saved to the library by the engine, as another build would.
    fn library_with(&mut self, s: &Sound) -> LibId {
        save_library_sound(&mut Card::new(), &mut self.st.inner, s, s.name, &ST)
            .out
            .unwrap()
            .into()
    }

    /// `bytes` as `S<id>.A`.
    fn put_raw(&mut self, id: u32, bytes: &[u8]) {
        let v = self.st.inner.mount().unwrap();
        let _ = self.st.inner.make_dir(v, Dir::Chimera);
        let _ = self.st.inner.make_dir(v, Dir::Sounds);
        let id = LibId::new(id).unwrap();
        let f = FileName::new(Dir::Sounds, &id.stem(), b"A").unwrap();
        self.st
            .inner
            .write(v, f, &mut |s: &mut dyn ByteSink| s.put(bytes))
            .unwrap();
    }

    /// The LIBRARY row under the cursor, as its id.
    fn cursor_id(&self) -> Option<u32> {
        self.ui.library_cursor_id_for_test().map(LibId::get)
    }

    /// EDIT on LIBRARY's first row, then the job.
    fn start_load(&mut self) {
        self.open_library();
        self.work();
        self.press(ButtonId::Edit);
    }

    fn answer(&mut self, a: LibraryAnswer) {
        let i = [
            LibraryAnswer::SavePartFirst,
            LibraryAnswer::Replace,
            LibraryAnswer::Cancel,
        ]
        .iter()
        .position(|&x| x == a)
        .unwrap();
        self.turn(EncoderId::A, i as i8);
        tap(&mut self.ui, ButtonId::Edit);
        assert!(!self.ui.prompt_open());
    }

    fn edit_part(&mut self) {
        self.ui
            .project_mut()
            .edit_part(P1)
            .sound
            .params
            .filter
            .cutoff *= 0.5;
    }

    fn counts(&self) -> (usize, usize) {
        let pool = self.ui.project().pool();
        (pool.source_count(), pool.sound_count())
    }
}

/// Factory Sound `i` renamed, so NEW's copy of it doesn't dedupe.
fn factory_sound(i: usize) -> Sound {
    let mut s = factory::factory_sound(i).unwrap();
    s.name = SoundName::new(&format!("LIB {i}")).unwrap();
    s
}

const FRAMES: u32 = 9_600;

/// A Plain sine source of `period`, its head and samples.
fn source(period: f32) -> (SourceHead, Vec<u8>) {
    let data = held_plain(&sine(48_000, period, FRAMES), 48_000)[DESC_LEN..].to_vec();
    let h = SourceHead {
        sref: SourceRef {
            crc: source_crc(WholeShape::Plain, 1, &data),
            frames: FRAMES,
            rate: 48_000,
        },
        shape: Shape::Plain,
        count: 1,
        root: 6_000,
        period_q16: 0,
        name: SoundName::new("SINE").unwrap(),
    };
    (h, data)
}

/// A TAPE Sound on source `period` saved, its `.SRC` on the card.
fn tape_library(r: &mut Rig, period: f32, name: &str) -> SourceRef {
    let (h, data) = source(period);
    Card::new()
        .run(&mut r.st.inner, |s, rd| write_source(s, rd, &h, &data))
        .unwrap()
        .result
        .unwrap();
    let mut s = Sound::init(EngineType::Tape);
    s.pick_source(&h, None);
    s.name = SoundName::new(name).unwrap();
    r.library_with(&s);
    h.sref
}

/// An Algo INIT stamped, with an unknown record after its routes: one
/// skip on load.
fn skip_file() -> Vec<u8> {
    let s = Sound::init(EngineType::Algo);
    let h = Header {
        kind: FileKind::Sound,
        generation: Generation::FIRST,
        name: Some(SoundName::new("SKIPS").unwrap()),
    };
    let mut sink = VecSink(Vec::new());
    write_file(&mut sink, &h, &mut |w| {
        encode_library_sound(&s, &ST, None, w)
    })
    .unwrap();
    let mut f = sink.0;
    let o = record_offsets(&f);
    let i = o[..o.len() - 1]
        .iter()
        .position(|&p| u16::from_le_bytes([f[p], f[p + 1]]) == RecordTag::Routes.code())
        .unwrap();
    let mut rec = 0x0070u16.to_le_bytes().to_vec();
    rec.extend(4u16.to_le_bytes());
    rec.extend([0; 4]);
    f.splice(o[i + 1]..o[i + 1], rec);
    fix_crc(&mut f);
    f
}

fn stamped(s: &Sound) -> Vec<u8> {
    let h = Header {
        kind: FileKind::Sound,
        generation: Generation::FIRST,
        name: Some(s.name),
    };
    let mut sink = VecSink(Vec::new());
    write_file(&mut sink, &h, &mut |w| {
        encode_library_sound(s, &ST, None, w)
    })
    .unwrap();
    sink.0
}
