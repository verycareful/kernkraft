// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! What a painter is asked to use, and what it came to use.

use std::path::PathBuf;

/// What a painter is made with.
#[derive(Debug, Clone)]
pub struct PainterOptions {
    /// A folder of the app's own, where the painter keeps the flag that says a
    /// run died while painting.
    pub state_dir: PathBuf,
    /// The most bytes the GPU keeps of textures between paintings.
    pub cache_bytes: usize,
    /// Takes a GPU that is only software, which is slower than the CPU painter
    /// and so counts as none otherwise. For tests.
    pub allow_software_gpu: bool,
}

/// How a GPU is driven.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Api {
    /// Vulkan 1.1 or newer.
    Vulkan,
    /// OpenGL ES through EGL, where Vulkan 1.1 is missing or fails, with why
    /// it was passed over.
    OpenGlEs { vulkan_refused: String },
}

/// What paints.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Backend {
    Gpu {
        api: Api,
        /// The device's name, as its driver gives it.
        chip: String,
    },
    Cpu(CpuReason),
}

/// Why the CPU paints.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CpuReason {
    /// Neither Vulkan nor OpenGL ES works, or the crash flag cannot be kept.
    NoGpu(String),
    /// The only GPU is software, with its name.
    SoftwareGpu(String),
    /// The last run died while the GPU was painting.
    AfterCrash,
    /// The GPU failed while this painter used it.
    Lost(String),
}
