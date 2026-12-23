// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

use std::error::Error;
use std::sync::Arc;
use std::time::{Duration, Instant};
use std::io::Write as _;

use kernkraft_font::FontList;
use kernkraft_fs::NoProgress;
use kernkraft_scene::{
    Adjust, Bitmap, BlendMode, Cap, Compound, Crop, Dash, Effect, Fade, FillRule, Glyph,
    Join, Layer, LayerId, Paint, Path, Pixels, Rect, Rgba, Space, Step, Stops, Stroke, Transform,
};
use kernkraft_typeset::fonts::FontSet;
use kernkraft_typeset::frame::{Frame, Insets};
use kernkraft_typeset::line::TextLayout;
use kernkraft_typeset::paragraph::{layout, Caps, FontSpec, Paragraph, ParagraphStyle, Run};

type Outcome<T> = Result<T, Box<dyn Error>>;

/// The label of the build, so that a table cannot be taken for another's.
const LABEL: &str = include_str!("../../../VERSION");

/// A 16:9 slide in points (12192000 by 6858000 EMU, ECMA-376-1 19.2.1.36).
const SLIDE: (f64, f64) = (960.0, 540.0);
/// The design's targets in milliseconds, phone then desktop.
const TYPED_TARGET: (f64, f64) = (50.0, 30.0);
const ZOOM_TARGET: (f64, f64) = (300.0, 150.0);
const MORPH_TARGET: (f64, f64) = (1000.0 / 30.0, 1000.0 / 60.0);
const FIRST_TARGET: (f64, f64) = (2500.0, 1000.0);
const ZOOM: f64 = 2.0;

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

