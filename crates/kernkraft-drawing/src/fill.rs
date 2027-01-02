// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Fills (ECMA-376 Part 1, 20.1.8), read from their elements and turned into
//! paints for a shape in its own space.

use std::sync::Arc;

use kernkraft_opc::{NodeId, XmlDoc};
use kernkraft_scene::{
    Bitmap, BlendMode, Crop, FillRule, Paint, Path, Rect, Rgba, Segment, Space, Step, Stops,
    Transform,
};

use crate::colour::{Colour, LinearRgba, Palette};
use crate::frame::{Picture, Surroundings};
use crate::group::{moved_paint, turn_of, turned, undone};
use crate::pattern_table::PATTERNS;
use crate::picture::PictureEffects;
use crate::xml;
use crate::DrawingError;

/// The relationships namespace of `r:embed` and `r:link`, transitional and
/// strict.
const RELATIONSHIPS: [&str; 2] = [
    "http://schemas.openxmlformats.org/officeDocument/2006/relationships",
    "http://purl.oclc.org/ooxml/officeDocument/relationships",
];

/// The side of a pattern's square in points: PowerPoint's PDF export draws
/// eight of them in six points.
const PATTERN_CELL: f64 = 0.75;

/// The pieces a two colour blend is cut into. PowerPoint blends two stops
/// along a curve, which the painter follows with straight pieces.
const BLEND_PIECES: u32 = 32;

/// Shares of a box taken off its sides; negative shares add to it
/// (20.1.8.30).
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Insets {
    pub left: f64,
    pub top: f64,
    pub right: f64,
    pub bottom: f64,
}

impl Insets {
    fn read(doc: &XmlDoc, node: Option<NodeId>) -> Result<Insets, DrawingError> {
        let Some(node) = node else {
            return Ok(Insets::default());
        };
        let side =
            |name| xml::optional(doc, node, name, xml::percent).map(Option::unwrap_or_default);
        Ok(Insets {
            left: side("l")?,
            top: side("t")?,
            right: side("r")?,
            bottom: side("b")?,
        })
    }

    pub(crate) fn of(self, r: Rect) -> Rect {
        Rect {
            x: r.x + self.left * r.width,
            y: r.y + self.top * r.height,
            width: r.width * (1.0 - self.left - self.right),
            height: r.height * (1.0 - self.top - self.bottom),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct GradientStop {
    /// From 0 to 1 along the gradient.
    pub at: f64,
    pub colour: Colour,
}

/// Which way a gradient runs (20.1.8.41 and .46).
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Course {
    /// `angle` in degrees clockwise; a `scaled` angle follows the box's
    /// shape.
    Linear { angle: f64, scaled: bool },
    /// Out from `focus` in circles.
    Circle { focus: Insets },
    /// Out from `focus` in rectangles.
    Rectangle { focus: Insets },
    /// Out from `focus` in the shape's outline.
    Outline { focus: Insets },
}

#[derive(Debug, Clone, PartialEq)]
pub struct Gradient {
    pub stops: Vec<GradientStop>,
    pub course: Course,
    /// The box the gradient fills, as insets of the shape's.
    pub tile: Insets,
    pub turns_with_shape: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct PatternFill {
    rows: [u8; 8],
    pub foreground: Colour,
    pub background: Colour,
}

/// How a picture covers a shape (20.1.8.56 and .58).
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum PictureMode {
    Stretch {
        to: Insets,
    },
    /// Copies side by side: the first at the box's `align` corner, moved by
    /// `offset` points, each the picture's size times `scale`.
    Tile {
        offset: (f64, f64),
        scale: (f64, f64),
        /// Shares of the box, from 0 (left or top) to 1.
        align: (f64, f64),
        mirror_x: bool,
        mirror_y: bool,
    },
}

#[derive(Debug, Clone, PartialEq)]
pub struct PictureFill {
    /// The relationship of the picture's part, or of the outside file.
    pub relationship: String,
    pub source: Insets,
    pub mode: PictureMode,
    /// Dots to the inch that give the picture its size; `None` for its own.
    pub dpi: Option<f64>,
    pub turns_with_shape: bool,
    /// What is done to the picture's colours.
    pub effects: PictureEffects,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Fill {
    None,
    Solid(Colour),
    Gradient(Gradient),
    Pattern(PatternFill),
    Picture(PictureFill),
    /// Whatever fills the group the shape is in.
    Group,
}

impl Fill {
    /// The fill a fill element describes, or `None` for any other element.
    pub fn read(doc: &XmlDoc, node: NodeId) -> Result<Option<Fill>, DrawingError> {
        Ok(Some(match xml::local(doc, node) {
            "noFill" => Fill::None,
            "solidFill" => Fill::Solid(Colour::required_inside(doc, node)?),
            "gradFill" => Fill::Gradient(gradient(doc, node)?),
            "pattFill" => Fill::Pattern(pattern(doc, node)?),
            "blipFill" => match picture(doc, node)? {
                Some(picture) => Fill::Picture(picture),
                None => Fill::None,
            },
            "grpFill" => Fill::Group,
            _ => return Ok(None),
        }))
    }

    /// The first fill element inside `node`, such as a shape's properties.
    pub fn inside(doc: &XmlDoc, node: NodeId) -> Result<Option<Fill>, DrawingError> {
        for child in xml::elements(doc, node) {
            if let Some(fill) = Fill::read(doc, child)? {
                return Ok(Some(fill));
            }
        }
        Ok(None)
    }
}

fn gradient(doc: &XmlDoc, node: NodeId) -> Result<Gradient, DrawingError> {
    let list = xml::required_child(doc, node, "gsLst")?;
    let mut stops = Vec::new();
    for stop in xml::elements(doc, list) {
        stops.push(GradientStop {
            at: xml::needed(doc, stop, "pos", xml::percent)?.clamp(0.0, 1.0),
            colour: Colour::required_inside(doc, stop)?,
        });
    }
    if stops.is_empty() {
        return Err(xml::missing(doc, list, "gs"));
    }
    stops.sort_by(|a, b| a.at.total_cmp(&b.at));
    let course = if let Some(path) = xml::child(doc, node, "path") {
        let focus = Insets::read(doc, xml::child(doc, path, "fillToRect"))?;
        match xml::required(doc, path, "path")? {
            "circle" => Course::Circle { focus },
            "rect" => Course::Rectangle { focus },
            "shape" => Course::Outline { focus },
            other => return Err(xml::bad(doc, path, "path", other)),
        }
    } else {
        let lin = xml::child(doc, node, "lin");
        let of = |name, parse| -> Result<_, DrawingError> {
            lin.map_or(Ok(None), |lin| xml::optional(doc, lin, name, parse))
        };
        Course::Linear {
            angle: of("ang", xml::angle)?.unwrap_or_default(),
            scaled: lin
                .map_or(Ok(None), |lin| {
                    xml::optional(doc, lin, "scaled", xml::boolean)
                })?
                .unwrap_or_default(),
        }
    };
    Ok(Gradient {
        stops,
        course,
        tile: Insets::read(doc, xml::child(doc, node, "tileRect"))?,
        turns_with_shape: xml::optional(doc, node, "rotWithShape", xml::boolean)?.unwrap_or(true),
    })
}

fn pattern(doc: &XmlDoc, node: NodeId) -> Result<PatternFill, DrawingError> {
    let rows = xml::needed(doc, node, "prst", |name| {
        PATTERNS
            .binary_search_by_key(&name, |&(n, _)| n)
            .ok()
            .map(|i| PATTERNS[i].1)
    })?;
    let colour = |name, otherwise: [u8; 3]| -> Result<Colour, DrawingError> {
        match xml::child(doc, node, name) {
            Some(element) => Colour::required_inside(doc, element),
            None => Ok(Colour::srgb(otherwise)),
        }
    };
    Ok(PatternFill {
        rows,
        foreground: colour("fgClr", [0, 0, 0])?,
        background: colour("bgClr", [255, 255, 255])?,
    })
}

/// A `blipFill`, or `None` for one that names no picture.
fn picture(doc: &XmlDoc, node: NodeId) -> Result<Option<PictureFill>, DrawingError> {
    let Some(blip) = xml::child(doc, node, "blip") else {
        return Ok(None);
    };
    let related = |name| {
        RELATIONSHIPS
            .iter()
            .find_map(|ns| doc.attr(blip, Some(ns), name))
    };
    let Some(relationship) = related("embed").or_else(|| related("link")) else {
        return Ok(None);
    };
    let mode = match xml::child(doc, node, "tile") {
        Some(tile) => tiling(doc, tile)?,
        None => {
            let to = xml::child(doc, node, "stretch").and_then(|s| xml::child(doc, s, "fillRect"));
            PictureMode::Stretch {
                to: Insets::read(doc, to)?,
            }
        }
    };
    Ok(Some(PictureFill {
        relationship: relationship.to_owned(),
        source: Insets::read(doc, xml::child(doc, node, "srcRect"))?,
        mode,
        dpi: xml::optional(doc, node, "dpi", |t| t.parse::<u32>().ok())?
            .filter(|&d| d > 0)
            .map(f64::from),
        turns_with_shape: xml::optional(doc, node, "rotWithShape", xml::boolean)?.unwrap_or(true),
        effects: PictureEffects::read(doc, blip)?,
    }))
}

fn tiling(doc: &XmlDoc, node: NodeId) -> Result<PictureMode, DrawingError> {
    let length = |name| xml::optional(doc, node, name, xml::points).map(Option::unwrap_or_default);
    let share = |name| xml::optional(doc, node, name, xml::percent).map(|v| v.unwrap_or(1.0));
    let align = xml::optional(doc, node, "algn", |name| {
        Some(match name {
            "tl" => (0.0, 0.0),
            "t" => (0.5, 0.0),
            "tr" => (1.0, 0.0),
            "l" => (0.0, 0.5),
            "ctr" => (0.5, 0.5),
            "r" => (1.0, 0.5),
            "bl" => (0.0, 1.0),
            "b" => (0.5, 1.0),
            "br" => (1.0, 1.0),
            _ => return None,
        })
    })?;
    let (mirror_x, mirror_y) = xml::optional(doc, node, "flip", |name| {
        Some(match name {
            "none" => (false, false),
            "x" => (true, false),
            "y" => (false, true),
            "xy" => (true, true),
            _ => return None,
        })
    })?
    .unwrap_or_default();
    Ok(PictureMode::Tile {
        offset: (length("tx")?, length("ty")?),
        scale: (share("sx")?, share("sy")?),
        align: align.unwrap_or_default(),
        mirror_x,
        mirror_y,
    })
}

/// The step that fills `path`, or `None` where nothing shows.
pub fn fill_step(
    fill: &Fill,
    path: Path,
    rule: FillRule,
    around: &Surroundings<'_>,
) -> Result<Option<Step>, DrawingError> {
    let counter = still(fill, around);
    let (fill, around) = around.inherited(fill);
    if let Fill::Picture(picture) = fill {
        if let PictureMode::Stretch { to } = picture.mode {
            let step = stretched(picture, to, path, &around)?;
            return Ok(Some(match counter {
                Some(back) => counter_picture(step, &back),
                None => step,
            }));
        }
    }
    Ok(paint(fill, &path, &around)?.map(|paint| Step::Fill {
        paint: match counter {
            Some(back) => moved_paint(paint, &back),
            None => paint,
        },
        path,
        rule,
    }))
}

/// A group's fill stays still under a child that is turned or mirrored: the
/// map that the child's turn then undoes, where one is needed.
fn still(fill: &Fill, around: &Surroundings<'_>) -> Option<Transform> {
    (matches!(fill, Fill::Group) && around.group.is_some() && around.frame.turned(false))
        .then(|| undone(&turn_of(&around.frame)))
}

/// A stretched picture's place moved, and not the shape it is cut to.
fn counter_picture(step: Step, by: &Transform) -> Step {
    match step {
        Step::Group {
            steps,
            opacity,
            blend,
            clip,
            effects,
        } => Step::Group {
            steps: turned(steps, by),
            opacity,
            blend,
            clip,
            effects,
        },
        other => other,
    }
}

/// The paint of `fill` for the shape whose outline is `path`, or `None`
/// where nothing shows. `path` matters to a gradient that follows the
/// shape.
pub fn paint(
    fill: &Fill,
    path: &Path,
    around: &Surroundings<'_>,
) -> Result<Option<Paint>, DrawingError> {
    if let Some(back) = still(fill, around) {
        let (fill, around) = around.inherited(fill);
        return Ok(paint(fill, path, &around)?.map(|p| moved_paint(p, &back)));
    }
    let (fill, around) = around.inherited(fill);
    Ok(match fill {
        Fill::None | Fill::Group => None,
        Fill::Solid(colour) => Some(Paint::Solid(colour.resolve(&around.palette)?.to_rgba())),
        Fill::Gradient(gradient) => Some(shaded(gradient, path, &around)?),
        Fill::Pattern(pattern) => Some(Paint::Pattern {
            rows: pattern.rows,
            cell: PATTERN_CELL,
            foreground: pattern.foreground.resolve(&around.palette)?.to_rgba(),
            background: pattern.background.resolve(&around.palette)?.to_rgba(),
        }),
        Fill::Picture(fill) => tiled(fill, &around)?,
    })
}

/// PowerPoint blends between two stops along a Gaussian's sum, from two
/// deviations below its middle to two above, in linear light: its PDF export
/// samples that curve.
fn bell(t: f64) -> f64 {
    let above = |x: f64| 0.5 * (1.0 + erf(x / std::f64::consts::SQRT_2));
    (above(4.0 * t - 2.0) - above(-2.0)) / (above(2.0) - above(-2.0))
}

/// The error function, by Abramowitz and Stegun 7.1.26, within 1.5e-7.
fn erf(x: f64) -> f64 {
    const P: f64 = 0.327_591_1;
    const A: [f64; 5] = [
        0.254_829_592,
        -0.284_496_736,
        1.421_413_741,
        -1.453_152_027,
        1.061_405_429,
    ];
    let t = 1.0 / (1.0 + P * x.abs());
    let sum = A.iter().rev().fold(0.0, |sum, &a| (sum + a) * t);
    (1.0 - sum * (-x * x).exp()).copysign(x)
}

fn stops(gradient: &Gradient, palette: &Palette<'_>) -> Result<Stops, DrawingError> {
    let colours = gradient
        .stops
        .iter()
        .map(|s| Ok((s.at, s.colour.resolve(palette)?)))
        .collect::<Result<Vec<_>, DrawingError>>()?;
    // PowerPoint's export mixes three or more stops on their sRGB values.
    let [(from, first), (to, last)] = colours[..] else {
        return Ok(Stops {
            list: colours.iter().map(|&(at, c)| (at, c.to_rgba())).collect(),
            space: Space::Srgb,
        });
    };
    let list = (0..=BLEND_PIECES)
        .map(|piece| {
            let t = f64::from(piece) / f64::from(BLEND_PIECES);
            (from + (to - from) * t, mixed(first, last, bell(t)))
        })
        .collect();
    Ok(Stops {
        list,
        space: Space::Linear,
    })
}

fn mixed(a: LinearRgba, b: LinearRgba, share: f64) -> Rgba {
    let between = |a: f64, b: f64| a + (b - a) * share;
    LinearRgba {
        r: between(a.r, b.r),
        g: between(a.g, b.g),
        b: between(a.b, b.b),
        a: between(a.a, b.a),
    }
    .to_rgba()
}

/// The paint of a gradient. One that does not turn with its shape is laid
/// over the box around the turned shape and then brought back into the
/// shape's space.
fn shaded(
    gradient: &Gradient,
    path: &Path,
    around: &Surroundings<'_>,
) -> Result<Paint, DrawingError> {
    let stops = stops(gradient, &around.palette)?;
    let (frame, back) = around.frame.laid(gradient.turns_with_shape);
    let tile = gradient.tile.of(frame);
    let focus = |insets: Insets| insets.of(frame);
    let centre = |r: Rect| (r.x + r.width / 2.0, r.y + r.height / 2.0);
    Ok(match gradient.course {
        Course::Linear { angle, scaled } => {
            let (sin, cos) = angle.to_radians().sin_cos();
            // The bands of a scaled angle are those of the unit square,
            // stretched with the box.
            let (x, y) = if scaled {
                (tile.height * cos, tile.width * sin)
            } else {
                (cos, sin)
            };
            let length = x.hypot(y);
            let (x, y) = if length > 0.0 {
                (x / length, y / length)
            } else {
                (cos, sin)
            };
            let half = (tile.width * x.abs() + tile.height * y.abs()) / 2.0;
            let (cx, cy) = centre(tile);
            Paint::Linear {
                from: back.apply((cx - x * half, cy - y * half)),
                to: back.apply((cx + x * half, cy + y * half)),
                stops,
            }
        }
        Course::Circle { focus: insets } => {
            let square = |at: (f64, f64), width: f64, height: f64| Rect {
                x: at.0 - width / 2.0,
                y: at.1 - height / 2.0,
                width,
                height,
            };
            let inner = focus(insets);
            let across = tile.width.hypot(tile.height);
            Paint::Radial {
                inner: square(back.apply(centre(inner)), inner.width, inner.height),
                outer: square(back.apply(centre(tile)), across, across),
                stops,
            }
        }
        Course::Rectangle { focus: insets } => {
            if around.frame.turned(gradient.turns_with_shape) {
                Paint::PathGradient {
                    outline: moved(&Path::rect(tile), &back),
                    centre: back.apply(centre(focus(insets))),
                    stops,
                }
            } else {
                Paint::Rect {
                    inner: focus(insets),
                    outer: tile,
                    stops,
                }
            }
        }
        Course::Outline { focus: insets } => Paint::PathGradient {
            outline: path.clone(),
            centre: back.apply(centre(focus(insets))),
            stops,
        },
    })
}

fn moved(path: &Path, map: &Transform) -> Path {
    let segments = path
        .segments
        .iter()
        .map(|segment| match *segment {
            Segment::MoveTo(a) => Segment::MoveTo(map.apply(a)),
            Segment::LineTo(a) => Segment::LineTo(map.apply(a)),
            Segment::QuadTo(a, b) => Segment::QuadTo(map.apply(a), map.apply(b)),
            Segment::CubicTo(a, b, c) => Segment::CubicTo(map.apply(a), map.apply(b), map.apply(c)),
            Segment::Close => Segment::Close,
        })
        .collect();
    Path { segments }
}

fn fetched(fill: &PictureFill, around: &Surroundings<'_>) -> Result<Picture, DrawingError> {
    (around.pictures)(&fill.relationship)
        .ok_or_else(|| DrawingError::MissingPicture(fill.relationship.clone()))
}

/// The map from the unit square onto `r`, then `back`.
fn onto(r: Rect, back: &Transform) -> Transform {
    let origin = back.apply((r.x, r.y));
    let right = back.apply((r.x + r.width, r.y));
    let down = back.apply((r.x, r.y + r.height));
    Transform {
        xx: right.0 - origin.0,
        xy: down.0 - origin.0,
        x0: origin.0,
        yx: right.1 - origin.1,
        yy: down.1 - origin.1,
        y0: origin.1,
    }
}

fn stretched(
    fill: &PictureFill,
    to: Insets,
    path: Path,
    around: &Surroundings<'_>,
) -> Result<Step, DrawingError> {
    let picture = fetched(fill, around)?;
    let (frame, back) = around.frame.laid(fill.turns_with_shape);
    let image = Step::Image {
        image: fill.effects.recoloured(&picture.image, &around.palette)?,
        placement: onto(to.of(frame), &back),
        crop: Crop {
            left: fill.source.left,
            top: fill.source.top,
            right: fill.source.right,
            bottom: fill.source.bottom,
        },
        adjust: fill.effects.adjust(),
    };
    Ok(Step::Group {
        steps: vec![image],
        opacity: 1.0,
        blend: BlendMode::Normal,
        clip: Some(path),
        effects: Vec::new(),
    })
}

fn tiled(fill: &PictureFill, around: &Surroundings<'_>) -> Result<Option<Paint>, DrawingError> {
    let picture = fetched(fill, around)?;
    let (frame, back) = around.frame.laid(fill.turns_with_shape);
    let (offset, scale, align, mirror_x, mirror_y) = match fill.mode {
        // On a line or a glyph, one copy of a stretched picture covers the box.
        PictureMode::Stretch { to } => {
            return Ok(Some(Paint::Tile {
                image: fill.effects.baked(&picture.image, &around.palette)?,
                placement: onto(to.of(frame), &back),
                mirror_x: false,
                mirror_y: false,
            }))
        }
        PictureMode::Tile {
            offset,
            scale,
            align,
            mirror_x,
            mirror_y,
        } => (offset, scale, align, mirror_x, mirror_y),
    };
    let (width, height) = match fill.dpi {
        Some(dpi) => (
            f64::from(picture.image.width) * 72.0 / dpi,
            f64::from(picture.image.height) * 72.0 / dpi,
        ),
        None => (picture.width, picture.height),
    };
    let cut = fill.source;
    let width = width * (1.0 - cut.left - cut.right) * scale.0;
    let height = height * (1.0 - cut.top - cut.bottom) * scale.1;
    if width <= 0.0 || height <= 0.0 {
        return Ok(None);
    }
    let first = Rect {
        x: frame.x + (frame.width - width) * align.0 + offset.0,
        y: frame.y + (frame.height - height) * align.1 + offset.1,
        width,
        height,
    };
    Ok(Some(Paint::Tile {
        image: cropped(&fill.effects.baked(&picture.image, &around.palette)?, cut)?,
        placement: onto(first, &back),
        mirror_x,
        mirror_y,
    }))
}

/// The most pixels of a picture cut or padded for tiling, as many as the
/// painter draws in one layer.
const MOST_PIXELS: f64 = (1_u32 << 26) as f64;

/// The part of a picture inside `cut`; a negative share adds clear pixels.
fn cropped(image: &Arc<Bitmap>, cut: Insets) -> Result<Arc<Bitmap>, DrawingError> {
    if cut == Insets::default() {
        return Ok(Arc::clone(image));
    }
    let (width, height) = (f64::from(image.width), f64::from(image.height));
    let new_width = (width * (1.0 - cut.left - cut.right)).round().max(1.0);
    let new_height = (height * (1.0 - cut.top - cut.bottom)).round().max(1.0);
    if new_width * new_height > MOST_PIXELS {
        return Err(DrawingError::PictureTooLarge);
    }
    let (left, top) = ((cut.left * width).round(), (cut.top * height).round());
    // Both sizes are whole, positive and within the limit.
    let (columns, rows) = (new_width as u32, new_height as u32);
    let mut rgba = vec![0; columns as usize * rows as usize * 4];
    for y in 0..rows {
        let from_y = f64::from(y) + top;
        if from_y < 0.0 || from_y >= height {
            continue;
        }
        for x in 0..columns {
            let from_x = f64::from(x) + left;
            if from_x < 0.0 || from_x >= width {
                continue;
            }
            let from = (from_y as usize * image.width as usize + from_x as usize) * 4;
            let to = (y as usize * columns as usize + x as usize) * 4;
            if let Some(pixel) = image.rgba.get(from..from + 4) {
                rgba[to..to + 4].copy_from_slice(pixel);
            }
        }
    }
    Ok(Arc::new(Bitmap {
        width: columns,
        height: rows,
        rgba,
    }))
}
