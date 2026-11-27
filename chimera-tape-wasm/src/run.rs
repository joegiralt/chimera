// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! The two steps, pure: a WAV read and held, then made a source as
//! `chimera-import tape` makes it (`TapeOpts::from_args` on the same
//! flags, `build`, `write_source`), its frames `from..to` of the input.

use core::fmt::Write;
use core::ops::ControlFlow;
use std::path::Path;

use chimera_core::console::PUT_MAX_BYTES;
use chimera_core::dsp::tape_engine::read::Shape;
use chimera_core::project::SOURCE_HEAD;
use chimera_core::project::arena::Cost;
use chimera_core::storage::{
    Card, Crc32, SaveError, SourceHead, held_len, source_file, write_source,
};
use chimera_hal::store::{ReadSink, Store, StoreError};
use chimera_hal::testkit::MemStore;

use crate::preview::{Preview, preview};
use crate::tape::convert::{Channel, WavError, read_wav};
use crate::tape::{Built, ImportError, MAX_WAV_BYTES, TapeOpts, build, free_beside_new, name_of};

/// The largest WAV the editor takes: what fits a 32-bit page's memory
/// held four times over as it converts, far past `put`'s 1 MiB of source.
pub const MAX_EDITOR_WAV: u64 = 256 << 20;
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

/// Where a source plays from in a project of NEW (`load_kind`'s rule):
/// whole in the arena, else streamed (a plain source only), else not at all.
pub fn fit(head: &SourceHead) -> &'static str {
    let fits =
        held_len(head.sref).is_some_and(|held| Cost::of(SOURCE_HEAD + held) <= free_beside_new());
    match (fits, head.shape) {
        (true, _) => "whole",
        (false, Shape::Plain) => "streams",
        (false, Shape::Transwave | Shape::ZoneSet) => "refused",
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
        "stem {stem}\nbytes {}\ncrc {:08X}\nname {}\nshape {shape}\nrate {}\nframes {}\ncount {}\nroot {}\nperiod {}\ncost {cost}\nfree {}\nfit {}\nlimit {PUT_MAX_BYTES}\n",
        made.file.len(),
        crc.finish(),
        head.name.as_str(),
        head.sref.rate,
        head.sref.frames,
        head.count,
        head.root,
        head.period_q16,
        free_beside_new().bytes(),
        fit(head),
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
        Fail::Import(error) => error.to_string(),
        Fail::Write(error) => format!("the source didn't write: {error:?}"),
    }
}

impl From<StoreError> for Fail {
    fn from(error: StoreError) -> Self {
        Fail::Write(SaveError::Store(error))
    }
}
