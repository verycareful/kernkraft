// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! One byte on disk that names the way to the GPU while it is at work. A
//! driver that crashes takes the process with it, so a byte found set at a
//! start says the last run died there, and in which.
//!
//! It is written in place and not flushed to the disk: it has to outlive the
//! process, which the system's file cache does, and it is written twice for
//! every painting.

use std::fs::{self, File, OpenOptions};
use std::io;
use std::os::unix::fs::FileExt;
use std::path::Path;

use crate::gpu::Way;

const FILE: &str = "painting";
const CLEAR: u8 = 0;
const OPENGL_ES: u8 = 1;
const VULKAN: u8 = 2;

pub(crate) struct CrashFlag {
    file: File,
}

impl CrashFlag {
    /// Opens the flag in `folder`, making both as needed. With it, the way
    /// the flag was left naming. A byte that names neither is taken for
    /// Vulkan, the last of the order, so that no GPU is tried after it.
    pub fn open(folder: &Path) -> io::Result<(CrashFlag, Option<Way>)> {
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
        let left = match byte[0] {
            _ if read == 0 => None,
            CLEAR => None,
            OPENGL_ES => Some(Way::OpenGlEs),
            _ => Some(Way::Vulkan),
        };
        Ok((CrashFlag { file }, left))
    }

    pub fn set(&self, way: Way) -> io::Result<()> {
        let byte = match way {
            Way::OpenGlEs => OPENGL_ES,
            Way::Vulkan => VULKAN,
        };
        self.file.write_all_at(&[byte], 0)
    }

    pub fn clear(&self) -> io::Result<()> {
        self.file.write_all_at(&[CLEAR], 0)
    }
}
