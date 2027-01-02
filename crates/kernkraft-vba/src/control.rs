// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! What a run is allowed to use, and how it is stopped.

use std::sync::atomic::{AtomicBool, Ordering};

/// The most bytes a macro's strings, arrays and objects may hold at once. It
/// protects the app's memory: a slide macro needs a few megabytes, and this
/// leaves a phone with 4 GB room to keep working.
const MAX_MEMORY: usize = 256 * 1024 * 1024;
/// The most procedure calls open at once. VBA itself gives "Out of stack
/// space" at a few thousand frames.
const MAX_DEPTH: usize = 4096;
/// The stop switch and the limits of one run.
#[derive(Debug)]
pub struct Control {
    stop: AtomicBool,
    /// Bytes held by the macro's values.
    pub max_memory: usize,
    /// Procedure calls open at once.
    pub max_depth: usize,
}

impl Control {
    pub fn new() -> Self {
        Self {
            stop: AtomicBool::new(false),
            max_memory: MAX_MEMORY,
            max_depth: MAX_DEPTH,
        }
    }

    /// Ends the run at its next statement. Safe to call from any thread.
    pub fn stop(&self) {
        self.stop.store(true, Ordering::Relaxed);
    }

    pub fn is_stopped(&self) -> bool {
        self.stop.load(Ordering::Relaxed)
    }
}

impl Default for Control {
    fn default() -> Self {
        Self::new()
    }
}
