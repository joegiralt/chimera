// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! `rust-nm`, shared by the bank-2 budget and the ITCM check.

use std::process::Command;

/// `rust-nm`'s output for `elf`, demangled if `demangle`.
pub fn rust_nm(elf: &str, demangle: bool) -> Result<String, String> {
    let mut command = Command::new("rust-nm");
    if demangle {
        command.arg("-C");
    }
    let done = command
        .arg(elf)
        .output()
        .map_err(|error| format!("rust-nm: {error}"))?;
    if !done.status.success() {
        return Err(format!(
            "rust-nm {elf} failed: {}",
            String::from_utf8_lossy(&done.stderr).trim()
        ));
    }
    String::from_utf8(done.stdout).map_err(|error| format!("rust-nm {elf}: {error}"))
}
