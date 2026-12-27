// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! The painter: it takes the GPU where one works and the CPU where none does,
//! and paints a layer into premultiplied RGBA pixels on whichever it holds.
//! The order is OpenGL ES, then Vulkan, then the CPU. A GPU that fails while
//! painting is given up for the next in that order, and the picture is painted
//! again there. One that crashed the last run is passed over the same way.

use std::cell::RefCell;
use std::path::PathBuf;
use std::sync::Arc;

use kernkraft_fs::Progress;
use skia_safe::surfaces;

use crate::backend::{Api, Backend, CpuReason, PainterOptions};
use crate::crash::CrashFlag;
use crate::error::SceneError;
use crate::geometry::{self, Rect, Transform};
use crate::glyphs::Outlines;
use crate::gpu::{self, Gpu, GpuError, Refusal, Way};
use crate::prepare::{self, Node};
use crate::scene::{Glyph, Layer};
use crate::store::Store;
use crate::walk::{pixels_info, Walk};
use crate::Face;

/// The most pixels one picture or effect may take: 8192 squared, which is
/// 256 MiB of finished picture and holds a slide at more than four times a 4K
/// screen.
pub(crate) const MOST_PIXELS: u64 = 1 << 26;

/// Why a way to the GPU that the last run died in is not taken.
const CRASHED: &str = "the last run crashed while it was at work";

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
    gpu: Option<Gpu>,
    backend: Backend,
}

impl Painter {
    /// Opens the GPU, or settles on the CPU and says why. The CPU is always
    /// there, so this cannot fail. After a run that died while OpenGL ES was
    /// at work this one starts on Vulkan, and after one that died in Vulkan on
    /// the CPU.
    pub fn new(options: PainterOptions) -> Painter {
        let mut painter = Painter {
            options,
            flag: None,
            store: RefCell::default(),
            outlines: Outlines::default(),
            gpu: None,
            // Whichever arm follows says what paints.
            backend: Backend::Cpu(CpuReason::NoGpu(String::new())),
        };
        match painter.open_flag() {
            Ok(None) => painter.start_first(),
            Ok(Some(Way::OpenGlEs)) => painter.start_vulkan(CRASHED.to_owned(), |vulkan| {
                let vulkan = vulkan.told();
                CpuReason::AfterCrash(format!("OpenGL ES: {CRASHED}; Vulkan: {vulkan}"))
            }),
            Ok(Some(Way::Vulkan)) => {
                let why = format!("Vulkan: {CRASHED}");
                painter.backend = Backend::Cpu(CpuReason::AfterCrash(why));
            }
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

    /// Opens the crash flag. Where the last run died with it set, the way it
    /// names; the flag is then cleared, so that one start only is told.
    fn open_flag(&mut self) -> Result<Option<Way>, CpuReason> {
        let opened = CrashFlag::open(&self.options.state_dir).and_then(|(flag, died)| {
            if died.is_some() {
                flag.clear()?;
            }
            Ok((flag, died))
        });
        let (flag, died) = opened.map_err(|error| self.unwritable(&error))?;
        self.flag = Some(flag);
        Ok(died)
    }

    /// What paints, and why where it is not a GPU.
    /// A painter that draws on the CPU alone, for what is written out: it
    /// opens no GPU and leaves no crash flag.
    pub fn cpu(cache_bytes: usize) -> Painter {
        let mut store = Store::default();
        store.set_budget(cache_bytes);
        Painter {
            options: PainterOptions {
                state_dir: PathBuf::new(),
                cache_bytes,
                allow_software_gpu: false,
            },
            flag: None,
            store: RefCell::new(store),
            outlines: Outlines::default(),
            gpu: None,
            backend: Backend::Cpu(CpuReason::NoGpu("drawing to a file".to_owned())),
        }
    }

    pub(crate) fn outlines(&mut self) -> &mut Outlines {
        &mut self.outlines
    }

    /// The outlines of the glyphs, in ems with `y` down.
    pub(crate) fn outlines_of(
        &mut self,
        face: &Arc<Face>,
        glyphs: &[Glyph],
    ) -> Result<Vec<Option<skia_safe::Path>>, SceneError> {
        self.outlines.of(face, glyphs)
    }

    pub fn backend(&self) -> &Backend {
        &self.backend
    }

    /// Opens the GPU again if the CPU is painting, as the person may ask after
    /// a crash or a lost device.
    pub fn try_gpu_again(&mut self) -> &Backend {
        if self.gpu.is_none() {
            let opened = match self.flag {
                Some(_) => Ok(None),
                None => self.open_flag(),
            };
            match opened {
                // Asked for, so tried even where the flag was found set.
                Ok(_) => {
                    // What the CPU kept is not what the GPU would draw.
                    self.store.get_mut().clear();
                    self.start_first();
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

    /// The bytes the GPU's own cache may take.
    fn gpu_cache(&self) -> usize {
        self.options.cache_bytes - self.options.cache_bytes / 2
    }

    /// Takes the first GPU of the order that works.
    fn start_first(&mut self) {
        let (software, cache) = (self.options.allow_software_gpu, self.gpu_cache());
        match self.under_flag(Way::OpenGlEs, || Gpu::opengl(software, cache)) {
            Some(Ok(gpu)) => self.take(gpu),
            Some(Err(opengl)) => {
                self.start_vulkan(opengl.told(), |vulkan| gpu::neither(&opengl, &vulkan));
            }
            None => {}
        }
    }

    /// Takes Vulkan, OpenGL ES having been passed over for `opengl_refused`.
    /// Where Vulkan is refused too, `else_cpu` says why the CPU paints.
    fn start_vulkan(
        &mut self,
        opengl_refused: String,
        else_cpu: impl FnOnce(Refusal) -> CpuReason,
    ) {
        let (software, cache) = (self.options.allow_software_gpu, self.gpu_cache());
        let open = || Gpu::vulkan(software, cache, opengl_refused);
        match self.under_flag(Way::Vulkan, open) {
            Some(Ok(gpu)) => self.take(gpu),
            Some(Err(vulkan)) => self.backend = Backend::Cpu(else_cpu(vulkan)),
            None => {}
        }
    }

    fn take(&mut self, gpu: Gpu) {
        self.backend = gpu.backend();
        self.gpu = Some(gpu);
    }

    /// Runs `open` with the crash flag naming `way`: a driver can crash while
    /// it starts as well as while it paints. None, with the reason kept, where
    /// the flag cannot be written.
    fn under_flag<T>(&mut self, way: Way, open: impl FnOnce() -> T) -> Option<T> {
        let flag = self.flag.as_ref()?;
        let opened = flag.set(way).and_then(|()| {
            let opened = open();
            flag.clear()?;
            Ok(opened)
        });
        match opened {
            Ok(opened) => Some(opened),
            Err(error) => {
                self.backend = Backend::Cpu(self.unwritable(&error));
                None
            }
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
        self.paint_parts(layers, scale, area, out, cancel, false)
    }

    /// As [`Painter::paint`], but of each top group only what its effects
    /// cast behind it, not the group itself.
    pub(crate) fn paint_behind(
        &mut self,
        layer: &Layer,
        scale: f64,
        out: &mut Pixels,
        cancel: &dyn Progress,
    ) -> Result<(), SceneError> {
        self.paint_parts(std::slice::from_ref(layer), scale, None, out, cancel, true)
    }

    fn paint_parts(
        &mut self,
        layers: &[Layer],
        scale: f64,
        area: Option<Rect>,
        out: &mut Pixels,
        cancel: &dyn Progress,
        behind_only: bool,
    ) -> Result<(), SceneError> {
        *out = Pixels::default();
        if !(scale.is_finite() && scale > 0.0) {
            return Err(SceneError::BadGeometry);
        }
        let mut nodes = Vec::new();
        let mut bounds = None;
        let mut drawing = 0;
        for layer in layers {
            let mut own = prepare::prepare(&layer.steps, &mut self.outlines)?;
            if behind_only {
                own.iter_mut().for_each(Node::leave_out);
            }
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

    /// Lets a GPU that failed with `why` go, and takes the next of the order:
    /// Vulkan after OpenGL ES, and the CPU after Vulkan.
    fn give_up(&mut self, why: String) {
        let Some(gpu) = &self.gpu else { return };
        let api = gpu.api().clone();
        // What the store holds is the lost context's.
        self.store.get_mut().clear();
        self.gpu = None;
        match api {
            Api::OpenGlEs => self.start_vulkan(why.clone(), |vulkan| {
                let vulkan = vulkan.told();
                CpuReason::Lost(format!("OpenGL ES: {why}; Vulkan: {vulkan}"))
            }),
            Api::Vulkan { opengl_refused } => {
                let why = format!("OpenGL ES: {opengl_refused}; Vulkan: {why}");
                self.backend = Backend::Cpu(CpuReason::Lost(why));
            }
        }
        self.share_cache();
    }

    /// Paints on a GPU, if one is held, going down the order while they fail.
    /// False where the CPU has the picture to paint.
    fn on_gpu(
        &mut self,
        nodes: &[Node],
        whole: Region,
        to_pixels: &Transform,
        data: &mut [u8],
        cancel: &dyn Progress,
    ) -> Result<bool, SceneError> {
        loop {
            let (Some(gpu), Some(flag)) = (&mut self.gpu, &self.flag) else {
                return Ok(false);
            };
            let painted = match flag.set(gpu.way()) {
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
                Ok(()) => return Ok(true),
                Err(GpuError::Scene(error)) => return Err(error),
                Err(GpuError::Lost(why)) => {
                    // Whatever that GPU left is not part of the next picture.
                    data.fill(0);
                    self.give_up(why);
                }
            }
        }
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
    use crate::backend::Api;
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
                text: Default::default(),
            })
            .collect();
        Step::Glyphs {
            face,
            glyphs,
            text: Default::default(),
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

    /// Names the test a child process is to run.
    const CHILD: &str = "KERN_SCENE_CHILD";
    /// Has EGL's default display be one with no window system.
    const HEADLESS: (&str, &str) = ("EGL_PLATFORM", "surfaceless");

    /// True in the child, which runs the body. The parent runs the test again
    /// with `environment` and passes as the child does.
    fn in_child(test: &str, environment: &[(&str, &str)]) -> bool {
        if std::env::var(CHILD).as_deref() == Ok(test) {
            return true;
        }
        let exe = std::env::current_exe().expect("the test program");
        let name = format!("painter::tests::{test}");
        let output = std::process::Command::new(exe)
            .args([name.as_str(), "--exact", "--nocapture"])
            .env(CHILD, test)
            .envs(environment.iter().copied())
            .output()
            .expect("the test runs");
        let all = String::from_utf8_lossy(&output.stdout);
        assert!(
            output.status.success() && all.contains("1 passed"),
            "{all}{}",
            String::from_utf8_lossy(&output.stderr)
        );
        false
    }

    /// Takes the GPU that is painting away, as Skia sees a device that is gone.
    fn lose(painter: &mut Painter) {
        painter.gpu.as_mut().expect("a GPU").abandon();
    }

    #[test]
    fn a_lost_opengl_repaints_on_vulkan_and_a_lost_vulkan_on_the_cpu() {
        let test = "a_lost_opengl_repaints_on_vulkan_and_a_lost_vulkan_on_the_cpu";
        if !in_child(test, &[HEADLESS]) {
            return;
        }
        let state = tempfile::tempdir().expect("a folder for the flag");
        let mut painter = Painter::new(PainterOptions {
            state_dir: state.path().to_owned(),
            cache_bytes: ROOM,
            allow_software_gpu: true,
        });
        assert!(matches!(
            painter.backend(),
            Backend::Gpu {
                api: Api::OpenGlEs,
                ..
            }
        ));
        // Shadows the store holds are the lost GPU's and go with it.
        let layer = slide(20.0, 2.0);
        let expected = painted(&mut painter, &layer);

        lose(&mut painter);
        let on_vulkan = painted(&mut painter, &layer);
        let Backend::Gpu {
            api: Api::Vulkan { opengl_refused },
            ..
        } = painter.backend()
        else {
            panic!("{:?}", painter.backend());
        };
        assert!(
            opengl_refused.contains("stopped answering"),
            "{opengl_refused}"
        );
        assert_eq!(
            (on_vulkan.width, on_vulkan.height),
            (expected.width, expected.height)
        );
        assert!(on_vulkan.data.iter().any(|&byte| byte != 0));

        lose(&mut painter);
        assert_eq!(painted(&mut painter, &layer), fresh(&layer));
        let Backend::Cpu(CpuReason::Lost(why)) = painter.backend() else {
            panic!("{:?}", painter.backend());
        };
        assert!(why.starts_with("OpenGL ES: "), "{why}");
        assert!(why.contains("; Vulkan: "), "{why}");

        // Asked again, the order starts from the top.
        assert!(matches!(
            painter.try_gpu_again(),
            Backend::Gpu {
                api: Api::OpenGlEs,
                ..
            }
        ));
    }

    #[test]
    fn a_lost_opengl_with_no_vulkan_repaints_on_the_cpu_and_keeps_both_reasons() {
        let test = "a_lost_opengl_with_no_vulkan_repaints_on_the_cpu_and_keeps_both_reasons";
        let no_vulkan = [
            HEADLESS,
            ("VK_DRIVER_FILES", "/dev/null/none"),
            ("VK_ICD_FILENAMES", "/dev/null/none"),
        ];
        if !in_child(test, &no_vulkan) {
            return;
        }
        let state = tempfile::tempdir().expect("a folder for the flag");
        let mut painter = Painter::new(PainterOptions {
            state_dir: state.path().to_owned(),
            cache_bytes: ROOM,
            allow_software_gpu: true,
        });
        lose(&mut painter);
        let layer = slide(20.0, 2.0);
        assert_eq!(painted(&mut painter, &layer), fresh(&layer));
        let Backend::Cpu(CpuReason::Lost(why)) = painter.backend() else {
            panic!("{:?}", painter.backend());
        };
        assert!(why.contains("stopped answering"), "{why}");
        assert!(why.contains("; Vulkan: "), "{why}");
        // The flag is clear: the next start takes the GPU.
        drop(painter);
        let next = Painter::new(PainterOptions {
            state_dir: state.path().to_owned(),
            cache_bytes: ROOM,
            allow_software_gpu: true,
        });
        assert!(matches!(next.backend(), Backend::Gpu { .. }));
    }
}
