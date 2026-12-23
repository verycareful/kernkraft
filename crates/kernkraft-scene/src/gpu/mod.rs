// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! The GPU: Vulkan where it works, else OpenGL ES. Skia draws into textures
//! off screen and the pixels are read back.

mod egl;
mod vulkan;

use std::cell::RefCell;

use kernkraft_fs::Progress;
use skia_safe::gpu::{self, Budgeted, DirectContext, SurfaceOrigin};
use skia_safe::Color;

use crate::backend::{Api, Backend, CpuReason};
use crate::error::SceneError;
use crate::geometry::{self, Transform};
use crate::painter::Region;
use crate::prepare::Node;
use crate::store::Store;
use crate::walk::{pixels_info, Walk};

/// Why one of the two ways to a GPU was not taken.
enum Refusal {
    /// It does not work, with why.
    Broken(String),
    /// It works, but the only device is software, with its name.
    Software(String),
}

impl Refusal {
    fn told(&self) -> String {
        match self {
            Refusal::Broken(why) => why.clone(),
            Refusal::Software(name) => format!("only a software GPU, {name}"),
        }
    }
}

/// What holds the context Skia draws with.
enum Device {
    /// Only kept alive: every call goes through Skia's context.
    Vulkan {
        _device: Box<vulkan::Device>,
    },
    OpenGlEs(egl::Context),
}

/// Why a picture is not on the GPU.
pub(crate) enum GpuError {
    /// What was asked cannot be painted, whoever paints it.
    Scene(SceneError),
    /// The GPU failed, with how.
    Lost(String),
}

pub(crate) struct Gpu {
    // Before the device, so that it is dropped while the device still lives.
    context: DirectContext,
    device: Device,
    api: Api,
    chip: String,
}

impl Gpu {
    /// Vulkan, else OpenGL ES, else why the CPU has to paint. Without
    /// `vulkan`, OpenGL ES alone is tried.
    pub fn open(vulkan: bool, allow_software: bool, cache_bytes: usize) -> Result<Gpu, CpuReason> {
        let tried = if vulkan {
            vulkan::open(allow_software)
        } else {
            Err(Refusal::Broken("not asked for".to_owned()))
        };
        let refused = match tried {
            Ok((device, context, chip)) => {
                return Ok(Gpu::new(
                    context,
                    Device::Vulkan {
                        _device: Box::new(device),
                    },
                    Api::Vulkan,
                    chip,
                    cache_bytes,
                ));
            }
            Err(refused) => refused,
        };
        match egl::open(allow_software) {
            Ok((device, context, chip)) => {
                let api = Api::OpenGlEs {
                    vulkan_refused: refused.told(),
                };
                Ok(Gpu::new(
                    context,
                    Device::OpenGlEs(device),
                    api,
                    chip,
                    cache_bytes,
                ))
            }
            Err(also) => Err(match (&refused, &also) {
                (Refusal::Broken(vulkan), Refusal::Broken(gl)) => {
                    CpuReason::NoGpu(format!("Vulkan: {vulkan}; OpenGL ES: {gl}"))
                }
                (Refusal::Software(name), Refusal::Broken(_))
                | (Refusal::Broken(_), Refusal::Software(name)) => {
                    CpuReason::SoftwareGpu(name.clone())
                }
                (Refusal::Software(vulkan), Refusal::Software(gl)) => {
                    CpuReason::SoftwareGpu(format!("{vulkan}; {gl}"))
                }
            }),
        }
    }

    fn new(
        mut context: DirectContext,
        device: Device,
        api: Api,
        chip: String,
        cache_bytes: usize,
    ) -> Gpu {
        context.set_resource_cache_limit(cache_bytes);
        Gpu {
            context,
            device,
            api,
            chip,
        }
    }

    pub fn backend(&self) -> Backend {
        Backend::Gpu {
            api: self.api.clone(),
            chip: self.chip.clone(),
        }
    }

    /// Paints `nodes` into `data`, which holds the pixels of `whole`. A picture
    /// larger than a texture is painted piece by piece.
    pub fn paint(
        &mut self,
        nodes: &[Node],
        whole: Region,
        to_pixels: &Transform,
        data: &mut [u8],
        cancel: &dyn Progress,
        store: &RefCell<Store>,
    ) -> Result<(), GpuError> {
        self.make_current().map_err(GpuError::Lost)?;
        let drawn = self.pieces(nodes, whole, to_pixels, data, cancel, store);
        if matches!(drawn, Err(GpuError::Scene(SceneError::Cancelled))) {
            return drawn;
        }
        // Skia draws nothing where the GPU fails, and says so only here.
        if self.context.oomed() {
            return Err(GpuError::Lost("the GPU ran out of memory".to_owned()));
        }
        if self.context.is_device_lost() || self.context.abandoned() {
            return Err(GpuError::Lost("the GPU stopped answering".to_owned()));
        }
        drawn
    }

    fn pieces(
        &mut self,
        nodes: &[Node],
        whole: Region,
        to_pixels: &Transform,
        data: &mut [u8],
        cancel: &dyn Progress,
        store: &RefCell<Store>,
    ) -> Result<(), GpuError> {
        let longest = self
            .context
            .max_texture_size()
            .min(self.context.max_render_target_size());
        // Half the largest, to leave room for what a blur reads past a piece.
        let side = u32::try_from(longest / 2)
            .ok()
            .filter(|&side| side > 0)
            .ok_or_else(|| GpuError::Lost("the GPU takes no texture".to_owned()))?;
        let row = whole.width as usize * 4;
        for top in (0..whole.height).step_by(side as usize) {
            for left in (0..whole.width).step_by(side as usize) {
                let info = pixels_info(side.min(whole.width - left), side.min(whole.height - top));
                let mut surface = gpu::surfaces::render_target(
                    &mut self.context,
                    Budgeted::Yes,
                    &info,
                    None,
                    SurfaceOrigin::TopLeft,
                    None,
                    false,
                    None,
                )
                .ok_or_else(|| GpuError::Lost("the GPU made no surface".to_owned()))?;
                let canvas = surface.canvas();
                canvas.clear(Color::TRANSPARENT);
                let walk = Walk {
                    canvas,
                    cancel,
                    longest: Some(longest),
                    store: Some(store),
                };
                let corner = geometry::moving(
                    -((whole.x + i64::from(left)) as f64),
                    -((whole.y + i64::from(top)) as f64),
                );
                walk.nodes(nodes, &geometry::then(to_pixels, &corner))
                    .map_err(GpuError::Scene)?;
                let start = top as usize * row + left as usize * 4;
                if !surface.read_pixels(&info, &mut data[start..], row, (0, 0)) {
                    return Err(GpuError::Lost("the pixels cannot be read back".to_owned()));
                }
            }
        }
        Ok(())
    }

    /// Makes the OpenGL ES context this thread's, which something else on the
    /// thread may have changed. Vulkan has no such state.
    pub fn make_current(&self) -> Result<(), String> {
        match &self.device {
            Device::OpenGlEs(context) => context.make_current(),
            Device::Vulkan { .. } => Ok(()),
        }
    }

    /// Gives the context up as Skia does when its device is gone.
    #[cfg(test)]
    pub fn abandon(&mut self) {
        self.context.abandon();
    }
}

impl Drop for Gpu {
    fn drop(&mut self) {
        // The context frees what it holds on the GPU with GL calls, which
        // reach only the current context. An error leaves nothing to do.
        let _ = self.make_current();
    }
}
