// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! `bank1`, bank 2's side (ADR 0344): the parse, the checks before the
//! flasher may run, their answers, and the self-update's `status` lines.
//! `bank2.x` links this module into an S4 group; the board's door
//! (`BoardDoor::self_update`) is the only way in.
//!
//! The checks read `/CHIMERA.BIN` through FAT while the instrument still
//! plays, and refuse with nothing written unless the file is whole (its
//! size and CRC the host's), a firmware (its vector table), paired with a
//! bank 2 it will find at its first boot (the installed one, or the staged
//! `.bk2`, by the seal it carries exactly once), and in at most 32 runs.

use core::fmt::{self, Write};

use chimera_hal::store::{BANK1_IMAGE, Extents, RunsError, Store, StoreError, VolumeId};
use chimera_hal::units::{Bytes, Hz};
use chimera_image::bank1::{Bank1Mark, ImageCrc, ImageLen, StagedHead, vectors_valid};
use chimera_image::crc::Crc32;
use chimera_image::flasher::{Mode, Plan};
use chimera_image::{FORMAT, ImageRead, Seal, Verdict, Version, judge};

use super::put::number;
use super::{Bank1Answer, CardImage, Words};
use crate::bank2::Bank2Status;

/// `bank1`'s words.
const USAGE: &str = if cfg!(feature = "bank2-gate") {
    "install|dry [--same] <size> <crc32>, pull erased|mid|vectors, card-fail once|always"
} else {
    "install|dry <size> <crc32 hex>"
};
const REFUSED: &str = "ERR bank1: ";
// The usage refusal, the longest answer, fits the answer's buffer with
// its newline.
const _: () = assert!(
    REFUSED.len() + USAGE.len() < super::BANK1_ANSWER_MAX,
    "the usage refusal fits with its newline"
);

/// `bank1 install|dry <size> <crc>`, and the gate's `--same`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Bank1Arg {
    /// The flasher's mode: `dry` stops before its first erase.
    pub ask: Mode,
    pub size: Bytes,
    pub crc: ImageCrc,
    /// Install even when bank 1 already holds this image (the gate's
    /// reinstall of the running build).
    pub same: bool,
}

/// `bank1`'s words: a run, or one of the gate's arming verbs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Bank1Verb {
    Run(Bank1Arg),
    /// `pull erased|mid|vectors`: the next install holds 3 s there.
    #[cfg(feature = "bank2-gate")]
    Pull(chimera_image::flasher::PullAt),
    /// `card-fail once|always`: the next install's write-phase read of
    /// sector 3's first block fails (the gate's flasher, G6).
    #[cfg(feature = "bank2-gate")]
    CardFail(chimera_image::bank1::GateCardFail),
}

impl Bank1Verb {
    pub fn parse(mut words: Words<'_>) -> Option<Self> {
        let first = words.next()?;
        let ask = match first {
            verb if verb.eq_ignore_ascii_case(b"install") => Mode::Install,
            verb if verb.eq_ignore_ascii_case(b"dry") => Mode::Dry,
            #[cfg(feature = "bank2-gate")]
            verb => return gate_verb(verb, words),
            #[cfg(not(feature = "bank2-gate"))]
            _ => return None,
        };
        Bank1Arg::rest(ask, words).map(Bank1Verb::Run)
    }
}

#[cfg(feature = "bank2-gate")]
fn gate_verb(verb: &[u8], mut words: Words<'_>) -> Option<Bank1Verb> {
    use chimera_image::bank1::GateCardFail as CardFail;
    use chimera_image::flasher::PullAt;
    let what = words.next()?;
    let is = |word: &[u8]| what.eq_ignore_ascii_case(word);
    let got = if verb.eq_ignore_ascii_case(b"pull") {
        Bank1Verb::Pull(match () {
            () if is(b"erased") => PullAt::Erased,
            () if is(b"mid") => PullAt::Mid,
            () if is(b"vectors") => PullAt::Vectors,
            () => return None,
        })
    } else if verb.eq_ignore_ascii_case(b"card-fail") {
        Bank1Verb::CardFail(match () {
            () if is(b"once") => CardFail::Once,
            () if is(b"always") => CardFail::Always,
            () => return None,
        })
    } else {
        return None;
    };
    words.next().is_none().then_some(got)
}

impl Bank1Arg {
    fn rest(ask: Mode, mut words: Words<'_>) -> Option<Self> {
        let mut next = words.next()?;
        let same = cfg!(feature = "bank2-gate") && next.eq_ignore_ascii_case(b"--same");
        if same {
            next = words.next()?;
        }
        let size = Bytes::new(number(next, 10, 10)?);
        let crc = ImageCrc::new(number(words.next()?, 16, 8)?);
        words.next().is_none().then_some(Bank1Arg {
            ask,
            size,
            crc,
            same,
        })
    }
}

/// Why nothing was written.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Bank1Refusal {
    Usage,
    /// Card work pending in the UI.
    Busy,
    /// Unsaved changes the restart would lose.
    Unsaved,
    /// No `/CHIMERA.BIN`.
    Nothing,
    Card(StoreError),
    Size {
        have: Bytes,
        want: Bytes,
    },
    Crc {
        have: ImageCrc,
        want: ImageCrc,
    },
    /// Its first 8 bytes are no vector table.
    Vectors,
    /// Neither the installed bank 2's seal nor a staged `.bk2`'s, once.
    Unpaired,
    /// Paired with the staged `.bk2`, which doesn't judge `Good`.
    Staged(Bank2Status),
    Fragmented(u32),
}

/// Which bank 2 the new bank 1 meets at its first boot.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pairing {
    /// The one in flash: a release that changed bank 1 only.
    Installed,
    /// `/CHIMERA/SYSTEM/BANK2.BK2`, installed by that boot.
    Staged(Version),
}

/// The checks passed: what the plan is made of.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Checked {
    pub len: ImageLen,
    pub crc: ImageCrc,
    /// The file's runs on the card, as the store found them.
    pub ext: Extents,
    pub pairing: Pairing,
}

/// The checks' end short of a plan.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NotRun {
    /// Bank 1 already holds this image.
    Already,
    Refused(Bank1Refusal),
}

impl From<Bank1Refusal> for NotRun {
    fn from(refusal: Bank1Refusal) -> Self {
        NotRun::Refused(refusal)
    }
}

fn card(error: StoreError) -> NotRun {
    match error {
        StoreError::NotFound => NotRun::Refused(Bank1Refusal::Nothing),
        StoreError::NoCard
        | StoreError::Unsupported(_)
        | StoreError::Full
        | StoreError::Timeout
        | StoreError::VolumeChanged(_)
        | StoreError::Corrupt
        | StoreError::ReadOnly
        | StoreError::Io
        | StoreError::Busy
        | StoreError::Streaming => NotRun::Refused(Bank1Refusal::Card(error)),
    }
}

/// The FAT pass's read: whole 512-byte blocks, on the UI loop's stack.
pub const CHUNK: usize = 2048;

/// How often a seal's 8 bytes pass, byte by byte across chunks.
#[derive(Clone, Copy)]
struct SealCount {
    seal: Option<u64>,
    window: u64,
    seen: u32,
    count: u32,
}

impl SealCount {
    fn new(seal: Option<[u8; 8]>) -> Self {
        SealCount {
            seal: seal.map(u64::from_le_bytes),
            window: 0,
            seen: 0,
            count: 0,
        }
    }

    fn feed(&mut self, bytes: &[u8]) {
        let Some(seal) = self.seal else { return };
        for &byte in bytes {
            self.window = (self.window >> 8_u32) | (u64::from(byte) << 56_u32);
            self.seen = self.seen.saturating_add(1);
            if self.seen >= 8 && self.window == seal {
                self.count += 1;
            }
        }
    }

    fn once(&self) -> bool {
        self.count == 1
    }
}

fn staged_head<S: Store + ?Sized>(store: &mut S, vol: VolumeId) -> Option<StagedHead> {
    let mut header = [0u8; 256];
    CardImage::new(store, vol).read(0, &mut header).ok()?;
    StagedHead::read(&header)
}

/// Every check, in the order the answers promise. `installed`: the seal of
/// bank 2 as flash holds it (this build's). `flash_crc`: the CRC of bank
/// 1's first `len` bytes.
pub fn check<S: Store + ?Sized>(
    store: &mut S,
    arg: &Bank1Arg,
    installed: Option<Seal>,
    flash_crc: impl FnOnce(ImageLen) -> ImageCrc,
) -> Result<Checked, NotRun> {
    let vol = store.mount().map_err(card)?;
    let file = store.runs(vol, BANK1_IMAGE).map_err(|error| match error {
        RunsError::Store(error) => card(error),
        RunsError::Fragmented(fragmented) => Bank1Refusal::Fragmented(fragmented.runs).into(),
    })?;
    let have = file.len.get();
    let len = ImageLen::new(have)
        .filter(|_| file.len == arg.size)
        .ok_or(Bank1Refusal::Size {
            have: file.len,
            want: arg.size,
        })?;
    let staged = staged_head(store, vol);
    let mut installed_count = SealCount::new(installed.map(|seal| seal.bytes()));
    let mut staged_count = SealCount::new(staged.as_ref().map(|head| head.seal));
    let mut crc = Crc32::new();
    let mut head = [0xFF; 8];
    let mut chunk = [0u8; CHUNK];
    let mut image = CardImage::at(store, vol, BANK1_IMAGE);
    let mut offset = 0;
    while offset < have {
        let take = usize::try_from(have - offset).map_or(CHUNK, |left| left.min(CHUNK));
        let bytes = chunk.get_mut(..take).ok_or(card(StoreError::Io))?;
        if image.read(offset, bytes).is_err() {
            return Err(card(image.error().unwrap_or(StoreError::Io)));
        }
        if let (0, Some(first)) = (offset, bytes.first_chunk()) {
            head = *first;
        }
        crc.update(bytes);
        installed_count.feed(bytes);
        staged_count.feed(bytes);
        offset = offset.saturating_add(u32::try_from(take).unwrap_or(u32::MAX));
    }
    let crc = ImageCrc::of(&crc);
    if crc != arg.crc {
        return Err(Bank1Refusal::Crc {
            have: crc,
            want: arg.crc,
        }
        .into());
    }
    if !vectors_valid(&head) {
        return Err(Bank1Refusal::Vectors.into());
    }
    let pairing = if installed_count.once() {
        Pairing::Installed
    } else {
        match staged {
            Some(head) if staged_count.once() => staged_pairing(store, vol, &head)?,
            _ => return Err(Bank1Refusal::Unpaired.into()),
        }
    };
    if arg.ask == Mode::Install && !arg.same && flash_crc(len) == crc {
        return Err(NotRun::Already);
    }
    Ok(Checked {
        len,
        crc,
        ext: file.ext,
        pairing,
    })
}

/// A staged `.bk2` this build's judge reads must judge `Good` for its own
/// seal; a newer format pairs on its magic, commit word and seal alone,
/// and the new firmware's boot judges the rest (ADR 0344).
fn staged_pairing<S: Store + ?Sized>(
    store: &mut S,
    vol: VolumeId,
    head: &StagedHead,
) -> Result<Pairing, NotRun> {
    if head.format > FORMAT {
        return Ok(Pairing::Staged(head.version));
    }
    let seal = Seal::new(head.seal).ok_or(Bank1Refusal::Unpaired)?;
    match judge(&mut CardImage::new(store, vol), &seal) {
        Verdict::Good(header) => Ok(Pairing::Staged(header.version)),
        verdict @ (Verdict::Empty
        | Verdict::Torn
        | Verdict::Foreign
        | Verdict::Format(_)
        | Verdict::Corrupt
        | Verdict::Unreadable
        | Verdict::Stale { .. }) => {
            Err(Bank1Refusal::Staged(Bank2Status::from_verdict(&verdict)).into())
        }
    }
}

/// A refusal's whole line.
pub fn write_refusal(refusal: &Bank1Refusal, out: &mut dyn Write) -> fmt::Result {
    out.write_str(REFUSED)?;
    match refusal {
        Bank1Refusal::Usage => out.write_str(USAGE),
        Bank1Refusal::Busy => out.write_str("busy"),
        Bank1Refusal::Unsaved => out.write_str("unsaved changes, save first"),
        Bank1Refusal::Nothing => out.write_str("nothing staged"),
        Bank1Refusal::Card(error) => out.write_str(error.message()),
        Bank1Refusal::Size { have, want } => {
            write!(out, "size {} not {}", have.get(), want.get())
        }
        Bank1Refusal::Crc { have, want } => write!(out, "crc {have:08x} not {want:08x}"),
        Bank1Refusal::Vectors => out.write_str("not a firmware"),
        Bank1Refusal::Unpaired => out.write_str("no bank 2 for it, put its .bk2"),
        Bank1Refusal::Staged(status) => out
            .write_str("staged: ")
            .and_then(|()| status.state(&mut &mut *out)),
        Bank1Refusal::Fragmented(runs) => {
            write!(out, "file fragmented ({runs} runs), put it again")
        }
    }?;
    out.write_char('\n')
}

/// The line before the restart.
pub fn write_ready(arg: &Bank1Arg, out: &mut dyn Write) -> fmt::Result {
    let did = match arg.ask {
        Mode::Install => "verified",
        Mode::Dry => "dry",
    };
    writeln!(
        out,
        "OK bank1 {did} {} {:08x}, restarting",
        arg.size.get(),
        arg.crc
    )
}

/// RTC_BKP15R and 16R as the flasher left them, and the chip's unique ID.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SelfUpdateState {
    pub mark: u32,
    pub crc: u32,
    pub uid: [u32; 3],
}

/// `status`'s lines: the capability, the unit's ID, and the last flasher
/// run while the backup registers keep it. `Writing` read by a running
/// firmware means the run was cut and the unit recovered since.
pub fn write_status(state: &SelfUpdateState, out: &mut dyn Write) -> fmt::Result {
    out.write_str("selfupdate 1\n")?;
    let [first, second, third] = state.uid;
    writeln!(out, "unit {first:08x}{second:08x}{third:08x}")?;
    match Bank1Mark::read(state.mark, state.crc) {
        None => Ok(()),
        Some(Bank1Mark::Done(crc)) => writeln!(out, "bank1 last ok {crc:08x}"),
        Some(Bank1Mark::Dry(crc)) => writeln!(out, "bank1 last dry ok {crc:08x}"),
        Some(Bank1Mark::Aborted(why)) => writeln!(out, "bank1 last aborted {}", why.word()),
        Some(Bank1Mark::Writing) => out.write_str("bank1 last interrupted\n"),
    }
}

/// An empty answer to write into.
pub fn answer() -> Bank1Answer {
    Bank1Answer {
        text: [0; super::BANK1_ANSWER_MAX],
        len: 0,
        plan: None,
        title: None,
    }
}

/// An answer of `text`, a whole line.
pub fn said(text: &str) -> Bank1Answer {
    let mut out = answer();
    out.write_str(text).ok();
    out
}

/// A refusal's answer; one too long for the answer is a short one, never a
/// line cut before its newline.
pub fn refused(refusal: Bank1Refusal) -> Bank1Answer {
    let mut out = answer();
    if write_refusal(&refusal, &mut out).is_err() {
        out = said("ERR bank1: refused\n");
    }
    out
}

/// What the unit is doing as `bank1` runs, and what it runs at.
#[derive(Clone, Copy, Debug)]
pub struct Bank1Unit {
    /// Card work pending in the UI.
    pub busy: bool,
    /// Unsaved changes the restart would lose.
    pub unsaved: bool,
    /// The seal of bank 2 as flash holds it (this build's).
    pub installed: Option<Seal>,
    pub cpu: Hz,
    pub spi_kernel: Hz,
}

/// `bank1 install|dry`'s whole answer: the guard, then every check, then
/// the flasher's plan with the line before the restart. `flash_crc`: the
/// CRC of bank 1's first `len` bytes.
pub fn run_answer<S: Store + ?Sized>(
    store: &mut S,
    arg: &Bank1Arg,
    unit: &Bank1Unit,
    flash_crc: impl FnOnce(ImageLen) -> ImageCrc,
) -> Bank1Answer {
    if unit.busy {
        return refused(Bank1Refusal::Busy);
    }
    if unit.unsaved {
        return refused(Bank1Refusal::Unsaved);
    }
    let checked = match check(store, arg, unit.installed, flash_crc) {
        Ok(checked) => checked,
        Err(NotRun::Already) => return said("OK already installed\n"),
        Err(NotRun::Refused(refusal)) => return refused(refusal),
    };
    let Some(plan) = Plan::new(
        arg.ask,
        checked.len,
        checked.crc,
        unit.cpu,
        unit.spi_kernel,
        checked.ext,
    ) else {
        return refused(Bank1Refusal::Card(StoreError::Corrupt));
    };
    let mut out = answer();
    write_ready(arg, &mut out).ok();
    out.plan = Some(plan);
    // The image's own version where it is known: the staged `.bk2` it
    // pairs with is its release's. Paired with bank 2 in flash, the
    // version there may be an older release's, so none is shown.
    out.title = match checked.pairing {
        Pairing::Staged(version) => Some(version),
        Pairing::Installed => None,
    };
    out
}
