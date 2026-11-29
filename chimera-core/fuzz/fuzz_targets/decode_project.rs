// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

#![no_main]

// The assertions the project codec tests run on mutated files, on the
// fuzzer's bytes: raw (framing) and with the CRC repaired (records).
#[path = "../../tests/common/codec_util.rs"]
mod codec_util;

use chimera_core::project::Project;
use std::sync::{LazyLock, Mutex};

// One project for the run, never dropped: `Project::boxed` leaks its arena
// and kits ('static, as the unit's are), which LeakSanitizer fails on every
// input, or at exit once the project is gone. NEW before each input, so a
// saved input reproduces on its own.
static PROJECT: LazyLock<Mutex<Box<Project>>> = LazyLock::new(|| Mutex::new(Project::boxed().0));

libfuzzer_sys::fuzz_target!(|data: &[u8]| {
    let mut project = PROJECT.lock().unwrap();
    project.reset_to_new();
    codec_util::check_project_decode(data, &mut project);
    let mut fixed = data.to_vec();
    codec_util::fix_crc(&mut fixed);
    codec_util::check_project_decode(&fixed, &mut project);
});
