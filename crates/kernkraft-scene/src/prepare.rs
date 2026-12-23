// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Turns steps into what the painter fills: strokes and glyphs become plain
//! outlines in layer space, and everything learns the box it paints.

use std::cell::OnceCell;
use std::sync::Arc;

use kernkraft_font::{Program, Segment as GlyphSegment};
use tiny_skia::{FillRule as SkiaRule, Path as SkiaPath, PathBuilder};

use crate::error::SceneError;
use crate::geometry::{self, Point, Rect, Transform};
use crate::paint::Paint;
use crate::path::{FillRule, Path, Segment};
use crate::sample::Picture;
use crate::scene::{Adjust, Bitmap, BlendMode, Crop, Effect, Glyph, Step};
use crate::stroke::outlines;
use crate::Face;

pub(crate) struct Outlined {
    pub path: SkiaPath,
    pub rule: SkiaRule,
}

pub(crate) enum Node {
    /// What any of the outlines covers, filled with one paint.
    Shape {
        outlines: Vec<Outlined>,
        paint: Paint,
        /// The picture of a tiled paint, made ready by the first tile that
        /// needs it.
        tile: OnceCell<Option<Picture>>,
        bounds: Rect,
    },
    Image {
        image: Arc<Bitmap>,
        placement: Transform,
        crop: Crop,
        adjust: Adjust,
        /// Made ready by the first tile that needs it, so that a large photo
        /// is converted once for each painting.
        picture: OnceCell<Option<Picture>>,
        bounds: Rect,
    },
    Group {
        nodes: Vec<Node>,
        opacity: f64,
        blend: BlendMode,
        clip: Option<Outlined>,
        effects: Vec<Effect>,
        bounds: Rect,
    },
}

impl Node {
    pub fn bounds(&self) -> Rect {
        match self {
            Node::Shape { bounds, .. }
            | Node::Image { bounds, .. }
            | Node::Group { bounds, .. } => *bounds,
        }
    }
}

/// The box that holds everything `steps` paint.
pub(crate) fn bounds(steps: &[Step]) -> Result<Rect, SceneError> {
    let nodes = prepare(steps)?;
    Ok(union_of(&nodes).unwrap_or(Rect {
        x: 0.0,
        y: 0.0,
        width: 0.0,
        height: 0.0,
    }))
}

fn union_of(nodes: &[Node]) -> Option<Rect> {
    nodes
        .iter()
        .fold(None, |all, node| geometry::union(all, Some(node.bounds())))
}

fn finite(values: &[f64]) -> Result<(), SceneError> {
    if values.iter().all(|v| v.is_finite()) {
        Ok(())
    } else {
        Err(SceneError::BadGeometry)
    }
}

fn finite_map(t: &Transform) -> Result<(), SceneError> {
    finite(&[t.xx, t.xy, t.x0, t.yx, t.yy, t.y0])
}

/// The path for the rasteriser, or none if it holds nothing.
pub(crate) fn skia(path: &Path) -> Option<SkiaPath> {
    let mut builder = PathBuilder::new();
    let at = |p: Point| (p.0 as f32, p.1 as f32);
    for segment in &path.segments {
        match *segment {
            Segment::MoveTo(p) => builder.move_to(at(p).0, at(p).1),
            Segment::LineTo(p) => builder.line_to(at(p).0, at(p).1),
            Segment::QuadTo(c, p) => builder.quad_to(at(c).0, at(c).1, at(p).0, at(p).1),
            Segment::CubicTo(a, b, p) => {
                builder.cubic_to(at(a).0, at(a).1, at(b).0, at(b).1, at(p).0, at(p).1);
            }
            Segment::Close => builder.close(),
        }
    }
    builder.finish()
}

fn box_of(path: &SkiaPath) -> Rect {
    let b = path.bounds();
    Rect {
        x: f64::from(b.left()),
        y: f64::from(b.top()),
        width: f64::from(b.width()),
        height: f64::from(b.height()),
    }
}

fn shape(outlines: Vec<Outlined>, paint: &Paint) -> Option<Node> {
    let bounds = outlines
        .iter()
        .fold(None, |all, o| geometry::union(all, Some(box_of(&o.path))))?;
    Some(Node::Shape {
        outlines,
        paint: paint.clone(),
        tile: OnceCell::new(),
        bounds,
    })
}

fn rule_of(rule: FillRule) -> SkiaRule {
    match rule {
        FillRule::NonZero => SkiaRule::Winding,
        FillRule::EvenOdd => SkiaRule::EvenOdd,
    }
}

pub(crate) fn prepare(steps: &[Step]) -> Result<Vec<Node>, SceneError> {
    let mut nodes = Vec::new();
    for step in steps {
        let node = match step {
            Step::Fill { path, paint, rule } => {
                if !path.is_finite() {
                    return Err(SceneError::BadGeometry);
                }
                skia(path).and_then(|path| {
                    let rule = rule_of(*rule);
                    shape(vec![Outlined { path, rule }], paint)
                })
            }
            Step::Stroke {
                path,
                paint,
                stroke,
            } => {
                if !path.is_finite() {
                    return Err(SceneError::BadGeometry);
                }
                finite(&[stroke.width])?;
                shape(outlines(path, stroke), paint)
            }
            Step::Glyphs {
                face,
                glyphs,
                paint,
                transform,
            } => {
                finite_map(transform)?;
                glyph_outlines(face, glyphs, transform)?.and_then(|path| {
                    let rule = SkiaRule::Winding;
                    shape(vec![Outlined { path, rule }], paint)
                })
            }
            Step::Image {
                image,
                placement,
                crop,
                adjust,
            } => {
                finite_map(placement)?;
                finite(&[crop.left, crop.top, crop.right, crop.bottom])?;
                let unit = Rect {
                    x: 0.0,
                    y: 0.0,
                    width: 1.0,
                    height: 1.0,
                };
                let held =
                    image.rgba.len() as u64 == u64::from(image.width) * u64::from(image.height) * 4;
                if !held {
                    return Err(SceneError::BadGeometry);
                }
                (image.width > 0 && image.height > 0).then(|| Node::Image {
                    image: image.clone(),
                    placement: *placement,
                    crop: *crop,
                    adjust: *adjust,
                    picture: OnceCell::new(),
                    bounds: geometry::mapped(unit, placement),
                })
            }
            Step::Group {
                steps,
                opacity,
                blend,
                clip,
                effects,
            } => group(steps, *opacity, *blend, clip.as_ref(), effects)?,
        };
        nodes.extend(node);
    }
    Ok(nodes)
}

fn group(
    steps: &[Step],
    opacity: f64,
    blend: BlendMode,
    clip: Option<&Path>,
    effects: &[Effect],
) -> Result<Option<Node>, SceneError> {
    finite(&[opacity])?;
    let nodes = prepare(steps)?;
    let Some(mut object) = union_of(&nodes) else {
        return Ok(None);
    };
    let clip = match clip {
        None => None,
        Some(path) if !path.is_finite() => return Err(SceneError::BadGeometry),
        Some(path) => {
            // A clip with no area leaves nothing.
            let Some(path) = skia(path) else {
                return Ok(None);
            };
            let Some(inside) = geometry::overlap(object, box_of(&path)) else {
                return Ok(None);
            };
            object = inside;
            Some(Outlined {
                path,
                rule: SkiaRule::Winding,
            })
        }
    };
    for effect in effects {
        check(effect)?;
        if let Effect::Blur { radius } = *effect {
            object = geometry::grown(object, radius.max(0.0));
        }
    }
    let bounds = effects.iter().fold(object, |all, effect| {
        let cast = match *effect {
            Effect::OuterShadow {
                blur,
                distance,
                direction,
                transform,
                ..
            }
            | Effect::Reflection {
                blur,
                distance,
                direction,
                transform,
                ..
            } => {
                let map = cast_map(&transform, distance, direction);
                Some(geometry::grown(
                    geometry::mapped(object, &map),
                    blur.max(0.0),
                ))
            }
            Effect::Glow { radius, .. } => Some(geometry::grown(object, radius.max(0.0))),
            _ => None,
        };
        geometry::union(Some(all), cast).unwrap_or(all)
    });
    Ok(Some(Node::Group {
        nodes,
        opacity: opacity.clamp(0.0, 1.0),
        blend,
        clip,
        effects: effects.to_vec(),
        bounds,
    }))
}

/// The map of a shadow or reflection: `transform`, then the move.
pub(crate) fn cast_map(transform: &Transform, distance: f64, direction: f64) -> Transform {
    let (sin, cos) = direction.to_radians().sin_cos();
    geometry::then(transform, &geometry::moving(distance * cos, distance * sin))
}

fn check(effect: &Effect) -> Result<(), SceneError> {
    match *effect {
        Effect::OuterShadow {
            blur,
            distance,
            direction,
            transform,
            ..
        } => {
            finite_map(&transform)?;
            finite(&[blur, distance, direction])
        }
        Effect::InnerShadow {
            blur,
            distance,
            direction,
            ..
        } => finite(&[blur, distance, direction]),
        Effect::Reflection {
            blur,
            distance,
            direction,
            transform,
            fade,
        } => {
            finite_map(&transform)?;
            finite(&[blur, distance, direction, fade.from.0, fade.from.1])?;
            finite(&[fade.to.0, fade.to.1, fade.start, fade.end])?;
            finite(&[fade.start_alpha, fade.end_alpha])
        }
        Effect::Glow { radius, .. } | Effect::SoftEdge { radius } | Effect::Blur { radius } => {
            finite(&[radius])
        }
    }
}

/// The outlines of all the glyphs as one path in layer space.
fn glyph_outlines(
    face: &Face,
    glyphs: &[Glyph],
    transform: &Transform,
) -> Result<Option<SkiaPath>, SceneError> {
    let (data, index) = face.program();
    let program = Program::parse(data, index)?.with_variations(face.variations())?;
    let [a, b, c, d, e, f] = program.font_matrix().map(f64::from);
    let mut path = Path::new();
    for glyph in glyphs {
        finite(&[glyph.x, glyph.y, glyph.size])?;
        let place = |p: kernkraft_font::Point| {
            let (u, v) = (f64::from(p.x), f64::from(p.y));
            let em = (a * u + c * v + e, b * u + d * v + f);
            let mut at = (glyph.x + glyph.size * em.0, glyph.y - glyph.size * em.1);
            if let Some((x, y)) = glyph.turn_about {
                at = (x + (at.1 - y), y - (at.0 - x));
            }
            transform.apply(at)
        };
        for segment in program.outline(glyph.id)?.segments {
            match segment {
                GlyphSegment::MoveTo(p) => path.move_to(place(p)),
                GlyphSegment::LineTo(p) => path.line_to(place(p)),
                GlyphSegment::QuadTo(c, p) => path.quad_to(place(c), place(p)),
                GlyphSegment::CubicTo(g, h, p) => path.cubic_to(place(g), place(h), place(p)),
                GlyphSegment::Close => path.close(),
            }
        }
    }
    Ok(skia(&path))
}
