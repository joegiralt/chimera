// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! The self-update flasher's ITCM image (ADR 0344), for a firmware build
//! with bank 2: `chimera-flasher` built on its own (its own link, its own
//! target dir, so it can reach nothing of this one) and linked as the raw
//! image, its header sealed, and the result left in OUT_DIR for
//! `selfupdate`'s `include_bytes!`. Host builds get an empty file.

use std::env;
use std::error::Error;
use std::fs;
use std::path::PathBuf;
use std::process::Command;

use chimera_image::flasher::seal_blob;

const TARGET: &str = "thumbv7em-none-eabihf";

fn main() -> Result<(), Box<dyn Error>> {
    let out = PathBuf::from(env::var("OUT_DIR")?).join("flasher.bin");
    let manifest = PathBuf::from(env::var("CARGO_MANIFEST_DIR")?);
    let root = manifest.parent().ok_or("no workspace")?;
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
        fs::write(&out, [])?;
        return Ok(());
    }
    // `release-bin`'s wrapper (ADR 0388) reaches this build, but Cargo can't
    // see it: a directory of its own, so a blob built without it is never reused.
    println!("cargo:rerun-if-env-changed=RUSTC_WRAPPER");
    let wrapped =
        env::var("RUSTC_WRAPPER").is_ok_and(|wrapper| wrapper.ends_with("rustc-one-metadata"));
    let dir = if wrapped {
        "flasher-one-metadata"
    } else {
        "flasher"
    };
    let target_dir = root.join("target").join(dir);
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
        .status()?;
    assert!(status.success(), "the flasher's build failed");
    // Linked `--oformat=binary` (its build.rs): the ITCM image from 0x400.
    let image = target_dir
        .join(TARGET)
        .join("release")
        .join("chimera-flasher");
    let mut blob = fs::read(&image)?;
    seal_blob(&mut blob).ok_or("the flasher has no header, or is over BLOB_MAX")?;
    fs::write(&out, &blob)?;
    Ok(())
}
