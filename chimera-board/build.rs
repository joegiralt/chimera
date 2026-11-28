// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! The self-update flasher's ITCM image (ADR 0344), for a firmware build
//! with bank 2: `chimera-flasher` built on its own (its own link, its own
//! target dir, so it can reach nothing of this one), its loadable bytes cut
//! from the ELF, its header sealed, and the result left in OUT_DIR for
//! `selfupdate`'s `include_bytes!`. Host builds get an empty file.

use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use chimera_image::flasher::{ITCM_BLOB, seal_blob};

const TARGET: &str = "thumbv7em-none-eabihf";

fn main() {
    let out = PathBuf::from(env::var("OUT_DIR").expect("OUT_DIR")).join("flasher.bin");
    let manifest = PathBuf::from(env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR"));
    let root = manifest.parent().expect("the workspace");
    for dir in [
        "chimera-flasher",
        "chimera-image/src",
        "chimera-fat/src",
        "chimera-hal/src",
    ] {
        println!("cargo:rerun-if-changed={}", root.join(dir).display());
    }
    println!("cargo:rerun-if-changed=build.rs");
    let wanted = env::var("TARGET").is_ok_and(|target| target == TARGET)
        && env::var_os("CARGO_FEATURE_BANK2").is_some();
    if !wanted {
        fs::write(&out, []).expect("an empty flasher");
        return;
    }
    let target_dir = root.join("target").join("flasher");
    // A gate build's flasher carries the gate's card fault (G6).
    let features = if env::var_os("CARGO_FEATURE_BANK2_GATE").is_some() {
        "image,gate"
    } else {
        "image"
    };
    let cargo = env::var("CARGO").unwrap_or_else(|_| "cargo".into());
    let status = Command::new(cargo)
        .current_dir(root)
        .args([
            "build",
            "--release",
            "-p",
            "chimera-flasher",
            "--features",
            features,
        ])
        .args(["--target", TARGET])
        .arg("--target-dir")
        .arg(&target_dir)
        .env_remove("CARGO_ENCODED_RUSTFLAGS")
        .env_remove("RUSTFLAGS")
        .env_remove("CARGO_TARGET_DIR")
        .env_remove("CARGO_BUILD_TARGET")
        .status()
        .expect("cargo for the flasher");
    assert!(status.success(), "the flasher's build failed");
    let elf = target_dir
        .join(TARGET)
        .join("release")
        .join("chimera-flasher");
    let mut blob = load_image(&elf);
    seal_blob(&mut blob).expect("the flasher's header, and at most BLOB_MAX");
    fs::write(&out, &blob).expect("flasher.bin");
}

fn word(bytes: &[u8], at: usize) -> usize {
    u32::from_le_bytes(bytes[at..at + 4].try_into().expect("4 bytes")) as usize
}

fn half(bytes: &[u8], at: usize) -> usize {
    u16::from_le_bytes(bytes[at..at + 2].try_into().expect("2 bytes")) as usize
}

/// The ELF32's loaded bytes (PT_LOAD with file bytes) laid out from
/// `ITCM_BLOB`, gaps zero: what the firmware copies to ITCM.
fn load_image(elf: &Path) -> Vec<u8> {
    let bytes = fs::read(elf).expect("the flasher's ELF");
    assert_eq!(&bytes[..5], b"\x7fELF\x01", "an ELF32");
    let (phoff, phentsize, phnum) = (word(&bytes, 0x1C), half(&bytes, 0x2A), half(&bytes, 0x2C));
    let mut image = Vec::new();
    for index in 0..phnum {
        let header = phoff + index * phentsize;
        let (kind, offset, paddr, filesz) = (
            word(&bytes, header),
            word(&bytes, header + 4),
            word(&bytes, header + 12),
            word(&bytes, header + 16),
        );
        // lld's first PT_LOAD holds the ELF's own headers, at 0: not code.
        let headers = offset == 0 && paddr < ITCM_BLOB as usize;
        if kind != 1 || filesz == 0 || headers {
            continue;
        }
        let at = paddr
            .checked_sub(ITCM_BLOB as usize)
            .expect("loaded at or above ITCM_BLOB");
        if image.len() < at + filesz {
            image.resize(at + filesz, 0);
        }
        image[at..at + filesz].copy_from_slice(&bytes[offset..offset + filesz]);
    }
    image
}
