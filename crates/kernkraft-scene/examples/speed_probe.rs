// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! A throwaway measure of how fast slides are laid out and painted: three
//! slides built by hand, timed at the screen size of the device it runs on, on
//! Vulkan, on OpenGL ES and on the CPU.
//!
//! It runs as a plain program, so copying the pictures to a screen, decoding a
//! photo and reading a file are not in its numbers. Everything runs on one
//! thread.

use std::error::Error;
use std::path::PathBuf;
use std::slice::from_ref;
use std::sync::Arc;
use std::time::{Duration, Instant};

use kernkraft_font::FontList;
use kernkraft_fs::NoProgress;
use kernkraft_scene::{
    Adjust, Api, Backend, Bitmap, BlendMode, Cap, Compound, Crop, Dash, Effect, Fade, FillRule,
    Glyph, Join, Layer, LayerId, Paint, Painter, PainterOptions, Path, Pixels, Rect, Rgba, Space,
    Step, Stops, Stroke, Transform,
};
use kernkraft_typeset::fonts::FontSet;
use kernkraft_typeset::frame::{Frame, Insets};
use kernkraft_typeset::line::TextLayout;
use kernkraft_typeset::paragraph::{layout, Caps, FontSpec, Paragraph, ParagraphStyle, Run};

type Outcome<T> = Result<T, Box<dyn Error>>;

/// The label of the build, so that a table cannot be taken for another's.
const LABEL: &str = include_str!("../../../VERSION");

/// What a painter may keep between paintings: the size of Skia's own cache.
const CACHE: usize = 256 << 20;

/// A 16:9 slide in points (12192000 by 6858000 EMU, ECMA-376-1 19.2.1.36).
const SLIDE: (f64, f64) = (960.0, 540.0);
/// The screen measured, in pixels: a phone held upright, or a desktop's.
const PHONE: bool = cfg!(target_os = "android");
const SCREEN: (f64, f64) = if PHONE {
    (1080.0, 2340.0)
} else {
    (2560.0, 1440.0)
};
/// The design's targets in milliseconds, phone then desktop.
const TYPED_TARGET: (f64, f64) = (50.0, 30.0);
const ZOOM_TARGET: (f64, f64) = (300.0, 150.0);
const MORPH_TARGET: (f64, f64) = (1000.0 / 30.0, 1000.0 / 60.0);
const FIRST_TARGET: (f64, f64) = (2500.0, 1000.0);
const ZOOM: f64 = 2.0;
/// Each zoomed or first painting is this much larger than the one before, so
/// that no shadow kept from it stands in: a real zoom changes the scale.
const STEP: f64 = 1e-4;

/// A measure stops after this many samples or this much time, whichever comes
/// first, but takes at least [`FEWEST`].
const MOST: usize = 100;
const FEWEST: usize = 10;
const BUDGET: Duration = Duration::from_secs(4);
const MORPH_FRAMES: usize = 60;
const MORPHED: usize = 10;
/// A 12-megapixel photo, 4:3.
const PHOTO: (u32, u32) = (4000, 3000);

const TYPED: &str = "the quick brown fox jumps over the lazy dog and runs on ";

const SENTENCES: &str = "Revenue grew in every region this quarter, led by steady demand for the \
     service plans. Costs rose more slowly than sales, so the margin widened by two points. \
     Hiring is on track, and the new warehouse opens in the spring. ";

struct TextBox {
    frame: Frame,
    origin: (f64, f64),
    paragraphs: Vec<Paragraph>,
    fill: Rgba,
    effects: bool,
}

fn run(text: &str, size: f64, bold: bool) -> Run {
    Run {
        text: text.to_owned(),
        font: FontSpec {
            family: "Calibri".to_owned(),
            bold,
            italic: false,
        },
        size,
        spacing: 0.0,
        baseline: 0.0,
        caps: Caps::None,
        language: None,
        kern: true,
    }
}

fn paragraph(text: &str, size: f64, bold: bool) -> Paragraph {
    Paragraph {
        runs: vec![run(text, size, bold)],
        style: ParagraphStyle::default(),
    }
}

/// The default text insets of DrawingML: 91440 EMU at the sides and 45720
/// above and below (ECMA-376-1 21.1.2.1.1).
fn frame(width: f64, height: f64) -> Frame {
    let mut frame = Frame::new(width, height);
    frame.insets = Insets {
        left: 7.2,
        top: 3.6,
        right: 7.2,
        bottom: 3.6,
    };
    frame
}

fn line(width: f64) -> Stroke {
    Stroke {
        width,
        cap: Cap::Flat,
        join: Join::Round,
        dash: Dash::Solid,
        compound: Compound::Single,
        head: None,
        tail: None,
    }
}

fn filled(path: Path, paint: Paint) -> Step {
    Step::Fill {
        path,
        paint,
        rule: FillRule::NonZero,
    }
}

fn grouped(steps: Vec<Step>, effects: Vec<Effect>) -> Step {
    Step::Group {
        steps,
        opacity: 1.0,
        blend: BlendMode::Normal,
        clip: None,
        effects,
    }
}

fn shadow() -> Effect {
    Effect::OuterShadow {
        blur: 10.0,
        distance: 4.0,
        direction: 45.0,
        colour: Rgba {
            r: 0,
            g: 0,
            b: 0,
            a: 110,
        },
        transform: Transform::default(),
    }
}

/// The mirror image under a box whose bottom edge is at `bottom`, fading out
/// over a third of its height.
fn reflection(area: Rect) -> Effect {
    let bottom = area.y + area.height;
    Effect::Reflection {
        blur: 2.0,
        distance: 2.0,
        direction: 90.0,
        transform: Transform {
            yy: -1.0,
            y0: 2.0 * bottom,
            ..Transform::default()
        },
        fade: Fade {
            from: (area.x, bottom),
            to: (area.x, bottom + area.height),
            start_alpha: 0.5,
            start: 0.0,
            end_alpha: 0.0,
            end: 0.3,
        },
    }
}

/// The glyph steps of a set text whose box's top left corner is at `origin`:
/// one step for each stretch of glyphs in one face.
fn text_steps(set: &TextLayout, origin: (f64, f64), fonts: &FontSet) -> Outcome<Vec<Step>> {
    let mut transform = set.to_box;
    transform.x0 += origin.0;
    transform.y0 += origin.1;
    let shown = set.lines.iter().take(set.shown);
    let mut steps = Vec::new();
    for range in shown
        .map(|line| line.glyphs.clone())
        .chain([set.ellipsis.clone()])
    {
        for same in set.glyphs[range].chunk_by(|a, b| a.face == b.face) {
            let Some(first) = same.first() else {
                continue;
            };
            steps.push(Step::Glyphs {
                face: fonts.face(first.face)?,
                glyphs: same
                    .iter()
                    .map(|g| Glyph {
                        id: g.id,
                        x: g.x,
                        y: g.y,
                        size: g.size,
                        turn_about: g.turn_about,
                    })
                    .collect(),
                paint: Paint::Solid(Rgba::opaque(20, 20, 30)),
                transform,
            });
        }
    }
    Ok(steps)
}

/// The box's steps, from a layout already made.
fn box_steps(item: &TextBox, set: &TextLayout, fonts: &FontSet) -> Outcome<Vec<Step>> {
    let area = Rect {
        x: item.origin.0,
        y: item.origin.1,
        width: item.frame.width,
        height: item.frame.height,
    };
    let shape = vec![
        filled(Path::rect(area), Paint::Solid(item.fill)),
        Step::Stroke {
            path: Path::rect(area),
            paint: Paint::Solid(Rgba::opaque(60, 80, 140)),
            stroke: line(1.0),
        },
    ];
    let text = text_steps(set, item.origin, fonts)?;
    Ok(if item.effects {
        let glow = Effect::Glow {
            radius: 4.0,
            colour: Rgba {
                r: 255,
                g: 210,
                b: 80,
                a: 200,
            },
        };
        vec![
            grouped(shape, vec![shadow(), reflection(area)]),
            grouped(text, vec![glow]),
        ]
    } else {
        shape.into_iter().chain(text).collect()
    })
}

fn box_layer(id: u64, item: &TextBox, fonts: &FontSet) -> Outcome<Layer> {
    let set = layout(&item.paragraphs, &item.frame, fonts)?;
    Ok(Layer::new(LayerId(id), box_steps(item, &set, fonts)?)?)
}

fn background() -> Outcome<Layer> {
    let whole = Rect {
        x: 0.0,
        y: 0.0,
        width: SLIDE.0,
        height: SLIDE.1,
    };
    let stops = Stops {
        list: vec![(0.0, Rgba::WHITE), (1.0, Rgba::opaque(215, 228, 245))],
        space: Space::Srgb,
    };
    let gradient = Paint::Linear {
        from: (0.0, 0.0),
        to: (0.0, SLIDE.1),
        stops,
    };
    Ok(Layer::new(
        LayerId(0),
        vec![filled(Path::rect(whole), gradient)],
    )?)
}

/// Forty text boxes, five across and eight down.
fn many_boxes() -> Vec<TextBox> {
    (0..40)
        .map(|i| {
            let (column, row) = (f64::from(i % 5), f64::from(i / 5));
            let text = format!("Point {}: sales rose again, and costs held.", i + 1);
            TextBox {
                frame: frame(176.0, 56.0),
                origin: (16.0 + column * 188.0, 18.0 + row * 64.0),
                paragraphs: vec![paragraph(&text, 12.0, false)],
                fill: Rgba::opaque(244, 247, 252),
                effects: false,
            }
        })
        .collect()
}

/// One box over most of the slide, with a title and some two hundred words.
fn large_box(effects: bool) -> TextBox {
    let mut paragraphs = vec![paragraph("The quarter in brief", 32.0, true)];
    paragraphs.extend((0..5).map(|_| paragraph(SENTENCES, 16.0, false)));
    TextBox {
        frame: frame(860.0, 420.0),
        origin: (50.0, 40.0),
        paragraphs,
        fill: Rgba::WHITE,
        effects,
    }
}

/// A picture with detail at every pixel, so that scaling it down is real work.
fn photo() -> Arc<Bitmap> {
    let (width, height) = PHOTO;
    let mut rgba = Vec::with_capacity(width as usize * height as usize * 4);
    for y in 0..height {
        for x in 0..width {
            let grain = (x.wrapping_mul(73).wrapping_add(y.wrapping_mul(151)) % 32) as u8;
            rgba.extend([
                (x * 224 / width) as u8 + grain,
                (y * 224 / height) as u8 + grain,
                160 + grain,
                255,
            ]);
        }
    }
    Arc::new(Bitmap {
        width,
        height,
        rgba,
    })
}

/// The photo page: the picture with a shadow, and a caption.
fn photo_layers(image: &Arc<Bitmap>, fonts: &FontSet) -> Outcome<Vec<Layer>> {
    let picture = Step::Image {
        image: image.clone(),
        placement: Transform {
            xx: 640.0,
            x0: 160.0,
            yy: 480.0,
            y0: 20.0,
            ..Transform::default()
        },
        crop: Crop::default(),
        adjust: Adjust::default(),
    };
    let caption = TextBox {
        frame: frame(640.0, 30.0),
        origin: (160.0, 505.0),
        paragraphs: vec![paragraph(
            "The new warehouse, seen from the road",
            14.0,
            false,
        )],
        fill: Rgba::WHITE,
        effects: false,
    };
    Ok(vec![
        background()?,
        Layer::new(LayerId(1), vec![grouped(vec![picture], vec![shadow()])])?,
        box_layer(2, &caption, fonts)?,
    ])
}

fn box_slide(items: &[TextBox], fonts: &FontSet) -> Outcome<Vec<Layer>> {
    let mut layers = vec![background()?];
    for (id, item) in (1..).zip(items) {
        layers.push(box_layer(id, item, fonts)?);
    }
    Ok(layers)
}

#[derive(Clone, Copy)]
enum Slide {
    Boxes,
    Large,
    Photo,
}

/// In the order of [`Slide`].
const SLIDES: [(Slide, &str); 3] = [
    (Slide::Boxes, "40 boxes"),
    (Slide::Large, "large box, effects"),
    (Slide::Photo, "photo page"),
];

fn slide_layers(slide: Slide, image: &Arc<Bitmap>, fonts: &FontSet) -> Outcome<Vec<Layer>> {
    match slide {
        Slide::Boxes => box_slide(&many_boxes(), fonts),
        Slide::Large => box_slide(&[large_box(true)], fonts),
        Slide::Photo => photo_layers(image, fonts),
    }
}

fn fonts() -> FontSet {
    FontSet::new(Vec::new(), Arc::new(FontList::default()))
}

/// A painter as an app would have it, over one of the three things that paint.
#[derive(Clone, Copy)]
enum Over {
    Vulkan,
    OpenGlEs,
    Cpu,
}

impl Over {
    fn name(self) -> &'static str {
        match self {
            Over::Vulkan => "Vulkan",
            Over::OpenGlEs => "OpenGL ES",
            Over::Cpu => "CPU",
        }
    }

    /// The folder for the painter's crash flag, beside the program, which a
    /// phone lets it write to. The CPU's can never be made, which is how a
    /// painter is held to the CPU.
    fn folder(self) -> Outcome<PathBuf> {
        let program = std::env::current_exe()?;
        let folder = program.parent().ok_or("the program has no folder")?;
        Ok(match self {
            Over::Vulkan => folder.join("kern-probe-vulkan"),
            Over::OpenGlEs => folder.join("kern-probe-opengl"),
            Over::Cpu => "/dev/null/painter".into(),
        })
    }

    fn painter(self) -> Outcome<Painter> {
        let options = PainterOptions {
            state_dir: self.folder()?,
            cache_bytes: CACHE,
            allow_software_gpu: false,
        };
        Ok(match self {
            Over::OpenGlEs => Painter::over_opengl(options),
            Over::Vulkan | Over::Cpu => Painter::new(options),
        })
    }

    /// Whether `painter` paints with what was asked for, and not with what it
    /// fell back to.
    fn holds(self, painter: &Painter) -> bool {
        match (self, painter.backend()) {
            (Over::Vulkan, Backend::Gpu { api, .. }) => *api == Api::Vulkan,
            (Over::OpenGlEs, Backend::Gpu { api, .. }) => *api != Api::Vulkan,
            (Over::Cpu, Backend::Cpu(_)) => true,
            _ => false,
        }
    }
}

/// Paints each layer as its own picture, as an app stacks them.
fn paint_each(
    painter: &mut Painter,
    layers: &[Layer],
    scale: f64,
    area: Option<Rect>,
    out: &mut Pixels,
) -> Outcome<()> {
    for layer in layers {
        painter.paint(from_ref(layer), scale, area, out, &NoProgress)?;
    }
    Ok(())
}

fn milliseconds(start: Instant) -> f64 {
    start.elapsed().as_secs_f64() * 1000.0
}

/// The median and the 95th percentile, in milliseconds.
#[derive(Clone, Copy)]
struct Timed {
    median: f64,
    p95: f64,
}

fn summary(samples: &mut [f64]) -> Timed {
    samples.sort_by(f64::total_cmp);
    let at = |share: f64| {
        let rank = (share * samples.len() as f64).ceil() as usize;
        samples.get(rank.saturating_sub(1)).copied().unwrap_or(0.0)
    };
    Timed {
        median: at(0.5),
        p95: at(0.95),
    }
}

/// Runs `once`, which returns what it took in milliseconds, until enough
/// samples are taken.
fn sampled(mut once: impl FnMut(usize) -> Outcome<f64>) -> Outcome<Timed> {
    let mut samples = Vec::new();
    let started = Instant::now();
    for i in 0..MOST {
        if i >= FEWEST && started.elapsed() >= BUDGET {
            break;
        }
        samples.push(once(i)?);
    }
    Ok(summary(&mut samples))
}

/// Types one more letter into the box's last paragraph, starting over after
/// the whole phrase, then lays the box out and paints its layer. What the
/// shape casts is kept from the letter before, as in an app.
fn typed(painter: &mut Painter, mut item: TextBox, scale: f64) -> Outcome<Timed> {
    let fonts = fonts();
    let mut out = Pixels::default();
    let base = item
        .paragraphs
        .last()
        .map(|p| p.runs[0].text.clone())
        .unwrap_or_default();
    let first = box_layer(1, &item, &fonts)?;
    painter.paint(&[first], scale, None, &mut out, &NoProgress)?;
    sampled(|i| {
        if let Some(last) = item.paragraphs.last_mut() {
            let letters = i % TYPED.len() + 1;
            last.runs[0].text = format!("{base} {}", &TYPED[..letters]);
        }
        let start = Instant::now();
        let set = layout(&item.paragraphs, &item.frame, &fonts)?;
        let layer = Layer::new(LayerId(1), box_steps(&item, &set, &fonts)?)?;
        painter.paint(&[layer], scale, None, &mut out, &NoProgress)?;
        Ok(milliseconds(start))
    })
}

/// The part of the slide, in layer units, that the screen shows of its middle
/// at `scale`.
fn on_screen(scale: f64) -> Rect {
    let width = (SCREEN.0 / scale).min(SLIDE.0);
    let height = (SCREEN.1 / scale).min(SLIDE.1);
    Rect {
        x: (SLIDE.0 - width) / 2.0,
        y: (SLIDE.1 - height) / 2.0,
        width,
        height,
    }
}

/// Sharpens a slide after a zoom: every layer painted anew at twice the scale,
/// whole or only what the screen shows.
fn zoomed(painter: &mut Painter, layers: &[Layer], scale: f64, part: bool) -> Outcome<Timed> {
    let mut out = Pixels::default();
    sampled(|i| {
        let scale = scale * ZOOM * (1.0 + i as f64 * STEP);
        let area = part.then(|| on_screen(scale));
        let start = Instant::now();
        paint_each(painter, layers, scale, area, &mut out)?;
        Ok(milliseconds(start))
    })
}

/// Ten of the forty objects change shape on every frame: five shapes that
/// move, grow and change colour, and five boxes whose text grows with them.
/// Each frame rebuilds those ten and paints them together, as one picture.
fn morph(painter: &mut Painter, scale: f64) -> Outcome<Timed> {
    let fonts = fonts();
    let boxes = many_boxes();
    let mut out = Pixels::default();
    let mut samples = Vec::with_capacity(MORPH_FRAMES);
    for f in 0..MORPH_FRAMES {
        let t = f as f64 / (MORPH_FRAMES - 1) as f64;
        let start = Instant::now();
        let mut layers = Vec::with_capacity(MORPHED);
        for (n, item) in boxes.iter().step_by(boxes.len() / MORPHED).enumerate() {
            let grown = 1.0 + 0.6 * t;
            let origin = (item.origin.0 + 60.0 * t, item.origin.1 + 20.0 * t);
            let (width, height) = (item.frame.width * grown, item.frame.height * grown);
            let steps = if n % 2 == 0 {
                let area = Rect {
                    x: origin.0,
                    y: origin.1,
                    width,
                    height,
                };
                let colour = Rgba::opaque((60.0 + 180.0 * t) as u8, 110, (220.0 - 160.0 * t) as u8);
                let shape = vec![filled(Path::ellipse(area), Paint::Solid(colour))];
                vec![grouped(shape, vec![shadow()])]
            } else {
                let text = item.paragraphs.first().map(|p| p.runs[0].text.as_str());
                let morphed = TextBox {
                    frame: frame(width, height),
                    origin,
                    paragraphs: vec![paragraph(text.unwrap_or_default(), 12.0 * grown, false)],
                    fill: item.fill,
                    effects: false,
                };
                let set = layout(&morphed.paragraphs, &morphed.frame, &fonts)?;
                box_steps(&morphed, &set, &fonts)?
            };
            layers.push(Layer::new(LayerId(n as u64), steps)?);
        }
        painter.paint(&layers, scale, None, &mut out, &NoProgress)?;
        samples.push(milliseconds(start));
    }
    Ok(summary(&mut samples))
}

/// The first painting of a slide with nothing of it kept: fonts read anew, a
/// photo decoded anew and, by the change of scale, no shadow to reuse.
fn first_paint(
    painter: &mut Painter,
    slide: Slide,
    image: &Arc<Bitmap>,
    scale: f64,
) -> Outcome<Timed> {
    let mut out = Pixels::default();
    sampled(|i| {
        let image = Arc::new(Bitmap::clone(image));
        let start = Instant::now();
        let fonts = fonts();
        let layers = slide_layers(slide, &image, &fonts)?;
        let scale = scale * (1.0 + i as f64 * STEP);
        paint_each(painter, &layers, scale, None, &mut out)?;
        Ok(milliseconds(start))
    })
}

/// What one row of the table measures.
#[derive(Clone, Copy)]
enum Measure {
    TypedSmall,
    Typed { effects: bool },
    Zoom { slide: Slide, part: bool },
    Morph,
    First(Slide),
}

impl Measure {
    fn all() -> Vec<Measure> {
        let mut all = vec![
            Measure::TypedSmall,
            Measure::Typed { effects: false },
            Measure::Typed { effects: true },
        ];
        for part in [true, false] {
            all.extend(SLIDES.map(|(slide, _)| Measure::Zoom { slide, part }));
        }
        all.push(Measure::Morph);
        all.extend(SLIDES.map(|(slide, _)| Measure::First(slide)));
        all
    }

    fn name(self) -> String {
        let named = |slide: Slide| SLIDES[slide as usize].1;
        match self {
            Measure::TypedSmall => "typed letter, small box".to_owned(),
            Measure::Typed { effects: false } => "typed letter, large box, plain".to_owned(),
            Measure::Typed { effects: true } => "typed letter, large box, effects".to_owned(),
            Measure::Zoom { slide, part: true } => format!("2x zoom, on screen, {}", named(slide)),
            Measure::Zoom { slide, part: false } => {
                format!("2x zoom, whole slide, {}", named(slide))
            }
            Measure::Morph => "Morph frame, 10 objects together".to_owned(),
            Measure::First(slide) => format!("first paint, {}", named(slide)),
        }
    }

    /// The design's target in milliseconds for this device.
    fn target(self) -> f64 {
        let (phone, desktop) = match self {
            Measure::TypedSmall | Measure::Typed { .. } => TYPED_TARGET,
            Measure::Zoom { .. } => ZOOM_TARGET,
            Measure::Morph => MORPH_TARGET,
            Measure::First(_) => FIRST_TARGET,
        };
        if PHONE {
            phone
        } else {
            desktop
        }
    }

    fn run(self, painter: &mut Painter, image: &Arc<Bitmap>, scale: f64) -> Outcome<Timed> {
        match self {
            Measure::TypedSmall => typed(painter, many_boxes().remove(17), scale),
            Measure::Typed { effects } => typed(painter, large_box(effects), scale),
            Measure::Zoom { slide, part } => {
                let fonts = fonts();
                let layers = slide_layers(slide, image, &fonts)?;
                zoomed(painter, &layers, scale, part)
            }
            Measure::Morph => morph(painter, scale),
            Measure::First(slide) => first_paint(painter, slide, image, scale),
        }
    }
}

/// Prints one table: a row for each measure, a column for each painter, the
/// painters taking turns at each row so that a warming device slows them
/// alike.
fn table(painters: &mut [(Over, Painter)], image: &Arc<Bitmap>, scale: f64) -> Outcome<()> {
    if painters.is_empty() {
        return Ok(());
    }
    print!("\n{:<44} {:>7}", "measure", "target");
    for (over, _) in painters.iter() {
        print!(" {:>21}", over.name());
    }
    println!();
    for (row, measure) in Measure::all().into_iter().enumerate() {
        let target = measure.target();
        let mut cells = vec![String::new(); painters.len()];
        // Who goes first changes from row to row.
        for turn in 0..painters.len() {
            let at = (row + turn) % painters.len();
            let (over, painter) = &mut painters[at];
            let timed = measure.run(painter, image, scale)?;
            let verdict = if timed.p95 <= target { "  " } else { " !" };
            cells[at] = if over.holds(painter) {
                format!("{:>8.1} ({:>7.1}){verdict}", timed.p95, timed.median)
            } else {
                format!("lost: {:?}", painter.backend())
            };
        }
        print!("{:<44} {target:>7.0}", measure.name());
        for cell in cells {
            print!(" {cell:>21}");
        }
        println!();
    }
    Ok(())
}

/// The painters of `overs` that work here, each told on a line.
fn painters(overs: &[Over]) -> Outcome<Vec<(Over, Painter)>> {
    let mut held = Vec::new();
    for &over in overs {
        let start = Instant::now();
        let painter = over.painter()?;
        let taken = milliseconds(start);
        if over.holds(&painter) {
            match painter.backend() {
                // The reason it gives is the folder that held it to the CPU.
                Backend::Cpu(_) => println!("{}: Skia on the CPU", over.name()),
                gpu => println!("{}: {gpu:?}, started in {taken:.1} ms", over.name()),
            }
            held.push((over, painter));
        } else {
            println!(
                "{}: not measured, the painter took {:?}",
                over.name(),
                painter.backend()
            );
        }
    }
    Ok(held)
}

fn main() -> Outcome<()> {
    let (width, height) = SCREEN;
    let scale = (width / SLIDE.0).min(height / SLIDE.1);
    let device = if PHONE { "phone" } else { "desktop" };
    println!("speed test, label {}", LABEL.trim());
    println!("{width}x{height} ({device} targets), {scale:.3} pixels to the point");
    println!("milliseconds: 95th percentile (median); ! is over the target");
    println!("not measured: the copy to the screen, photo decoding, file reading");
    for over in [Over::Vulkan, Over::OpenGlEs] {
        // A run that died while painting leaves a flag that would hold the next
        // one to the CPU.
        let _ = std::fs::remove_dir_all(over.folder()?);
    }
    let image = photo();
    table(
        &mut painters(&[Over::Vulkan, Over::OpenGlEs])?,
        &image,
        scale,
    )?;
    table(&mut painters(&[Over::Cpu])?, &image, scale)?;
    for over in [Over::Vulkan, Over::OpenGlEs] {
        // Nothing is left behind; a folder that was never made is not there.
        let _ = std::fs::remove_dir_all(over.folder()?);
    }
    println!("\ndone");
    Ok(())
}
