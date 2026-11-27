// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! The two steps, pure: a WAV read and held, then made a source as
//! `chimera-import tape` makes it (`TapeOpts::from_args` on the same
//! flags, `build`, `write_source`), its frames `from..to` of the input.

use core::fmt::Write;
use core::ops::ControlFlow;
use std::path::Path;

use chimera_core::console::PUT_MAX_BYTES;
use chimera_core::dsp::tape_engine::params::TapeEngineParams;
use chimera_core::dsp::tape_engine::read::Shape;
use chimera_core::project::SOURCE_HEAD;
use chimera_core::project::arena::Cost;
use chimera_core::project::{LoadKind, Refusal, load_kind};
use chimera_core::storage::{
    Card, Crc32, SaveError, SourceHead, SourceRef, held_len, source_file, source_file_min_len,
    write_source,
};
use chimera_hal::store::{ReadSink, Store, StoreError};
use chimera_hal::testkit::MemStore;

use crate::preview::{Preview, preview};
use crate::tape::convert::{Channel, WavError, read_wav};
use crate::tape::{
    Built, Form, ImportError, MAX_WAV_BYTES, TapeOpts, build, free_beside_new, name_of,
};

/// The largest WAV the editor takes: a song (6 min of 44.1 kHz 16-bit
/// stereo), held about four times over as it reads, in a page's memory.
/// The editor converts a piece of it at a time, `put`'s 1 MiB at most.
pub const MAX_EDITOR_WAV: u64 = 64 << 20;

/// The most input a wavetable is cut from: a minute at the file's rate.
/// Its cycles are spread over the piece, and the piece is stretched
/// whole first.
pub const MAX_WAVETABLE_SECONDS: u32 = 60;
const _: () = assert!(MAX_EDITOR_WAV <= MAX_WAV_BYTES);

/// A WAV that reads: its bytes, kept for each `convert` (which reads them
/// again on the channel its flags name), and what the page shows of it.
pub struct Held {
    wav: Vec<u8>,
    pub rate: u32,
    /// Input frames, mixed to mono.
    pub frames: u32,
    /// `name_of` the file's name: what `--name` defaults to.
    pub name: String,
}

/// What a `convert` made: the file as the card holds it, its head, and the
/// samples to hear it by.
pub struct Made {
    pub file: Vec<u8>,
    pub head: SourceHead,
    pub preview: Preview,
}

/// Why a step refused.
#[derive(Debug)]
pub enum Fail {
    Wav(WavError),
    /// Past `MAX_EDITOR_WAV`, refused unread.
    WavTooBig(u64),
    /// `just tape`'s flags refused, as it says.
    Args(String),
    /// `from..to` isn't inside the input, or is empty.
    Range,
    /// `convert` before any `load`.
    NoWav,
    /// A wavetable from more than `MAX_WAVETABLE_SECONDS`.
    Long,
    Import(ImportError),
    /// The source wouldn't land on the card the importer writes.
    Write(SaveError),
}

/// `bytes` read as a WAV, mixed to mono; `file` its name on the computer.
/// A WAV of no frames is `Silent` here, as `build` would find it.
pub fn load(bytes: Vec<u8>, file: &str) -> Result<Held, Fail> {
    let len = bytes.len() as u64;
    if len > MAX_EDITOR_WAV {
        return Err(Fail::WavTooBig(len));
    }
    let mono = read_wav(&bytes, Channel::Mix).map_err(Fail::Wav)?;
    let frames = u32::try_from(mono.samples.len()).map_err(|_| Fail::WavTooBig(len))?;
    if frames == 0 {
        return Err(Fail::Import(ImportError::Silent));
    }
    Ok(Held {
        rate: mono.rate,
        frames,
        name: name_of(Path::new(file)).as_str().to_owned(),
        wav: bytes,
    })
}

/// `held`'s input frames `from..to` made a source under `args`, `just
/// tape`'s flags (no WAV path), one a line.
pub fn convert(held: &Held, args: &str, from: u32, to: u32) -> Result<Made, Fail> {
    let mut argv = vec![String::from("take.wav")];
    argv.extend(
        args.lines()
            .filter(|line| !line.is_empty())
            .map(str::to_owned),
    );
    let opts = TapeOpts::from_args(&argv).map_err(Fail::Args)?;
    if from >= to || to > held.frames {
        return Err(Fail::Range);
    }
    fits(held, opts.form, to - from)?;
    let mut mono = read_wav(&held.wav, opts.channel).map_err(Fail::Wav)?;
    mono.samples = mono
        .samples
        .get(from as usize..to as usize)
        .ok_or(Fail::Range)?
        .to_vec();
    let name = match opts.name {
        Some(name) => name,
        None => name_of(Path::new(&held.name)),
    };
    let built = build(mono, opts.form, name).map_err(Fail::Import)?;
    let file = written(&built)?;
    Ok(Made {
        preview: preview(&built.head, &built.packed),
        head: built.head,
        file,
    })
}

/// `frames` of `held` under `form` refused before any work when they can't
/// make a source `put` takes: a plain source's resampled length past its
/// 1 MiB (the trim of silence can only shorten it), or a wavetable cut from
/// more than a minute. Without it a long take is resampled whole first.
fn fits(held: &Held, form: Form, frames: u32) -> Result<(), Fail> {
    match form {
        Form::Plain { rate, .. } => {
            let out = (u64::from(frames) * u64::from(rate.hz())).div_ceil(u64::from(held.rate));
            let sref = SourceRef {
                crc: 0,
                frames: u32::try_from(out).unwrap_or(u32::MAX),
                rate: rate.hz(),
            };
            match source_file_min_len(sref) {
                Some(bytes) if bytes <= PUT_MAX_BYTES => Ok(()),
                bytes => Err(Fail::Import(ImportError::TooBig {
                    bytes: bytes.map_or(u64::MAX, u64::from),
                })),
            }
        }
        Form::Transwave { .. } => {
            if u64::from(frames) > u64::from(held.rate) * u64::from(MAX_WAVETABLE_SECONDS) {
                Err(Fail::Long)
            } else {
                Ok(())
            }
        }
    }
}

/// The file `write_source` writes for `built`, read back off a card in RAM.
fn written(built: &Built) -> Result<Vec<u8>, Fail> {
    struct Bytes(Vec<u8>);
    impl ReadSink for Bytes {
        fn begin(&mut self, _: u32) -> ControlFlow<()> {
            ControlFlow::Continue(())
        }
        fn chunk(&mut self, bytes: &[u8]) -> ControlFlow<()> {
            self.0.extend_from_slice(bytes);
            ControlFlow::Continue(())
        }
    }
    let mut card = MemStore::new(1);
    let file = source_file(built.head.sref);
    let mut out = Bytes(Vec::new());
    Card::new()
        .run(&mut card, |store, ready| {
            write_source(store, ready, &built.head, &built.packed)?;
            store.read(ready.volume(), file, &mut out)?;
            Ok::<(), SaveError>(())
        })
        .and_then(|outcome| outcome.result)
        .map_err(Fail::Write)?;
    Ok(out.0)
}

/// Where a source plays from in a project of NEW, as SOURCE picking it into
/// a neutral TAPE Sound would load it: the engine's own `load_kind`.
/// `refused` carries why, as `<word>`.
pub fn fit(head: &SourceHead) -> (&'static str, &'static str) {
    match load_kind(head, free_beside_new(), &TapeEngineParams::default()) {
        LoadKind::Whole => ("whole", "-"),
        LoadKind::Streamed(_) => ("streams", "-"),
        LoadKind::Refused(why) => (
            "refused",
            match why {
                Refusal::NeedsRam(_) => "needs-ram",
                Refusal::Transwave => "transwave",
                Refusal::ZoneSet => "zoneset",
                Refusal::TooShort => "too-short",
                Refusal::Closed => "closed",
            },
        ),
    }
}

/// `load`'s report.
pub fn held_report(held: &Held) -> String {
    format!(
        "rate {}\nframes {}\nname {}\n",
        held.rate, held.frames, held.name
    )
}

/// `convert`'s report: the file (its size and CRC-32, as `put` names
/// them), the head's fields, and its cost against what NEW leaves.
pub fn made_report(made: &Made) -> String {
    let head = &made.head;
    let stem = source_file(head.sref);
    let stem = String::from_utf8_lossy(stem.stem()).into_owned();
    let cost = held_len(head.sref).map_or(0, |held| Cost::of(SOURCE_HEAD + held).bytes());
    let shape = match head.shape {
        Shape::Plain => "plain",
        Shape::Transwave => "transwave",
        Shape::ZoneSet => "zoneset",
    };
    let mut crc = Crc32::new();
    crc.update(&made.file);
    let mut out = String::new();
    let _ = write!(
        out,
        "stem {stem}\nbytes {}\ncrc {:08X}\nname {}\nshape {shape}\nrate {}\nframes {}\ncount {}\nroot {}\nperiod {}\ncost {cost}\nfree {}\nfit {}\nwhy {}\nlimit {PUT_MAX_BYTES}\n",
        made.file.len(),
        crc.finish(),
        head.name.as_str(),
        head.sref.rate,
        head.sref.frames,
        head.count,
        head.root,
        head.period_q16,
        free_beside_new().bytes(),
        fit(head).0,
        fit(head).1,
    );
    out
}

/// A refusal's message: the importer's own words where it has them.
pub fn message(fail: &Fail) -> String {
    match fail {
        Fail::Wav(error) => format!("not a WAV it reads: {error:?}"),
        Fail::WavTooBig(bytes) => {
            format!("a {bytes} B WAV: past the {MAX_EDITOR_WAV} B the editor reads")
        }
        Fail::Args(said) => said.clone(),
        Fail::Range => "the frames asked for aren't in the WAV".into(),
        Fail::NoWav => "no WAV held".into(),
        Fail::Long => format!("a wavetable from {MAX_WAVETABLE_SECONDS} s at most"),
        Fail::Import(error) => error.to_string(),
        Fail::Write(error) => format!("the source didn't write: {error:?}"),
    }
}

impl From<StoreError> for Fail {
    fn from(error: StoreError) -> Self {
        Fail::Write(SaveError::Store(error))
    }
}
