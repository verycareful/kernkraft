// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! The painter: it takes the GPU where one works and the CPU where none does,
//! and paints a layer into premultiplied RGBA pixels on whichever it holds.
//! A GPU that fails while painting is given up, and the picture is painted
//! again on the CPU.

use kernkraft_fs::Progress;
use skia_safe::surfaces;

use crate::backend::{Backend, CpuReason, PainterOptions};
use crate::crash::CrashFlag;
use crate::error::SceneError;
use crate::geometry::{self, Rect, Transform};
use crate::gpu::{Gpu, GpuError};
use crate::prepare::{self, Node};
use crate::scene::Layer;
use crate::walk::{pixels_info, Walk};

/// The most pixels one picture or effect may take: 8192 squared, which is
/// 256 MiB of finished picture and holds a slide at more than four times a 4K
/// screen.
pub(crate) const MOST_PIXELS: u64 = 1 << 26;

/// A painted picture: premultiplied RGBA, rows from the top, with the pixel of
/// the scaled layer space its first pixel is.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Pixels {
    pub left: i64,
    pub top: i64,
    pub width: u32,
    pub height: u32,
    pub data: Vec<u8>,
}

/// A rectangle of device pixels.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Region {
    pub x: i64,
    pub y: i64,
    pub width: u32,
    pub height: u32,
}

impl Region {
    /// The whole pixels that hold `r`, which is in pixels.
    pub fn around(r: Rect) -> Result<Region, SceneError> {
        let (x, y) = (r.x.floor(), r.y.floor());
        let width = (r.x + r.width).ceil() - x;
        let height = (r.y + r.height).ceil() - y;
        let most = MOST_PIXELS as f64;
        if !(width * height <= most && width <= most && height <= most) {
            return Err(SceneError::TooLarge);
        }
        Ok(Region {
            x: x as i64,
            y: y as i64,
            width: width as u32,
            height: height as u32,
        })
    }

    pub fn pixels(self) -> usize {
        self.width as usize * self.height as usize
    }
}

/// Paints layers. It draws on the thread that calls it and stays on the thread
/// that made it, as a GPU context must. One painter at a time keeps its state
/// in a folder.
pub struct Painter {
    options: PainterOptions,
    /// None where the folder cannot be written, and then no GPU is taken: a
    /// driver that crashes would crash again at every start.
    flag: Option<CrashFlag>,
    gpu: Option<Gpu>,
    backend: Backend,
}

impl Painter {
    /// Opens the GPU, or settles on the CPU and says why. The CPU is always
    /// there, so this cannot fail. After a run that died while painting on the
    /// GPU, this one starts on the CPU.
    pub fn new(options: PainterOptions) -> Painter {
        let mut painter = Painter {
            options,
            flag: None,
            gpu: None,
            backend: Backend::Cpu(CpuReason::AfterCrash),
        };
        match painter.open_flag() {
            // The reason stays as it was made: this start is told of the crash.
            Ok(true) => {}
            Ok(false) => painter.start_gpu(),
            Err(why) => painter.backend = Backend::Cpu(why),
        }
        painter
    }

    /// Opens the crash flag. True where the last run died with it set; it is
    /// then cleared, so that one start only is told.
    fn open_flag(&mut self) -> Result<bool, CpuReason> {
        let opened = CrashFlag::open(&self.options.state_dir).and_then(|(flag, died)| {
            if died {
                flag.clear()?;
            }
            Ok((flag, died))
        });
        let (flag, died) = opened.map_err(|error| self.unwritable(&error))?;
        self.flag = Some(flag);
        Ok(died)
    }

    /// What paints, and why where it is not a GPU.
    pub fn backend(&self) -> &Backend {
        &self.backend
    }

    /// Opens the GPU again if the CPU is painting, as the person may ask after
    /// a crash or a lost device.
    pub fn try_gpu_again(&mut self) -> &Backend {
        if self.gpu.is_none() {
            let opened = match self.flag {
                Some(_) => Ok(false),
                None => self.open_flag(),
            };
            match opened {
                // Asked for, so tried even where the flag was found set.
                Ok(_) => self.start_gpu(),
                Err(why) => self.backend = Backend::Cpu(why),
            }
        }
        &self.backend
    }

    fn unwritable(&self, error: &std::io::Error) -> CpuReason {
        CpuReason::NoGpu(format!(
            "the crash flag in {} cannot be written: {error}",
            self.options.state_dir.display()
        ))
    }

    /// Opens the GPU under the crash flag: a driver can crash while it starts
    /// as well as while it paints.
    fn start_gpu(&mut self) {
        let Some(flag) = &self.flag else { return };
        let found = flag.set().and_then(|()| {
            let found = Gpu::open(self.options.allow_software_gpu, self.options.cache_bytes);
            flag.clear()?;
            Ok(found)
        });
        match found {
            Ok(Ok(gpu)) => {
                self.backend = gpu.backend();
                self.gpu = Some(gpu);
            }
            Ok(Err(why)) => self.backend = Backend::Cpu(why),
            Err(error) => self.backend = Backend::Cpu(self.unwritable(&error)),
        }
    }

    /// Paints `layer` at `scale` pixels to the layer unit. `cancel` is asked
    /// before each drawing step. `out` holds no picture after an error.
    pub fn paint(
        &mut self,
        layer: &Layer,
        scale: f64,
        out: &mut Pixels,
        cancel: &dyn Progress,
    ) -> Result<(), SceneError> {
        *out = Pixels::default();
        if !(scale.is_finite() && scale > 0.0) {
            return Err(SceneError::BadGeometry);
        }
        let nodes = prepare::prepare(&layer.steps)?;
        let to_pixels = geometry::scaling(scale);
        let whole = Region::around(geometry::mapped(layer.bounds, &to_pixels))?;
        let mut data = vec![0; whole.pixels() * 4];
        if !data.is_empty() && !self.on_gpu(&nodes, whole, &to_pixels, &mut data, cancel)? {
            on_cpu(&nodes, whole, &to_pixels, &mut data, cancel)?;
        }
        *out = Pixels {
            left: whole.x,
            top: whole.y,
            width: whole.width,
            height: whole.height,
            data,
        };
        Ok(())
    }

    /// Paints on the GPU, if one is held. False where the CPU has the picture
    /// to paint, from the start or because the GPU just failed.
    fn on_gpu(
        &mut self,
        nodes: &[Node],
        whole: Region,
        to_pixels: &Transform,
        data: &mut [u8],
        cancel: &dyn Progress,
    ) -> Result<bool, SceneError> {
        let (Some(gpu), Some(flag)) = (&mut self.gpu, &self.flag) else {
            return Ok(false);
        };
        let painted = match flag.set() {
            Err(error) => Err(GpuError::Lost(format!(
                "the crash flag cannot be written: {error}"
            ))),
            Ok(()) => {
                let painted = gpu.paint(nodes, whole, to_pixels, data, cancel);
                match flag.clear() {
                    Err(error) => Err(GpuError::Lost(format!(
                        "the crash flag cannot be cleared: {error}"
                    ))),
                    Ok(()) => painted,
                }
            }
        };
        match painted {
            Ok(()) => Ok(true),
            Err(GpuError::Scene(error)) => Err(error),
            Err(GpuError::Lost(why)) => {
                self.gpu = None;
                self.backend = Backend::Cpu(CpuReason::Lost(why));
                // Whatever the GPU left is not part of the CPU's picture.
                data.fill(0);
                Ok(false)
            }
        }
    }
}

fn on_cpu(
    nodes: &[Node],
    whole: Region,
    to_pixels: &Transform,
    data: &mut [u8],
    cancel: &dyn Progress,
) -> Result<(), SceneError> {
    let info = pixels_info(whole.width, whole.height);
    let row = whole.width as usize * 4;
    let mut surface =
        surfaces::wrap_pixels(&info, data, row, None).ok_or(SceneError::Skia("a surface"))?;
    let walk = Walk {
        canvas: surface.canvas(),
        cancel,
        longest: None,
    };
    let corner = geometry::moving(-(whole.x as f64), -(whole.y as f64));
    walk.nodes(nodes, &geometry::then(to_pixels, &corner))
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use kernkraft_fs::NoProgress;

    use super::*;
    use crate::paint::{Paint, Rgba};
    use crate::path::{FillRule, Path};
    use crate::scene::{LayerId, Step};

    #[test]
    fn a_lost_device_repaints_and_says_why() {
        let state = tempfile::tempdir().expect("a folder for the flag");
        let mut painter = Painter::new(PainterOptions {
            state_dir: state.path().to_owned(),
            cache_bytes: 1 << 26,
            allow_software_gpu: true,
        });
        assert!(matches!(painter.backend(), Backend::Gpu { .. }));
        let square = Step::Fill {
            path: Path::rect(Rect {
                x: 0.0,
                y: 0.0,
                width: 4.0,
                height: 4.0,
            }),
            paint: Paint::Solid(Rgba::BLACK),
            rule: FillRule::NonZero,
        };
        let layer = Layer::new(LayerId(1), vec![square]).expect("a layer");
        // Skia takes an abandoned context for a device that is gone.
        if let Some(gpu) = &mut painter.gpu {
            gpu.abandon();
        }
        let mut out = Pixels::default();
        painter
            .paint(&layer, 1.0, &mut out, &NoProgress)
            .expect("the CPU paints it");
        assert!(matches!(
            painter.backend(),
            Backend::Cpu(CpuReason::Lost(why)) if !why.is_empty()
        ));
        assert_eq!(out.data, [0, 0, 0, 255].repeat(16));
    }
}
