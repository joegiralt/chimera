// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! `tape-refs <dir>`: the reference set's WAVs (`refs::CASES`) into
//! `<dir>/<case>.wav`, the editor's frames alone into `<dir>/cli/<case>.wav`,
//! and `<dir>/cases.txt`, a case a line.

use std::path::Path;
use std::process::ExitCode;

use chimera_tape_wasm::refs::CASES;

fn main() -> ExitCode {
    let Some(dir) = std::env::args().nth(1) else {
        eprintln!("usage: tape-refs <dir>");
        return ExitCode::from(2);
    };
    let dir = Path::new(&dir);
    let mut lines = String::new();
    for case in CASES {
        let wrote = case
            .take()
            .and_then(|take| case.cut().map(|cut| (take, cut)))
            .map_err(|error| error.to_string())
            .and_then(|(take, cut)| {
                std::fs::create_dir_all(dir.join("cli")).map_err(|error| error.to_string())?;
                std::fs::write(dir.join(format!("{}.wav", case.name)), take)
                    .map_err(|error| error.to_string())?;
                std::fs::write(dir.join("cli").join(format!("{}.wav", case.name)), cut)
                    .map_err(|error| error.to_string())
            });
        if let Err(error) = wrote {
            eprintln!("tape-refs {}: {error}", case.name);
            return ExitCode::FAILURE;
        }
        lines.push_str(&case.line());
        lines.push('\n');
    }
    if let Err(error) = std::fs::write(dir.join("cases.txt"), lines) {
        eprintln!("tape-refs: {error}");
        return ExitCode::FAILURE;
    }
    ExitCode::SUCCESS
}
