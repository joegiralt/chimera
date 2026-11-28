// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! SYSTEM (ADR 0045): theme, MIDI CONFIG (ADR 0080) and last project, read at boot and written on
//! leaving System when RAM differs from what this card is known to hold.

#[path = "../common/mod.rs"]
mod common;

use chimera_core::block::Block;
use chimera_core::orbit::clock::SyncMode;
use chimera_core::storage::{
    AbFile, BootNote, Card, Exit, ExitPlan, FileError, LoadError, ProjectId, Side, SyncError,
    SystemCheck, SystemSettings, SystemSync, encode_system, exit_plan, save_ab,
};
use chimera_core::ui::midi_settings::MidiSettings;
use chimera_core::ui::theme_settings::{
    Accent, Black, Bright, Gamma, PadFollow, Pages, Saver, TextSize, ThemeSettings,
};
use chimera_hal::store::{ByteSink, Dir, FileName, ReadSink, Store, StoreError, VolumeId};
use chimera_hal::testkit::MemStore;
use common::codec_util::{
    SYSTEM_FIXTURE, SYSTEM_MIDI_FIXTURE, fix_crc, record_offsets, system_file,
    system_fixture_settings, system_midi_fixture_settings,
};
use core::ops::ControlFlow;

mod boots;
mod old_systems;
mod records;
mod sync;

/// BRIGHT 40, GAMMA SOFT, ACCENT index 3, BLACK +1, HINTS OFF, INVERT ON, SYNC INT,
/// project 7.
fn settings() -> SystemSettings {
    SystemSettings {
        midi: MidiSettings {
            sync: SyncMode::Int,
            tune: -37,
            // MPE's zones round-trip too (ADR 0252).
            mpe: chimera_core::mpe::Zones::new(9, 4, 24, 96),
            ..MidiSettings::DEFAULT
        }
        .with_push(true)
        .with_echo(false)
        .with_program_in(true),
        theme: ThemeSettings {
            bright: Bright::new(40),
            gamma: Gamma::Soft,
            accent: Accent::ALL[3],
            black: Black::new(1),
            hints: false,
            invert: true,
            saver: Saver::from_index(3),
            pages: Pages::Stack,
            text: TextSize::Large,
            pad_follow: PadFollow::Always,
            algo_first: chimera_core::ui::theme_settings::AlgoFirst::Operator,
        },
        last_project: ProjectId::new(7),
    }
}

/// `bytes` as SYSTEM's `side`, `/CHIMERA` made if need be.
fn put<S: Store>(s: &mut S, side: Side, bytes: &[u8]) {
    let v = s.mount().unwrap();
    s.make_dir(v, Dir::Chimera).unwrap();
    s.write(v, AbFile::SYSTEM.side(side), &mut |k| k.put(bytes))
        .unwrap();
}

struct Collect(Vec<u8>);

impl ReadSink for Collect {
    fn begin(&mut self, _: u32) -> ControlFlow<()> {
        ControlFlow::Continue(())
    }
    fn chunk(&mut self, b: &[u8]) -> ControlFlow<()> {
        self.0.extend_from_slice(b);
        ControlFlow::Continue(())
    }
}

fn get<S: Store>(s: &mut S, side: Side) -> Vec<u8> {
    let v = s.mount().unwrap();
    let mut c = Collect(Vec::new());
    s.read(v, AbFile::SYSTEM.side(side), &mut c).unwrap();
    c.0
}

/// `want` as SYSTEM's next generation on `s`, written as it stands.
fn save(s: &mut MemStore, want: &SystemSettings) {
    Card::new()
        .run(s, |st, r| {
            st.make_dir(r.volume(), Dir::Chimera)?;
            save_ab(
                st,
                r,
                AbFile::SYSTEM,
                &mut SystemCheck::new(),
                None,
                &mut |w| encode_system(want, w),
            )
        })
        .and_then(|o| o.result)
        .unwrap();
}

fn boot<S: Store>(s: &mut S) -> (SystemSettings, Option<BootNote>, Card) {
    let mut card = Card::new();
    let (_, got, note) = SystemSync::boot(&mut card, s);
    (got, note, card)
}

/// How the failing read of SYSTEM.A fails.
#[derive(Clone, Copy, Debug)]
enum Fail {
    /// The card goes away mid-read.
    Io,
    /// Other bytes: the card changed between the passes. Every record
    /// arrives, and only the trailer differs.
    Tampered,
}

/// Fails read number `at` of SYSTEM.A; every other read goes through.
struct ReadFails {
    inner: MemStore,
    reads: u32,
    at: u32,
    how: Fail,
}

impl ReadFails {
    fn new(inner: MemStore, at: u32, how: Fail) -> Self {
        ReadFails {
            inner,
            reads: 0,
            at,
            how,
        }
    }
}

impl Store for ReadFails {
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
        self.inner.list(v, d, f)
    }
    fn read(
        &mut self,
        v: VolumeId,
        f: FileName,
        sink: &mut dyn ReadSink,
    ) -> Result<(), StoreError> {
        if f != AbFile::SYSTEM.side(Side::A) {
            return self.inner.read(v, f, sink);
        }
        self.reads += 1;
        if self.reads != self.at {
            return self.inner.read(v, f, sink);
        }
        let mut c = Collect(Vec::new());
        self.inner.read(v, f, &mut c)?;
        match self.how {
            Fail::Io => Err(StoreError::Io),
            Fail::Tampered => {
                let last = c.0.len() - 1;
                c.0[last] ^= 0x01;
                let _ = sink.begin(c.0.len() as u32);
                let _ = sink.chunk(&c.0);
                Ok(())
            }
        }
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
}

/// `f` with a record of `tag` and `payload` inserted at `at`.
fn with_record(f: &[u8], at: usize, tag: u16, payload: &[u8]) -> Vec<u8> {
    let mut f = f.to_vec();
    let mut rec = tag.to_le_bytes().to_vec();
    rec.extend((payload.len() as u16).to_le_bytes());
    rec.extend(payload);
    f.splice(at..at, rec);
    fix_crc(&mut f);
    f
}

fn boot_bytes(bytes: &[u8]) -> (SystemSettings, Option<BootNote>) {
    let mut s = MemStore::new(1);
    put(&mut s, Side::A, bytes);
    let (got, note, _) = boot(&mut s);
    (got, note)
}
