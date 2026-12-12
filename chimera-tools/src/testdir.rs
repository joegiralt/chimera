// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! A scratch folder for one test, removed when it drops.

use std::path::{Path, PathBuf};

pub struct TestDir(PathBuf);

impl TestDir {
    /// A fresh, empty folder named for the test and this process.
    pub fn new(name: &str) -> Self {
        let path =
            std::env::temp_dir().join(format!("chimera-tools-{name}-{}", std::process::id()));
        // A leftover from a killed run: start clean.
        drop(std::fs::remove_dir_all(&path));
        std::fs::create_dir_all(&path).expect("the scratch folder is made");
        Self(path)
    }

    pub fn path(&self) -> &Path {
        &self.0
    }

    /// `text` written to `name` in the folder; its path.
    pub fn write(&self, name: &str, text: &str) -> String {
        self.write_bytes(name, text.as_bytes())
    }

    pub fn write_bytes(&self, name: &str, bytes: &[u8]) -> String {
        let path = self.0.join(name);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).expect("the parent folder is made");
        }
        std::fs::write(&path, bytes).expect("the file is written");
        path.to_string_lossy().into_owned()
    }

    pub fn read(&self, name: &str) -> String {
        std::fs::read_to_string(self.0.join(name)).expect("the file reads")
    }
}

impl Drop for TestDir {
    fn drop(&mut self) {
        drop(std::fs::remove_dir_all(&self.0));
    }
}
