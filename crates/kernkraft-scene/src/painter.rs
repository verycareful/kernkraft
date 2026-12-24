// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! The painter: it takes the GPU where one works and the CPU where none does,
//! and paints a layer into premultiplied RGBA pixels on whichever it holds.
//! A GPU that fails while painting is given up, and the picture is painted
//! again on the CPU.

use std::cell::RefCell;

use kernkraft_fs::Progress;
use skia_safe::surfaces;

use crate::backend::{Backend, CpuReason, PainterOptions};
use crate::crash::CrashFlag;
use crate::error::SceneError;
use crate::geometry::{self, Rect, Transform};
use crate::glyphs::Outlines;
use crate::gpu::{Gpu, GpuError};
use crate::prepare::{self, Node};
use crate::scene::Layer;
use crate::store::Store;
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
    /// Decoded pictures, shadows and reflections of paintings before. On a GPU
    /// its pictures are the GPU's, so it is emptied before the GPU is let go.
    store: RefCell<Store>,
    /// Glyph outlines read before, which are the same on every device.
    outlines: Outlines,
    /// Whether Vulkan is tried before OpenGL ES.
    vulkan: bool,
    gpu: Option<Gpu>,
    backend: Backend,
}

impl Painter {
    /// Opens the GPU, or settles on the CPU and says why. The CPU is always
    /// there, so this cannot fail. After a run that died while painting on the
    /// GPU, this one starts on the CPU.
    pub fn new(options: PainterOptions) -> Painter {
        Painter::open(options, true)
    }

    /// As [`Painter::new`], with OpenGL ES taken and Vulkan never tried: for
    /// measuring one against the other on a device that has both.
    pub fn over_opengl(options: PainterOptions) -> Painter {
        Painter::open(options, false)
    }

    fn open(options: PainterOptions, vulkan: bool) -> Painter {
        let mut painter = Painter {
            options,
            flag: None,
            store: RefCell::default(),
            outlines: Outlines::default(),
            vulkan,
            gpu: None,
            backend: Backend::Cpu(CpuReason::AfterCrash),
        };
        match painter.open_flag() {
            // The reason stays as it was made: this start is told of the crash.
            Ok(true) => {}
            Ok(false) => painter.start_gpu(),
            Err(why) => painter.backend = Backend::Cpu(why),
        }
        painter.share_cache();
        painter
    }

    /// Splits the bytes to be kept between the GPU's own cache and the store:
    /// half each on a GPU, and all of them the store's on the CPU.
    fn share_cache(&mut self) {
        let budget = match self.gpu {
            Some(_) => self.options.cache_bytes / 2,
            None => self.options.cache_bytes,
        };
        self.store.get_mut().set_budget(budget);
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
                Ok(_) => {
                    // What the CPU kept is not what the GPU would draw.
                    self.store.get_mut().clear();
                    self.start_gpu();
                }
                Err(why) => self.backend = Backend::Cpu(why),
            }
            self.share_cache();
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
            let cache = self.options.cache_bytes - self.options.cache_bytes / 2;
            let found = Gpu::open(self.vulkan, self.options.allow_software_gpu, cache);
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

    /// Paints `layers`, the first lowest, as one picture at `scale` pixels to
    /// the layer unit. Several layers are taken for objects changing together:
    /// they use kept shadows and reflections and keep none. `area`, in layer units, paints only the whole pixels
    /// that hold its part of the picture, each the same as in the whole.
    /// `cancel` is asked before each drawing step. `out` holds no picture
    /// after an error.
    pub fn paint(
        &mut self,
        layers: &[Layer],
        scale: f64,
        area: Option<Rect>,
        out: &mut Pixels,
        cancel: &dyn Progress,
    ) -> Result<(), SceneError> {
        *out = Pixels::default();
        if !(scale.is_finite() && scale > 0.0) {
            return Err(SceneError::BadGeometry);
        }
        let mut nodes = Vec::new();
        let mut bounds = None;
        let mut drawing = 0;
        for layer in layers {
            let own = prepare::prepare(&layer.steps, &mut self.outlines)?;
            // A layer that draws nothing has no place in the picture.
            if !own.is_empty() {
                drawing += 1;
                bounds = geometry::union(bounds, Some(layer.bounds));
                nodes.extend(own);
            }
        }
        // Objects painted together are changing together, as in a Morph, and
        // what they cast would be new again in the next frame: keeping it would
        // cost a texture each time and push out what is used again.
        self.store.get_mut().casting = drawing <= 1;
        let to_pixels = geometry::scaling(scale);
        let Some(whole) = shown(bounds, area, &to_pixels)? else {
            return Ok(());
        };
        let mut data = vec![0; whole.pixels() * 4];
        if !data.is_empty() && !self.on_gpu(&nodes, whole, &to_pixels, &mut data, cancel)? {
            on_cpu(&nodes, whole, &to_pixels, &mut data, cancel, &self.store)?;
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
                let painted = gpu.paint(nodes, whole, to_pixels, data, cancel, &self.store);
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
                self.store.get_mut().clear();
                self.gpu = None;
                self.share_cache();
                self.backend = Backend::Cpu(CpuReason::Lost(why));
                // Whatever the GPU left is not part of the CPU's picture.
                data.fill(0);
                Ok(false)
            }
        }
    }
}

impl Drop for Painter {
    fn drop(&mut self) {
        // The store's pictures are freed while their context is the thread's.
        // An error leaves nothing to do.
        if let Some(gpu) = &self.gpu {
            let _ = gpu.make_current();
        }
        self.store.get_mut().clear();
    }
}

/// The whole pixels to paint: those that hold `bounds`, or the part of it in
/// `area`. None where there is nothing to paint.
fn shown(
    bounds: Option<Rect>,
    area: Option<Rect>,
    to_pixels: &Transform,
) -> Result<Option<Region>, SceneError> {
    if let Some(a) = area {
        let numbers = [a.x, a.y, a.width, a.height];
        if !(numbers.iter().all(|v| v.is_finite()) && a.width >= 0.0 && a.height >= 0.0) {
            return Err(SceneError::BadGeometry);
        }
    }
    let Some(bounds) = bounds else {
        return Ok(None);
    };
    let held = geometry::mapped(bounds, to_pixels);
    let held = match area {
        None => held,
        Some(area) => match geometry::overlap(held, geometry::mapped(area, to_pixels)) {
            Some(part) => part,
            None => return Ok(None),
        },
    };
    Region::around(held).map(Some)
}

fn on_cpu(
    nodes: &[Node],
    whole: Region,
    to_pixels: &Transform,
    data: &mut [u8],
    cancel: &dyn Progress,
    store: &RefCell<Store>,
) -> Result<(), SceneError> {
    let info = pixels_info(whole.width, whole.height);
    let row = whole.width as usize * 4;
    let mut surface =
        surfaces::wrap_pixels(&info, data, row, None).ok_or(SceneError::Skia("a surface"))?;
    let walk = Walk {
        canvas: surface.canvas(),
        cancel,
        longest: None,
        store: Some(store),
    };
    let corner = geometry::moving(-(whole.x as f64), -(whole.y as f64));
    walk.nodes(nodes, &geometry::then(to_pixels, &corner))
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use kernkraft_fs::NoProgress;

    use std::slice::from_ref;
    use std::sync::Arc;

    use kernkraft_typeset::fonts::{FontRequest, FontSet};

    use super::*;
    use crate::paint::{Paint, Rgba};
    use crate::path::{FillRule, Path};
    use crate::scene::{Adjust, Bitmap, BlendMode, Crop, Effect, Fade, Glyph, LayerId, Step};
    use crate::store::Made;

    fn square(x: f64, side: f64, colour: Rgba) -> Step {
        Step::Fill {
            path: Path::rect(Rect {
                x,
                y: 0.0,
                width: side,
                height: side,
            }),
            paint: Paint::Solid(colour),
            rule: FillRule::NonZero,
        }
    }

    fn group(steps: Vec<Step>, effects: Vec<Effect>) -> Step {
        Step::Group {
            steps,
            opacity: 1.0,
            blend: BlendMode::Normal,
            clip: None,
            effects,
        }
    }

    /// A shadow and a reflection, both soft.
    fn casting() -> Vec<Effect> {
        vec![
            Effect::OuterShadow {
                blur: 6.0,
                distance: 5.0,
                direction: 45.0,
                colour: Rgba::BLACK,
                transform: Transform::default(),
            },
            Effect::Reflection {
                blur: 2.0,
                distance: 1.0,
                direction: 90.0,
                transform: Transform {
                    yy: -1.0,
                    y0: 40.0,
                    ..Transform::default()
                },
                fade: Fade {
                    from: (0.0, 20.0),
                    to: (0.0, 40.0),
                    start_alpha: 0.5,
                    start: 0.0,
                    end_alpha: 0.0,
                    end: 1.0,
                },
            },
        ]
    }

    /// A box that casts a shadow and a reflection, and beside it a mark of
    /// `width`, which stands for the letters typed into it.
    fn slide(box_side: f64, width: f64) -> Layer {
        let shape = group(
            vec![square(0.0, box_side, Rgba::opaque(200, 40, 40))],
            casting(),
        );
        let glow = Effect::Glow {
            radius: 3.0,
            colour: Rgba::opaque(255, 210, 80),
        };
        let text = group(vec![square(4.0, width, Rgba::BLACK)], vec![glow]);
        Layer::new(LayerId(1), vec![shape, text]).expect("a layer")
    }

    /// On the CPU, keeping at most `cache_bytes`.
    fn keeping(cache_bytes: usize) -> Painter {
        Painter::new(PainterOptions {
            state_dir: "/dev/null/painter".into(),
            cache_bytes,
            allow_software_gpu: false,
        })
    }

    fn painted(painter: &mut Painter, layer: &Layer) -> Pixels {
        let mut out = Pixels::default();
        painter
            .paint(from_ref(layer), 2.0, None, &mut out, &NoProgress)
            .expect("a picture");
        out
    }

    /// The picture a painter with nothing kept makes.
    fn fresh(layer: &Layer) -> Pixels {
        painted(&mut keeping(0), layer)
    }

    fn effects_made(painter: &Painter) -> u32 {
        painter.store.borrow().made.effects
    }

    const ROOM: usize = 1 << 26;

    #[test]
    fn a_typed_letter_does_not_redraw_an_unchanged_shapes_shadow() {
        let mut painter = keeping(ROOM);
        painted(&mut painter, &slide(20.0, 2.0));
        assert_eq!(effects_made(&painter), 2);
        let typed = slide(20.0, 3.0);
        assert_eq!(painted(&mut painter, &typed), fresh(&typed));
        assert_eq!(effects_made(&painter), 2);
    }

    #[test]
    fn a_shape_that_grows_the_picture_keeps_its_shadow() {
        let mut painter = keeping(ROOM);
        painted(&mut painter, &slide(20.0, 2.0));
        // Text past the box moves the picture's edge, not the shadow.
        let wide = slide(20.0, 60.0);
        assert_eq!(painted(&mut painter, &wide), fresh(&wide));
        assert_eq!(effects_made(&painter), 2);
    }

    #[test]
    fn a_changed_shape_draws_it_anew() {
        let mut painter = keeping(ROOM);
        painted(&mut painter, &slide(20.0, 2.0));
        let grown = slide(24.0, 2.0);
        assert_eq!(painted(&mut painter, &grown), fresh(&grown));
        assert_eq!(effects_made(&painter), 4);
    }

    #[test]
    fn the_store_stays_in_its_budget() {
        // Room for a few of these pictures, not for all of them.
        let budget = 100_000;
        let mut painter = keeping(budget);
        for side in 10..40 {
            let layer = slide(f64::from(side), 2.0);
            assert_eq!(painted(&mut painter, &layer), fresh(&layer));
            assert!(painter.store.borrow().held() <= budget);
        }
        assert!(painter.store.borrow().held() > 0);
    }

    #[test]
    fn on_a_gpu_a_kept_shadow_gives_the_same_pixels() {
        let state = tempfile::tempdir().expect("a folder for the flag");
        let gpu = |cache_bytes| {
            let painter = Painter::new(PainterOptions {
                state_dir: state.path().to_owned(),
                cache_bytes,
                allow_software_gpu: true,
            });
            assert!(matches!(painter.backend(), Backend::Gpu { .. }));
            painter
        };
        let layer = slide(20.0, 3.0);
        let expected = painted(&mut gpu(0), &layer);
        let mut painter = gpu(ROOM);
        painted(&mut painter, &slide(20.0, 2.0));
        assert_eq!(painted(&mut painter, &layer), expected);
        assert_eq!(effects_made(&painter), 2);
    }

    #[test]
    fn objects_painted_together_use_kept_shadows_and_keep_none() {
        let layers = [slide(20.0, 2.0), slide(24.0, 2.0)];
        let mut painter = keeping(ROOM);
        let mut together = Pixels::default();
        painter
            .paint(&layers, 2.0, None, &mut together, &NoProgress)
            .expect("one picture");
        assert_eq!(effects_made(&painter), 0);
        // What one object's own painting kept is used when they move together.
        painted(&mut painter, &layers[0]);
        assert_eq!(effects_made(&painter), 2);
        let mut again = Pixels::default();
        painter
            .paint(&layers, 2.0, None, &mut again, &NoProgress)
            .expect("one picture");
        assert_eq!(effects_made(&painter), 2);
        assert_eq!(again, together);
    }

    #[test]
    fn a_part_keeps_no_cut_shadow() {
        let layer = slide(20.0, 2.0);
        let mut painter = keeping(ROOM);
        let mut part = Pixels::default();
        let corner = Rect {
            x: 0.0,
            y: 0.0,
            width: 6.0,
            height: 6.0,
        };
        painter
            .paint(from_ref(&layer), 2.0, Some(corner), &mut part, &NoProgress)
            .expect("a part");
        assert_eq!(effects_made(&painter), 0);
        assert_eq!(painted(&mut painter, &layer), fresh(&layer));
        assert_eq!(effects_made(&painter), 2);
    }

    /// Letters of the bundled stand-in for Calibri, one over the next.
    fn letters(fonts: &FontSet, text: &str, paint: Paint) -> Step {
        let chosen = fonts
            .choose(&FontRequest {
                family: "Calibri",
                bold: false,
                italic: false,
                text,
                language: None,
            })
            .expect("a face");
        let face = fonts.face(chosen[0].1).expect("the face");
        let (data, index) = face.program();
        let program = kernkraft_font::Program::parse(data, index).expect("a font");
        let glyphs = text
            .chars()
            .zip(0..)
            .map(|(c, place)| Glyph {
                id: program.glyph_by_unicode(c).expect("a glyph"),
                x: f64::from(place) * 6.0,
                y: 20.0,
                size: 24.0,
                turn_about: None,
            })
            .collect();
        Step::Glyphs {
            face,
            glyphs,
            paint,
            transform: Transform::default(),
        }
    }

    #[test]
    fn a_letters_outline_is_read_once_across_paintings() {
        let fonts = FontSet::new(Vec::new(), Arc::default());
        let layer = |text| {
            let step = letters(&fonts, text, Paint::Solid(Rgba::BLACK));
            Layer::new(LayerId(3), vec![step]).expect("a layer")
        };
        let mut painter = keeping(ROOM);
        painted(&mut painter, &layer("noon on"));
        // n, o and the space.
        assert_eq!(painter.outlines.read, 3);
        let typed = layer("noon on a moon");
        assert_eq!(painted(&mut painter, &typed), fresh(&typed));
        // Only a and m are new.
        assert_eq!(painter.outlines.read, 5);
    }

    #[test]
    fn a_painter_that_keeps_nothing_makes_nothing_to_keep() {
        let mut painter = keeping(0);
        painted(&mut painter, &slide(20.0, 2.0));
        assert_eq!(painter.store.borrow().made, Made::default());
    }

    #[test]
    fn a_picture_is_decoded_once_and_let_go_with_its_bitmap() {
        let picture = |shade: u8| {
            let bitmap = Arc::new(Bitmap {
                width: 8,
                height: 8,
                rgba: [shade, 0, 0, 255].repeat(64),
            });
            let step = Step::Image {
                image: bitmap,
                placement: Transform {
                    xx: 8.0,
                    yy: 8.0,
                    ..Transform::default()
                },
                crop: Crop::default(),
                adjust: Adjust::default(),
            };
            Layer::new(LayerId(2), vec![step]).expect("a layer")
        };
        let mut painter = keeping(ROOM);
        let first = picture(100);
        painted(&mut painter, &first);
        painted(&mut painter, &first);
        assert_eq!(painter.store.borrow().made.pictures, 1);
        let held = painter.store.borrow().held();
        drop(first);
        // The next picture kept clears out what nothing can ask for again.
        let second = picture(200);
        assert_eq!(painted(&mut painter, &second), fresh(&second));
        assert_eq!(painter.store.borrow().held(), held);
    }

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
            .paint(&[layer], 1.0, None, &mut out, &NoProgress)
            .expect("the CPU paints it");
        assert!(matches!(
            painter.backend(),
            Backend::Cpu(CpuReason::Lost(why)) if !why.is_empty()
        ));
        assert_eq!(out.data, [0, 0, 0, 255].repeat(16));
    }
}
