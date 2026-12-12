// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! chimera-tools: the repo's checks, budgets and release tools (chimera#81),
//! host only and light, so CI's tools job builds it in seconds.

mod budgets;
mod factory_zip;
mod file_size;
mod headers;
mod idents;
mod itcm;
#[cfg(test)]
mod justfile_tests;
mod lint_ratchet;
mod loop_count;
mod nm;
mod private;
mod ratchet;
mod ratio;
#[cfg(test)]
mod recipe_tests;
mod release;
mod repo;
mod scan;
mod scene;
mod stack_depth;
#[cfg(test)]
mod testdir;
mod usb;

use std::process::ExitCode;

const USAGE: &str = "\
usage: chimera-tools COMMAND …
  accept-scene …            the performance acceptance scene on the unit; --help for its options
  bank1-budget SET BIN      bank 1 under its set's budget (ADR 0198); BANK1_LOWER=1 lowers it,
                            BANK1_RAISE='ADR NNNN why' raises it
  bank2-budget SET ELF      bank 2 under its set's budget and its room; BANK2_LOWER, BANK2_RAISE likewise
  bank-row SET BIN ELF      one set's sizes, lines and deltas (`just bank-measure` builds every set)
  check-itcm ELF            ITCM holds only the residents tools/itcm-residents.txt lists
  demos                     the release notes' demo list, from projects.toml
  factory-zip PUB TAPES MAPS OUT  the card's factory set as one zip, or why not
  file-size                 .rs files over 1,000 lines warned, over 2,000 failed (ADR 0342)
  headers [--check]         write (or check) every published source's licence header (ADR 0330)
  idents …                  the single-letter names' ratchet (ADR 0342); `idents` alone for its usage
  lint-ratchet …            the clippy lints' per-file ratchets (ADR 0348); alone for its usage
  loop-count ELF SYMBOL     a render loop's cycles per sample
  release-version V NRPN.json  the release, the workspace and the NRPN chart name one version
  scan DIR [--no-deny]      the secrets and personal-data scan (ADR 0349)
  stack-depth STACK_BYTES   worst-case stack from a disassembly on stdin (ADR 0025)
  usb CMD …                 the USB console's developer commands; `usb` alone for its usage";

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
        "bank1-budget" => budgets::bank1_main(rest),
        "bank2-budget" => budgets::bank2_main(rest),
        "bank-row" => budgets::bank_row_main(rest),
        "check-itcm" => itcm::main(rest),
        "demos" => release::demos_main(),
        "factory-zip" => factory_zip::main(rest),
        "loop-count" => loop_count::main(rest),
        "release-version" => release::version_main(rest),
        "scan" => scan::main(rest),
        "stack-depth" => stack_depth::main(rest),
        "file-size" => file_size::main(),
        "headers" => headers::main(rest),
        "idents" => idents::main(rest),
        "lint-ratchet" => lint_ratchet::main(rest),
        "usb" => usb::main(rest),
        "accept-scene" => scene::main(rest),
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
