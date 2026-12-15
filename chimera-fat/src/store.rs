// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! `Store` over the FAT core: the card is mounted per operation, its
//! `VolumeId` checked, and every block bounded to the partition. Errors are
//! mapped here, and a device error re-inits the card.

use crate::blocks::{BLOCK, Blocks, FsError};
use crate::fat::{FatCache, Orphan, Stale, Table};
use crate::fs::{Fs, Place, Sealed};
use crate::mark::{self, CLEAN};
use crate::sd_addr::AddrMode;
use crate::sweep::{self, Fail};
use crate::volume::{Layout, first_partition, layout};
use chimera_hal::card_bus::CardFault;
use chimera_hal::store::{
    BANK1_IMAGE, ByteSink, DeleteSource, Dir, Doubt, FileName, FileRuns, Files, Mark, ReadSink,
    Runs, RunsError, Seal, Store, StoreError, Strike, Sweep, SweepSeen, SweepStats, Swept, Trigger,
    VolumeId,
};
use chimera_hal::units::{BlockCount, Bytes, Lba, Millis};
use embedded_hal::delay::DelayNs;
use embedded_hal::spi::SpiDevice;
use embedded_sdmmc::{Block, BlockDevice, BlockIdx, SdCard, SdCardError};

/// A block device `FatStore` can drive: it arms deadlines, re-inits after
/// errors and classifies its own faults.
pub trait Medium: BlockDevice {
    /// Arm the medium's deadline for one `Store` operation.
    fn start_op(&self) {}
    /// After an error: wake, slow clock, re-acquire on the next access.
    /// `Busy`: the bus was the streams', the card untouched.
    fn reinit(&self) -> Result<(), StoreError> {
        Ok(())
    }
    /// The volume opened: fast clock. `Busy` as `reinit`.
    fn mounted(&self) -> Result<(), StoreError> {
        Ok(())
    }
    /// Each operation armed from now on ends after `ms` in all; `None`:
    /// the medium's own cap.
    fn cap(&self, _ms: Option<u32>) {}
    fn classify(&self, _e: &Self::Error) -> StoreError {
        StoreError::Io
    }
    /// Ms since this operation's `start_op`, as of its last transaction:
    /// the sweep's phase times. 0 where nothing counts.
    fn elapsed_ms(&self) -> u32 {
        0
    }
    /// How the card addresses a block, once acquired.
    fn addr_mode(&self) -> Option<AddrMode> {
        None
    }
    /// The streams' reads faulted (`Store::read_fault`).
    fn read_fault(&self) -> CardFault {
        CardFault::Clear
    }
    /// `Store::clear_read_fault`.
    fn clear_read_fault(&self) {}
    /// A mount found another volume than the last: `CardFault::Moved`,
    /// only over `Clear` (`CardBus::raise_moved`).
    fn moved(&self) {}
}

/// Where the SD bus is: acquiring at the init clock under `SD_ACQUIRE_MS`,
/// or moving data at the fast clock under `SD_IDLE_MS`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BusPhase {
    Acquire,
    Data,
}

/// The SD SPI bus's clock and deadline, beside its `SpiDevice`.
pub trait SdBus {
    /// ≥ 74 clocks with CS high, at the init clock.
    fn wake(&mut self);
    /// `sd::drain`, with CS low, at the init clock.
    fn drain(&mut self);
    fn set_phase(&mut self, p: BusPhase);
    fn phase(&self) -> BusPhase;
    /// Arm the phase's deadline.
    fn start_op(&mut self);
    /// `Medium::cap`.
    fn set_cap(&mut self, _ms: Option<u32>) {}
    fn timed_out(&self) -> bool;
    /// `Medium::elapsed_ms`.
    fn elapsed_ms(&self) -> u32 {
        0
    }
}

/// The deadline, if it passed: no card while acquiring, a timeout after.
fn deadline<S: SpiDevice<u8> + SdBus, D: DelayNs>(sd: &SdCard<S, D>) -> Option<StoreError> {
    sd.spi(|s| {
        s.timed_out().then_some(match s.phase() {
            BusPhase::Acquire => StoreError::NoCard,
            BusPhase::Data => StoreError::Timeout,
        })
    })
}

impl<S: SpiDevice<u8> + SdBus, D: DelayNs> Medium for SdCard<S, D> {
    fn start_op(&self) {
        self.spi(|s| s.start_op());
    }

    fn reinit(&self) -> Result<(), StoreError> {
        self.spi(|s| {
            let was = s.phase();
            s.set_phase(BusPhase::Acquire);
            // Only a mounted card has a block to finish; an empty slot
            // answers as fast as before (private #186), and one pulled out
            // takes 0.1 s more, once.
            if was == BusPhase::Data {
                s.drain();
            }
            s.wake();
        });
        self.mark_card_uninit();
        Ok(())
    }

    fn mounted(&self) -> Result<(), StoreError> {
        self.spi(|s| s.set_phase(BusPhase::Data));
        Ok(())
    }

    fn cap(&self, ms: Option<u32>) {
        self.spi(|s| s.set_cap(ms));
    }

    fn elapsed_ms(&self) -> u32 {
        self.spi(|s| s.elapsed_ms())
    }

    fn addr_mode(&self) -> Option<AddrMode> {
        self.get_card_type().map(AddrMode::of)
    }

    // Out of line: one copy for `fault`, `mount` and `probe`.
    #[inline(never)]
    fn classify(&self, e: &SdCardError) -> StoreError {
        match e {
            SdCardError::CardNotFound => StoreError::NoCard,
            SdCardError::Transport
            | SdCardError::TimeoutReadBuffer
            | SdCardError::TimeoutWaitNotBusy
            | SdCardError::TimeoutCommand(_)
            | SdCardError::TimeoutACommand(_) => deadline(self).unwrap_or(StoreError::Io),
            _ => StoreError::Io,
        }
    }
}

/// The most of the FAT `make_room` reads: 1 MB, an estimated 1.5 s on the
/// unit's card; 8 GB of 32 KB clusters on FAT32.
const ROOM_SECTORS: u32 = 2_048;
/// And the longest it reads it for, however slow the card or busy the bus:
/// far under an operation's cap, so it never ends in a card fault.
const ROOM_MS: Millis = Millis::new(2_000);

/// What a sweep has to free what it found, after its patience: a FAT pass
/// (3.2 s on a 32 GB card) and its writes.
const FREE_MS: Millis = Millis::new(10_000);

/// Why a partition block access failed.
enum PartError<E> {
    Dev(E),
    /// At or past the volume's end: never sent to the device.
    Outside,
}

/// The mounted volume's blocks, numbered from its boot sector.
struct Part<'a, D> {
    dev: &'a D,
    lba: u32,
    blocks: u32,
    /// The clean mark's block: `mark::DIRTY` lands there before the first
    /// write, then this is `None`.
    dirty: Option<u32>,
}

impl<D: BlockDevice> Part<'_, D> {
    fn at(&self, lba: u32) -> Result<BlockIdx, PartError<D::Error>> {
        (lba < self.blocks)
            .then(|| self.lba.checked_add(lba))
            .flatten()
            .map(BlockIdx)
            .ok_or(PartError::Outside)
    }
}

// The device takes `Block`s, which aren't `[u8; 512]`: each access copies
// through one on the stack.
impl<D: BlockDevice> Blocks for Part<'_, D> {
    type Error = PartError<D::Error>;

    fn read(&mut self, lba: u32, buf: &mut [u8; BLOCK]) -> Result<(), Self::Error> {
        let at = self.at(lba)?;
        let mut b = [Block::new()];
        self.dev.read(&mut b, at).map_err(PartError::Dev)?;
        *buf = b[0].contents;
        Ok(())
    }

    fn write(&mut self, lba: u32, buf: &[u8; BLOCK]) -> Result<(), Self::Error> {
        if let Some(mark) = self.dirty {
            let at = self.at(mark)?;
            self.dev
                .write(
                    &[Block {
                        contents: mark::dirty(),
                    }],
                    at,
                )
                .map_err(PartError::Dev)?;
            self.dirty = None;
        }
        let at = self.at(lba)?;
        self.dev
            .write(&[Block { contents: *buf }], at)
            .map_err(PartError::Dev)
    }
}

/// Why a `ReadOnly` access failed.
enum RoError<E> {
    Dev(E),
    /// A write: never sent.
    Refused,
    /// The sweep's time to look is up: nothing sent.
    Late,
}

/// The sweep's blocks while it only reads, and for all of a dry run:
/// every write is refused before it reaches the card, and every read once
/// `late` says so. The sweep then ends between two blocks, the card idle;
/// the medium's own deadline would end it inside one (ADR 0409).
struct ReadOnly<B, L> {
    blocks: B,
    late: L,
}

impl<B: Blocks, L: Fn() -> bool> Blocks for ReadOnly<B, L> {
    type Error = RoError<B::Error>;

    fn read(&mut self, lba: u32, buf: &mut [u8; BLOCK]) -> Result<(), Self::Error> {
        if (self.late)() {
            return Err(RoError::Late);
        }
        self.blocks.read(lba, buf).map_err(RoError::Dev)
    }

    /// Never asked: the read phases don't write. A bug, if it is.
    fn write(&mut self, _lba: u32, _buf: &[u8; BLOCK]) -> Result<(), Self::Error> {
        debug_assert!(false, "a write in the sweep's read phases");
        Err(RoError::Refused)
    }
}

/// A value that holds only for the volume it was taken on.
struct Keyed<T>(Option<(VolumeId, T)>);

impl<T> Keyed<T> {
    const fn new() -> Self {
        Self(None)
    }

    /// Takes the value if it is `id`'s; another volume's is dropped.
    fn for_volume(&mut self, id: VolumeId) -> Option<T> {
        self.0.take().filter(|(of, _)| *of == id).map(|(_, v)| v)
    }

    fn set(&mut self, id: VolumeId, v: T) {
        self.0 = Some((id, v));
    }
}

/// A FAT16/FAT32 card behind `Store`. Its RAM: one block buffer, the FAT
/// cache, and, each for the volume it was taken on, the allocator's hint
/// a FAT sector FAT 2 missed, and a chain a failed write left.
pub struct FatStore<D: Medium> {
    dev: D,
    buf: [u8; BLOCK],
    fat: FatCache,
    hint: Keyed<u32>,
    stale: Keyed<Stale>,
    orphan: Keyed<Orphan>,
    /// Files the streams read: `write` and `delete` refuse them.
    streamed: fn(FileName) -> bool,
    /// The volume the last mount found: another one is `Medium::moved`.
    last: Option<VolumeId>,
    /// Where the last operation, a read, stopped: every other drops it.
    place: Keyed<Place>,
}

type FsResult<T, D> = Result<T, FsError<PartError<<D as BlockDevice>::Error>>>;

impl<D: Medium> FatStore<D> {
    pub fn new(dev: D) -> Self {
        Self {
            dev,
            buf: [0; BLOCK],
            fat: FatCache::new(),
            hint: Keyed::new(),
            stale: Keyed::new(),
            orphan: Keyed::new(),
            streamed: |_| false,
            last: None,
            place: Keyed::new(),
        }
    }

    /// `streamed(file)` true: `write` and `delete` refuse `file` with
    /// `Streaming`, touching nothing (the stream registry's rows).
    pub fn guard_streamed(&mut self, streamed: fn(FileName) -> bool) {
        self.streamed = streamed;
    }

    pub fn device(&self) -> &D {
        &self.dev
    }

    /// `Fs::remove_dir` on the card, if it is still `vol`.
    pub fn remove_dir(&mut self, vol: VolumeId, dir: Dir) -> Result<bool, StoreError> {
        self.change(vol, |fs| fs.remove_dir(dir))
    }

    /// `Fs::free_bytes` on the card, if it is still `vol`.
    pub fn free_bytes(&mut self, vol: VolumeId) -> Result<u64, StoreError> {
        self.run(vol, |fs, _| fs.free_bytes())
    }

    /// `Fs::aim` on the card, if it is still `vol`: kept for its next write.
    pub fn aim(&mut self, vol: VolumeId, per_mille: u16) -> Result<(), StoreError> {
        self.run(vol, |fs, _| {
            fs.aim(per_mille);
            Ok(())
        })
    }

    /// Before `file`, of `bytes`, is written: the allocator starts where they
    /// lie free in one row, so the file can stream (`MAX_RUNS`,
    /// private #769); no such row within `ROOM_SECTORS` and `ROOM_MS`: at
    /// the longest one there. Reads only. Inline: the board's bank-2 caller
    /// holds it.
    #[inline(always)]
    pub fn make_room(
        &mut self,
        vol: VolumeId,
        file: FileName,
        bytes: Bytes,
    ) -> Result<(), StoreError> {
        let (lba, layout, now, mut hint) = self.open_op(vol)?;
        let dev = &self.dev;
        let mut part = Part {
            dev,
            lba,
            blocks: layout.blocks(),
            dirty: None,
        };
        let mut left = ROOM_SECTORS;
        let made = Fs::new(&mut part, layout, &mut self.fat, &mut self.buf, &mut hint).make_room(
            file,
            bytes,
            || {
                let late = left == 0 || dev.elapsed_ms() >= ROOM_MS.get();
                left = left.saturating_sub(1);
                late
            },
        );
        self.close_op(now, hint);
        made.map_err(|e| self.op_error(e))
    }

    /// `Fs::runs` on the card, if it is still `vol`, each run's first block
    /// on the device, and the file's seal: for raw reads that bypass the
    /// FAT. A run whose LBA overflows u32 (a corrupt partition offset)
    /// refuses the file, `Corrupt`, and `f` sees no more. So does one past
    /// the card's real end: the file's last block on the device is read
    /// once, and one the card won't give refuses the file alone, with no
    /// re-init (private #710, `probe`).
    pub fn runs(
        &mut self,
        vol: VolumeId,
        file: FileName,
        f: &mut dyn FnMut(u32, u32),
    ) -> Result<(u32, Seal), StoreError> {
        let mut past = false;
        let mut end = 0;
        let got = self.run(vol, |fs, lba| {
            fs.runs(file, &mut |at, n| {
                let first = lba.checked_add(at);
                let last = first.and_then(|a| a.checked_add(n.saturating_sub(1)));
                match (first, last) {
                    (Some(a), Some(last)) if !past => {
                        end = last.max(end);
                        f(a, n);
                    }
                    _ => past = true,
                }
            })
        })?;
        if past {
            return Err(StoreError::Corrupt);
        }
        self.probe(end)?;
        Ok(got)
    }

    /// Device block `lba` can be read, at the second try at most. `Corrupt`:
    /// it can't, and the card still gives block 0, so `lba` is past its end.
    /// Any other failure (the bus busy, a timeout, a card that gives
    /// nothing) is that failure, as every operation's.
    #[inline(never)]
    fn probe(&mut self, lba: u32) -> Result<(), StoreError> {
        let Err(error) = self.read(lba) else {
            return Ok(());
        };
        if matches!(self.dev.classify(&error), StoreError::Io) {
            if self.read(lba).is_ok() {
                return Ok(());
            }
            if self.read(0).is_ok() {
                return Err(StoreError::Corrupt);
            }
        }
        Err(self.op_error(FsError::Dev(PartError::Dev(error))))
    }

    /// The lost-cluster sweep (private #360): `Store::sweep`, one operation under
    /// the card's deadlines. `DryRun` reads through `ReadOnly` and never
    /// heals: no stale sector or orphan is touched, no FSInfo patched.
    /// Looking ends after `why`'s patience; freeing then has `FREE_MS`.
    pub fn sweep(
        &mut self,
        vol: VolumeId,
        mode: Sweep,
        why: Trigger,
        marks: &mut [u8],
    ) -> SweepSeen {
        let patience = why.patience();
        self.dev.cap(Some(patience.saturating_add(FREE_MS).get()));
        let seen = self.sweep_for(vol, mode, patience, marks);
        self.dev.cap(None);
        seen
    }

    fn sweep_for(
        &mut self,
        vol: VolumeId,
        mode: Sweep,
        patience: Millis,
        marks: &mut [u8],
    ) -> SweepSeen {
        let mut stats = SweepStats::default();
        self.dev.start_op();
        self.place = Keyed::new();
        if let Err(e) = self.read(0) {
            return Err((self.read_doubt(&e), stats));
        }
        let (lba, layout, now) = self.identify().map_err(|e| (Doubt::Card(e), stats))?;
        if now != vol {
            return Err((Doubt::Card(StoreError::VolumeChanged(now)), stats));
        }
        stats.spc = layout.blocks_per_cluster();
        stats.clusters = layout.clusters();
        stats.fat_bytes = layout.fat1().len() as u32 * BLOCK as u32;
        if !sweep::has_room(&layout, marks) {
            return Err((Doubt::NoRoom, stats));
        }
        let dev = &self.dev;
        let mut ro = ReadOnly {
            blocks: Part {
                dev,
                lba,
                blocks: layout.blocks(),
                dirty: None,
            },
            late: || dev.elapsed_ms() >= patience.get(),
        };
        // FAT 2's copy of the one sector it differs in.
        let mut d = [0; BLOCK];
        let found = sweep::survey(
            &mut Table::new(&mut ro, &layout, &mut self.fat),
            &mut self.buf,
            marks,
            &mut d,
            &|| dev.elapsed_ms(),
            &mut stats,
        );
        let found = match found {
            Ok(f) => f,
            Err(Fail::Doubt(d)) => return Err((d, stats)),
            Err(Fail::Dev(RoError::Dev(PartError::Dev(e)))) => {
                return Err((self.read_doubt(&e), stats));
            }
            Err(Fail::Dev(RoError::Dev(PartError::Outside))) => {
                return Err((Doubt::Card(StoreError::Corrupt), stats));
            }
            Err(Fail::Dev(RoError::Late)) => return Err((Doubt::TooLong, stats)),
            Err(Fail::Dev(RoError::Refused)) => {
                return Err((Doubt::Card(StoreError::ReadOnly), stats));
            }
        };
        let mut swept = Swept {
            lost: found.lost,
            freed: 0,
            stale: found.differs.is_some(),
            healed: false,
            stats,
        };
        if mode == Sweep::DryRun || (found.lost == 0 && found.differs.is_none()) {
            return Ok(swept);
        }
        if found.lost > sweep::max_lost(&layout) {
            return Err((Doubt::TooMany(found.lost), stats));
        }
        swept.healed = swept.stale;
        let mut part = ro.blocks;
        let freed = sweep::free(
            &mut part,
            &layout,
            &mut self.fat,
            &mut self.buf,
            marks,
            &found,
            &d,
        );
        if let Some(s) = self.fat.take_stale() {
            self.stale.set(now, s);
        }
        swept.freed = freed.map_err(|e| {
            let e = match e {
                FsError::Dev(PartError::Dev(e)) => self.fault(&e),
                _ => StoreError::Corrupt,
            };
            (Doubt::Card(e), stats)
        })?;
        Ok(swept)
    }

    /// A device error while the sweep reads: `Io` is `Unreadable`; a
    /// timeout, an empty slot or a swap is the card's.
    fn read_doubt(&self, e: &D::Error) -> Doubt {
        match self.fault(e) {
            StoreError::Io => Doubt::Unreadable,
            e => Doubt::Card(e),
        }
    }

    /// A device error: classified by the medium, which re-inits unless
    /// the bus was busy and the card was never asked. A re-init the bus
    /// was too busy for is `Busy`: the card is as it was.
    fn fault(&self, e: &D::Error) -> StoreError {
        match self.dev.classify(e) {
            StoreError::Busy => StoreError::Busy,
            err => self.dev.reinit().err().unwrap_or(err),
        }
    }

    /// Reads absolute block `lba` into `buf`.
    fn read(&mut self, lba: u32) -> Result<(), D::Error> {
        let mut b = [Block::new()];
        self.dev.read(&mut b, BlockIdx(lba))?;
        self.buf = b[0].contents;
        Ok(())
    }

    /// The volume behind the MBR in `buf`: where it starts, its layout and
    /// its id.
    fn identify(&mut self) -> Result<(u32, Layout, VolumeId), StoreError> {
        let p = first_partition(&self.buf).map_err(StoreError::Unsupported)?;
        self.read(p.lba).map_err(|e| self.fault(&e))?;
        let (l, id) = layout(&self.buf, p).map_err(StoreError::Unsupported)?;
        Ok((p.lba, l, id))
    }

    /// Runs `op` on the card, if it is still `vol`, with the partition's
    /// first block.
    ///
    /// Error mapping. `FsError::Dev` is fatal for the whole operation: the
    /// `Fs` has stopped where it failed and dropped any unflushed FAT
    /// change, and nothing here retries, since a failed flush empties the
    /// FAT cache and a retry would lose the change without a word. It maps
    /// to the medium's class (`NoCard`, `Timeout` or `Io`) and re-inits the
    /// card, so the next operation reads it afresh. `Outside` can't happen
    /// while the core keeps its bounds; if it does, the volume lied:
    /// `Corrupt`. The rest map one to one, `Body(e)` to `e`.
    fn run<T>(
        &mut self,
        vol: VolumeId,
        op: impl FnOnce(&mut Fs<'_, Part<'_, D>>, u32) -> FsResult<T, D>,
    ) -> Result<T, StoreError> {
        let (lba, layout, now, mut hint) = self.open_op(vol)?;
        let mut part = Part {
            dev: &self.dev,
            lba,
            blocks: layout.blocks(),
            dirty: None,
        };
        let r = op(
            &mut Fs::new(&mut part, layout, &mut self.fat, &mut self.buf, &mut hint),
            lba,
        );
        self.close_op(now, hint);
        r.map_err(|e| self.op_error(e))
    }

    /// `run` for a change that may write (ADR 0094). A clean mark goes
    /// `DIRTY` before the change's first write, and back to `CLEAN` only
    /// once the change returned `Ok` with every write landed and nothing
    /// left for the next change to heal. A mark not clean at the start
    /// stays as it is: a debt is never cleared here, only by a settled
    /// sweep. A change that writes nothing writes no mark.
    fn change<T>(
        &mut self,
        vol: VolumeId,
        op: impl FnOnce(&mut Fs<'_, Part<'_, D>>) -> FsResult<T, D>,
    ) -> Result<T, StoreError> {
        let (lba, layout, now, mut hint) = self.open_op(vol)?;
        let mut part = Part {
            dev: &self.dev,
            lba,
            blocks: layout.blocks(),
            dirty: None,
        };
        let seen = mark::read(&mut Fs::new(
            &mut part,
            layout,
            &mut self.fat,
            &mut self.buf,
            &mut hint,
        ));
        let r = match seen {
            Ok((m, at)) => {
                let clean = at.filter(|_| m == Mark::Clean);
                part.dirty = clean;
                let r = op(&mut Fs::new(
                    &mut part,
                    layout,
                    &mut self.fat,
                    &mut self.buf,
                    &mut hint,
                ));
                let fired = clean.is_some() && part.dirty.is_none();
                // A failed `CLEAN` leaves the mark dirty: a sweep at the
                // next boot, the change itself done.
                if let (Some(at), true, Ok(_)) = (clean, fired && !self.fat.pending(), &r)
                    && let Err(PartError::Dev(e)) = part.write(at, &CLEAN)
                {
                    self.fault(&e);
                }
                r
            }
            Err(e) => Err(e),
        };
        self.close_op(now, hint);
        r.map_err(|e| self.op_error(e))
    }

    /// `run`'s start, out of line: one copy for every op, not one each.
    #[inline(never)]
    fn open_op(
        &mut self,
        vol: VolumeId,
    ) -> Result<(u32, Layout, VolumeId, Option<u32>), StoreError> {
        self.dev.start_op();
        self.place = Keyed::new();
        self.read(0).map_err(|e| self.fault(&e))?;
        let (lba, layout, now) = self.identify()?;
        if now != vol {
            return Err(StoreError::VolumeChanged(now));
        }
        let hint = self.hint.for_volume(now);
        self.fat.keep_stale(self.stale.for_volume(now));
        self.fat.keep_orphan(self.orphan.for_volume(now));
        Ok((lba, layout, now, hint))
    }

    /// `run`'s end: what the op learned of the volume, kept for it.
    #[inline(never)]
    fn close_op(&mut self, now: VolumeId, hint: Option<u32>) {
        if let Some(c) = hint {
            self.hint.set(now, c);
        }
        if let Some(c) = self.fat.take_orphan() {
            self.orphan.set(now, c);
        }
        if let Some(s) = self.fat.take_stale() {
            self.stale.set(now, s);
        }
    }

    #[inline(never)]
    fn op_error(&mut self, e: FsError<PartError<<D as BlockDevice>::Error>>) -> StoreError {
        match e {
            FsError::Dev(PartError::Dev(e)) => self.fault(&e),
            FsError::Dev(PartError::Outside) | FsError::Corrupt => StoreError::Corrupt,
            FsError::NotFound => StoreError::NotFound,
            FsError::Full => StoreError::Full,
            FsError::Body(e) => e,
        }
    }
}

impl<D: Medium> FatStore<D> {
    /// `file`'s delete under `sealed`: `Store::delete`'s and a source's
    /// `rm`'s, one op. The mark and the root's files (bank 1's image
    /// aside) are never deleted, nor a file a stream reads.
    #[inline(never)]
    fn remove_as(
        &mut self,
        vol: VolumeId,
        file: FileName,
        sealed: Sealed,
    ) -> Result<(), StoreError> {
        if file == mark::name() || (file.dir() == Dir::Root && file != BANK1_IMAGE) {
            return Err(StoreError::ReadOnly);
        }
        if (self.streamed)(file) {
            return Err(StoreError::Streaming);
        }
        self.change(vol, |fs| fs.delete_as(file, sealed))
    }
}

/// A source's `rm`: bank 2's caller (`console::source_rm`) inlines it.
impl<D: Medium> DeleteSource for FatStore<D> {
    #[inline(always)]
    fn delete_source(&mut self, vol: VolumeId, file: FileName) -> Result<(), StoreError> {
        if file.dir() != Dir::Tapes {
            return Err(StoreError::Io);
        }
        self.remove_as(vol, file, Sealed::Taken)
    }
}

impl<D: Medium> Store for FatStore<D> {
    fn read_fault(&self) -> CardFault {
        self.dev.read_fault()
    }

    fn clear_read_fault(&mut self) {
        self.dev.clear_read_fault();
    }

    /// The card left mid-read: re-inited first, so the mount acquires it.
    fn recover(&mut self) -> Result<VolumeId, StoreError> {
        self.dev.start_op();
        self.dev.reinit()?;
        self.mount()
    }

    fn mount(&mut self) -> Result<VolumeId, StoreError> {
        self.dev.start_op();
        self.place = Keyed::new();
        if let Err(e) = self.read(0) {
            if self.dev.classify(&e) == StoreError::Busy {
                return Err(StoreError::Busy);
            }
            // A card swapped while idle is still in SD mode: re-init, retry once.
            self.dev.reinit()?;
            self.dev.start_op();
            self.read(0).map_err(|e| self.fault(&e))?;
        }
        // No volume to use (unsupported, exFAT): back to acquiring, so the
        // medium's phase and the driver agree the card needs re-init.
        let (_, _, id) = match self.identify() {
            Ok(v) => v,
            Err(StoreError::Busy) => return Err(StoreError::Busy),
            Err(e) => {
                self.dev.reinit()?;
                return Err(e);
            }
        };
        // Another card than the last mount's: the streams stop before the
        // card's address is published (`mounted`) and before any caller
        // sees it (private #1083). Only over `Clear` (`Medium::moved`, one
        // compare-exchange): a read fault stays, its re-init follows the
        // new card all the same.
        if self.last.is_some_and(|l| l != id) {
            self.dev.moved();
        }
        self.dev.mounted()?;
        self.last = Some(id);
        Ok(id)
    }

    fn list(
        &mut self,
        vol: VolumeId,
        dir: Dir,
        f: &mut dyn FnMut(FileName, u32),
    ) -> Result<(), StoreError> {
        self.run(vol, |fs, _| fs.list(dir, f))
    }

    fn list_long(
        &mut self,
        vol: VolumeId,
        dir: Dir,
        f: &mut chimera_hal::store::LongEach<'_>,
    ) -> Result<(), StoreError> {
        self.run(vol, |fs, _| fs.list_long(dir, f))
    }

    fn runs(&mut self, vol: VolumeId, file: FileName) -> Result<FileRuns, RunsError> {
        let mut runs = Runs::new();
        let (len, seal) = FatStore::runs(self, vol, file, &mut |at, n| {
            if let Some(n) = BlockCount::new(n) {
                runs.push(Lba::new(at), n);
            }
        })?;
        let ext = runs.finish().map_err(RunsError::Fragmented)?;
        Ok(FileRuns {
            ext,
            len: Bytes::new(len),
            seal,
        })
    }

    fn read(
        &mut self,
        vol: VolumeId,
        file: FileName,
        sink: &mut dyn ReadSink,
    ) -> Result<(), StoreError> {
        self.run(vol, |fs, _| fs.read(file, sink))
    }

    fn read_at(
        &mut self,
        vol: VolumeId,
        file: FileName,
        offset: u32,
        sink: &mut dyn ReadSink,
    ) -> Result<(), StoreError> {
        let from = self.place.for_volume(vol);
        let at = self.run(vol, |fs, _| fs.read_at(file, offset, from, sink))?;
        if let Some(place) = at {
            self.place.set(vol, place);
        }
        Ok(())
    }

    fn write(
        &mut self,
        vol: VolumeId,
        file: FileName,
        body: &mut dyn FnMut(&mut dyn ByteSink) -> Result<(), StoreError>,
    ) -> Result<u32, StoreError> {
        if file == mark::name() || (file.dir() == Dir::Root && file != BANK1_IMAGE) {
            return Err(StoreError::ReadOnly);
        }
        if (self.streamed)(file) {
            return Err(StoreError::Streaming);
        }
        self.change(vol, |fs| fs.write(file, body))
    }

    fn delete(&mut self, vol: VolumeId, file: FileName) -> Result<(), StoreError> {
        self.remove_as(vol, file, Sealed::Kept)
    }

    fn make_dir(&mut self, vol: VolumeId, dir: Dir) -> Result<(), StoreError> {
        self.change(vol, |fs| fs.make_dir(dir))
    }

    fn seal(&mut self, vol: VolumeId, file: FileName) -> Result<(), StoreError> {
        self.change(vol, |fs| fs.seal(file))
    }

    fn mark(&mut self, vol: VolumeId) -> Result<Mark, StoreError> {
        self.run(vol, |fs, _| mark::read(fs).map(|(m, _)| m))
    }

    fn settle(&mut self, vol: VolumeId, swept: &Swept) -> Result<bool, StoreError> {
        if !swept.settled() {
            return self.run(vol, |fs, _| mark::unsettled(fs)).map(|()| false);
        }
        self.run(vol, |fs, _| mark::clear(fs))
    }

    fn note_doubt(&mut self, vol: VolumeId, strike: Strike) -> Result<Mark, StoreError> {
        self.run(vol, |fs, _| mark::doubt(fs, strike))
    }

    fn request_sweep(&mut self, vol: VolumeId) -> Result<Mark, StoreError> {
        self.run(vol, |fs, _| mark::request(fs))
    }

    fn sweep(&mut self, vol: VolumeId, mode: Sweep, why: Trigger, marks: &mut [u8]) -> SweepSeen {
        FatStore::sweep(self, vol, mode, why, marks)
    }
}

impl<D: Medium> Files for FatStore<D> {
    fn cap(&mut self, ms: Option<u32>) {
        self.dev.cap(ms);
    }
}
