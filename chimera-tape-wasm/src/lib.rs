// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! The TAPE importer (`tape`), `chimera-import tape`'s own (chimera-desktop
//! re-exports it as `import::tape`), and the browser editor's TAPE import
//! over it: a WAV to the `.SRC` file `chimera-import tape` makes of it, byte
//! for byte. The file is written by `write_source` onto a `MemStore` card,
//! as the importer writes it onto the sim's. `tape-refs` makes the reference set
//! the editor's test holds this module to (`just editor-tape-refs`).
//!
//! | export | meaning |
//! |---|---|
//! | `in_ptr(len: u32) -> *mut u8` | room for `len` bytes of input (a WAV); valid until the next `in_ptr` |
//! | `text_ptr(len: u32) -> *mut u8` | room for `len` bytes of text (a file name, or the options) |
//! | `load(len: u32, name_len: u32) -> i32` | the input's WAV read and held (mixed to mono); the text its file name. Report: `rate`, `frames`, `name` |
//! | `convert(len: u32, from: u32, to: u32) -> i32` | the held WAV's input frames `from..to` made a source under the text's options, `just tape`'s flags one a line. Report: the source; output: the `.SRC` file; preview: its 12-bit samples |
//! | `report_ptr() -> *const u8`, `report_len() -> u32` | the last call's report, `<key> <value>` a line; on an error, its message |
//! | `out_ptr() -> *const u8`, `out_len() -> u32` | the last `convert`'s file |
//! | `preview_ptr() -> *const f32`, `preview_len() -> u32`, `preview_rate() -> u32` | the last `convert`'s samples as TAPE holds them, ±1, at `preview_rate`: a plain source's own; a transwave's frames swept at 220 Hz, at 48 kHz |
//!
//! Every pointer is into the one `Shell`; JS reads or writes it only
//! between calls (wasm32 is one thread). Every answer is a `Status`.

pub mod tape;

#[cfg(feature = "editor")]
pub mod abi;
#[cfg(feature = "editor")]
pub mod preview;
#[cfg(feature = "editor")]
pub mod refs;
#[cfg(feature = "editor")]
pub mod run;
