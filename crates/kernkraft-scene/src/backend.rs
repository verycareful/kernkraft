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
    /// OpenGL ES through EGL, taken before any other.
    OpenGlEs,
    /// Vulkan 1.1 or newer, where OpenGL ES is refused or fails, with why.
    Vulkan { opengl_refused: String },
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

/// Why the CPU paints. Where both ways to a GPU were tried, the text gives
/// why each was not taken, OpenGL ES's first.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CpuReason {
    /// Neither OpenGL ES nor Vulkan works, or the crash flag cannot be kept.
    NoGpu(String),
    /// No GPU is taken and at least one way found only a software one.
    SoftwareGpu(String),
    /// The last run died while a GPU was at work: in Vulkan, or in OpenGL ES
    /// with Vulkan refused too.
    AfterCrash(String),
    /// A GPU failed while this painter used it, and nothing after it in the
    /// order works.
    Lost(String),
}
