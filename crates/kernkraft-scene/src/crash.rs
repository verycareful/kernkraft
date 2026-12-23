// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! One byte on disk that is set while the GPU is at work. A driver that
//! crashes takes the process with it, so a byte found set at a start says the
//! last run died there.
//!
//! It is written in place and not flushed to the disk: it has to outlive the
//! process, which the system's file cache does, and it is written twice for
//! every painting.

use std::fs::{self, File, OpenOptions};
use std::io;
use std::os::unix::fs::FileExt;
use std::path::Path;

const FILE: &str = "painting";
const SET: u8 = 1;
const CLEAR: u8 = 0;

pub(crate) struct CrashFlag {
    file: File,
}

impl CrashFlag {
    /// Opens the flag in `folder`, making both as needed. True with it where
    /// the flag was left set.
    pub fn open(folder: &Path) -> io::Result<(CrashFlag, bool)> {
        fs::create_dir_all(folder)?;
        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(folder.join(FILE))?;
        let mut byte = [CLEAR];
        // A new file holds no byte, which reads as clear.
        let read = file.read_at(&mut byte, 0)?;
        let set = read == 1 && byte[0] == SET;
        Ok((CrashFlag { file }, set))
    }

    pub fn set(&self) -> io::Result<()> {
        self.file.write_all_at(&[SET], 0)
    }

    pub fn clear(&self) -> io::Result<()> {
        self.file.write_all_at(&[CLEAR], 0)
    }
}
