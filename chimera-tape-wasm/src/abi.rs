// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! The wasm exports (the table in the crate's doc): plain `extern "C"`
//! over the one `Shell`.
#![expect(
    clippy::unnecessary_safety_comment,
    reason = "each export's SAFETY text is its unsafe no_mangle's"
)]

use core::cell::RefCell;

use crate::preview::Preview;
use crate::run::{self, Fail, Held, Made};
use crate::tape::ImportError;
use crate::tape::convert::WavError;

/// What every export answers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(i32)]
pub enum Status {
    Ok = 0,
    /// Not a RIFF/WAVE with a whole `fmt ` and `data`, or one `hound` refuses.
    NotWav = -1,
    /// A rate outside 1 kHz to 768 kHz.
    BadRate = -2,
    /// A float sample NaN, infinite or past 1e6.
    NotAudio = -3,
    /// Past the editor's 256 MiB.
    WavTooBig = -4,
    /// Empty or silent.
    Silent = -5,
    /// Too few frames at the rate.
    TooShort = -6,
    /// The resampler refused the ratio.
    Resample = -7,
    /// A transwave's cycle doesn't fit the take whole.
    NoCycles = -8,
    /// Past `put`'s 1 MiB.
    TooBig = -9,
    /// `just tape`'s flags refused.
    BadArgs = -10,
    /// The frames asked for aren't in the WAV.
    BadRange = -11,
    /// `convert` before a `load`.
    NoWav = -12,
    /// The text isn't UTF-8, or past the buffer.
    BadText = -13,
    /// `write_source` refused it: never for what `build` made.
    Unwritten = -14,
    /// A wavetable from more than a minute of the take.
    TooLong = -15,
}

fn status_of(fail: &Fail) -> Status {
    match fail {
        Fail::Wav(WavError::NotWav | WavError::Read(_)) => Status::NotWav,
        Fail::Wav(WavError::BadRate) => Status::BadRate,
        Fail::Wav(WavError::NotAudio) => Status::NotAudio,
        Fail::WavTooBig(_) | Fail::Import(ImportError::WavTooBig { .. }) => Status::WavTooBig,
        Fail::Args(_) => Status::BadArgs,
        Fail::Range => Status::BadRange,
        Fail::NoWav => Status::NoWav,
        Fail::Long => Status::TooLong,
        Fail::Import(ImportError::Silent) => Status::Silent,
        Fail::Import(ImportError::TooShort { .. }) => Status::TooShort,
        Fail::Import(ImportError::Resample) => Status::Resample,
        Fail::Import(ImportError::NoCycles) => Status::NoCycles,
        Fail::Import(ImportError::TooBig { .. }) => Status::TooBig,
        Fail::Import(ImportError::Wav(_) | ImportError::Io(_)) => Status::NotWav,
        Fail::Import(ImportError::Save(_)) | Fail::Write(_) => Status::Unwritten,
    }
}

#[derive(Default)]
struct Shell {
    input: Vec<u8>,
    text: Vec<u8>,
    held: Option<Held>,
    report: String,
    made: Option<Made>,
}

thread_local! {
    static SHELL: RefCell<Shell> = RefCell::new(Shell::default());
}

fn with<R>(act: impl FnOnce(&mut Shell) -> R) -> R {
    SHELL.with(|shell| act(&mut shell.borrow_mut()))
}

impl Shell {
    fn text(&self, len: u32) -> Result<String, Status> {
        self.text
            .get(..len as usize)
            .and_then(|bytes| str::from_utf8(bytes).ok())
            .map(str::to_owned)
            .ok_or(Status::BadText)
    }

    /// The report `ok` writes, or `fail`'s message, and its status.
    fn answer<T>(
        &mut self,
        result: Result<T, Fail>,
        ok: impl FnOnce(&mut Shell, T) -> String,
    ) -> i32 {
        match result {
            Ok(value) => {
                self.report = ok(self, value);
                Status::Ok as i32
            }
            Err(fail) => {
                self.report = run::message(&fail);
                status_of(&fail) as i32
            }
        }
    }
}

// SAFETY (every `no_mangle` below, wasm32 only: a host build links the
// crate into chimera-desktop): each export's name is its own in the
// module: no other symbol of the crate or its dependencies is named
// `in_ptr`, `text_ptr`, `load`, `convert`, `report_ptr`, `report_len`,
// `out_ptr`, `out_len`, `preview_ptr`, `preview_len` or `preview_rate`.

// SAFETY: see above. The buffer is the `Shell`'s, unmoved until the next
// `in_ptr` or `load` (which takes it).
#[cfg_attr(target_arch = "wasm32", unsafe(no_mangle))]
pub extern "C" fn in_ptr(len: u32) -> *mut u8 {
    with(|shell| {
        shell.input = vec![0; len as usize];
        shell.input.as_mut_ptr()
    })
}

// SAFETY: see above; as `in_ptr`, until the next `text_ptr`.
#[cfg_attr(target_arch = "wasm32", unsafe(no_mangle))]
pub extern "C" fn text_ptr(len: u32) -> *mut u8 {
    with(|shell| {
        shell.text = vec![0; len as usize];
        shell.text.as_mut_ptr()
    })
}

// SAFETY: see above.
#[cfg_attr(target_arch = "wasm32", unsafe(no_mangle))]
pub extern "C" fn load(len: u32, name_len: u32) -> i32 {
    with(|shell| {
        shell.held = None;
        shell.made = None;
        let mut bytes = core::mem::take(&mut shell.input);
        bytes.truncate(len as usize);
        let result = match shell.text(name_len) {
            Ok(name) => run::load(bytes, &name),
            Err(status) => {
                shell.report = "the file's name isn't text".into();
                return status as i32;
            }
        };
        shell.answer(result, |shell, held| {
            let report = run::held_report(&held);
            shell.held = Some(held);
            report
        })
    })
}

// SAFETY: see above.
#[cfg_attr(target_arch = "wasm32", unsafe(no_mangle))]
pub extern "C" fn convert(len: u32, from: u32, to: u32) -> i32 {
    with(|shell| {
        shell.made = None;
        let args = match shell.text(len) {
            Ok(args) => args,
            Err(status) => {
                shell.report = "the options aren't text".into();
                return status as i32;
            }
        };
        let result = match &shell.held {
            Some(held) => run::convert(held, &args, from, to),
            None => Err(Fail::NoWav),
        };
        shell.answer(result, |shell, made| {
            let report = run::made_report(&made);
            shell.made = Some(made);
            report
        })
    })
}

// SAFETY: see above; valid until the next call that writes a report.
#[cfg_attr(target_arch = "wasm32", unsafe(no_mangle))]
pub extern "C" fn report_ptr() -> *const u8 {
    with(|shell| shell.report.as_ptr())
}

// SAFETY: see above.
#[cfg_attr(target_arch = "wasm32", unsafe(no_mangle))]
pub extern "C" fn report_len() -> u32 {
    with(|shell| shell.report.len() as u32)
}

// SAFETY: see above; valid until the next `load` or `convert`.
#[cfg_attr(target_arch = "wasm32", unsafe(no_mangle))]
pub extern "C" fn out_ptr() -> *const u8 {
    with(|shell| {
        shell
            .made
            .as_ref()
            .map_or(core::ptr::null(), |made| made.file.as_ptr())
    })
}

// SAFETY: see above.
#[cfg_attr(target_arch = "wasm32", unsafe(no_mangle))]
pub extern "C" fn out_len() -> u32 {
    with(|shell| shell.made.as_ref().map_or(0, |made| made.file.len() as u32))
}

fn preview_of<R>(read: impl FnOnce(&Preview) -> R, none: R) -> R {
    with(|shell| shell.made.as_ref().map_or(none, |made| read(&made.preview)))
}

// SAFETY: see above; valid until the next `load` or `convert`.
#[cfg_attr(target_arch = "wasm32", unsafe(no_mangle))]
pub extern "C" fn preview_ptr() -> *const f32 {
    preview_of(|shown| shown.samples.as_ptr(), core::ptr::null())
}

// SAFETY: see above.
#[cfg_attr(target_arch = "wasm32", unsafe(no_mangle))]
pub extern "C" fn preview_len() -> u32 {
    preview_of(|shown| shown.samples.len() as u32, 0)
}

// SAFETY: see above.
#[cfg_attr(target_arch = "wasm32", unsafe(no_mangle))]
pub extern "C" fn preview_rate() -> u32 {
    preview_of(|shown| shown.rate, 0)
}
