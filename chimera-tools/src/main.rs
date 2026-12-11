// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! chimera-tools: the repo's checks, budgets and release tools (chimera#81),
//! host only and light, so CI's tools job builds it in seconds.

mod file_size;
mod headers;
mod idents;
mod lint_ratchet;
mod private;
mod ratchet;
mod repo;
#[cfg(test)]
mod testdir;

use std::process::ExitCode;

const USAGE: &str = "\
usage: chimera-tools COMMAND …
  file-size                 .rs files over 1,000 lines warned, over 2,000 failed (ADR 0342)
  headers [--check]         write (or check) every published source's licence header (ADR 0330)
  idents …                  the single-letter names' ratchet (ADR 0342); `idents` alone for its usage
  lint-ratchet …            the clippy lints' per-file ratchets (ADR 0348); alone for its usage";

/// Exit 1 if there is any error, else 0.
pub fn verdict(errors: &[String]) -> ExitCode {
    if errors.is_empty() {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let Some((command, rest)) = args.split_first() else {
        eprintln!("{USAGE}");
        return ExitCode::from(2);
    };
    let ran = match command.as_str() {
        "file-size" => file_size::main(),
        "headers" => headers::main(rest),
        "idents" => idents::main(rest),
        "lint-ratchet" => lint_ratchet::main(rest),
        other => {
            eprintln!("chimera-tools: no command {other}\n{USAGE}");
            return ExitCode::from(2);
        }
    };
    ran.unwrap_or_else(|error| {
        eprintln!("{error}");
        ExitCode::FAILURE
    })
}
