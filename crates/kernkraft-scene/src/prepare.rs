// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Turns steps into what the painter fills: strokes and glyphs become plain
//! outlines in layer space, and everything learns the box it paints.

use std::cell::OnceCell;
use std::rc::Rc;
use std::sync::Arc;

use skia_safe::{Image, Path as SkiaPath, PathBuilder, PathFillType, Point as SkiaPoint};

use crate::brush::Picture;
use crate::error::SceneError;
use crate::geometry::{self, Point, Rect, Transform};
use crate::glyphs::Outlines;
use crate::key::Key;
use crate::paint::{Paint, Rgba};
use crate::path::{FillRule, Path, Segment};
use crate::reuse::EFFECT;
use crate::scene::{Adjust, Bitmap, BlendMode, Crop, Effect, Glyph, Step};
use crate::stroke::outlines;
use crate::walk::matrix;
use crate::Face;

pub(crate) enum Node {
    /// What any of the outlines covers, filled with one paint.
    Shape {
        outlines: Vec<SkiaPath>,
        paint: Paint,
        /// The picture of a repeated paint, made ready when first drawn.
        tile: OnceCell<Option<Image>>,
        bounds: Rect,
    },
    /// Letters in one opaque colour, each a kept outline and the map that
    /// places it in layer space. Drawn one by one, so that Skia finds again
    /// what it made of each the last time.
    Glyphs {
        glyphs: Vec<(SkiaPath, Transform)>,
        colour: Rgba,
        bounds: Rect,
    },
    Image {
        image: Arc<Bitmap>,
        placement: Transform,
        crop: Crop,
        adjust: Adjust,
        /// Made ready when first drawn, so that a large photo is converted
        /// once for each painting.
        picture: OnceCell<Rc<Option<Picture>>>,
        bounds: Rect,
    },
    Group {
        /// Only the effects behind the group are drawn.
        bare: bool,
        nodes: Vec<Node>,
        opacity: f64,
        blend: BlendMode,
        clip: Option<SkiaPath>,
        effects: Vec<Effect>,
        /// The box of what the effects are copies of.
        object: Rect,
        /// What a kept shadow or reflection of the group was made from, where
        /// the group has one.
        content: Option<Box<Key>>,
        bounds: Rect,
    },
}

impl Node {
    /// Leaves a group's own drawing out, keeping what it casts.
    pub fn leave_out(&mut self) {
        if let Node::Group { bare, .. } = self {
            *bare = true;
        }
    }

    pub fn bounds(&self) -> Rect {
        match self {
            Node::Shape { bounds, .. }
            | Node::Glyphs { bounds, .. }
            | Node::Image { bounds, .. }
            | Node::Group { bounds, .. } => *bounds,
        }
    }
}

/// The box that holds everything `steps` paint.
pub(crate) fn bounds(steps: &[Step]) -> Result<Rect, SceneError> {
    let nodes = prepare(steps, &mut Outlines::default())?;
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

/// The path for the rasteriser, or none if it holds nothing to fill.
pub(crate) fn skia(path: &Path, rule: FillRule) -> Option<SkiaPath> {
    let mut builder = PathBuilder::new_with_fill_type(match rule {
        FillRule::NonZero => PathFillType::Winding,
        FillRule::EvenOdd => PathFillType::EvenOdd,
    });
    let at = |p: Point| SkiaPoint::new(p.0 as f32, p.1 as f32);
    for segment in &path.segments {
        match *segment {
            Segment::MoveTo(p) => builder.move_to(at(p)),
            Segment::LineTo(p) => builder.line_to(at(p)),
            Segment::QuadTo(c, p) => builder.quad_to(at(c), at(p)),
            Segment::CubicTo(a, b, p) => builder.cubic_to(at(a), at(b), at(p)),
            Segment::Close => builder.close(),
        };
    }
    filled(builder.detach())
}

/// `path` if it has an area to fill and every point of it is a number.
pub(crate) fn filled(path: SkiaPath) -> Option<SkiaPath> {
    (path.count_verbs() > 1 && path.is_finite()).then_some(path)
}

fn box_of(path: &SkiaPath) -> Rect {
    let b = path.bounds();
    Rect {
        x: f64::from(b.left),
        y: f64::from(b.top),
        width: f64::from(b.width()),
        height: f64::from(b.height()),
    }
}

fn shape(outlines: Vec<SkiaPath>, paint: &Paint) -> Option<Node> {
    let bounds = outlines
        .iter()
        .fold(None, |all, o| geometry::union(all, Some(box_of(o))))?;
    Some(Node::Shape {
        outlines,
        paint: paint.clone(),
        tile: OnceCell::new(),
        bounds,
    })
}

pub(crate) fn prepare(
    steps: &[Step],
    outlines_kept: &mut Outlines,
) -> Result<Vec<Node>, SceneError> {
    let mut nodes = Vec::new();
    for step in steps {
        let node = match step {
            Step::Fill { path, paint, rule } => {
                if !path.is_finite() {
                    return Err(SceneError::BadGeometry);
                }
                skia(path, *rule).and_then(|path| shape(vec![path], paint))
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
                text: _,
                paint,
                transform,
            } => {
                finite_map(transform)?;
                letters(face, glyphs, paint, transform, outlines_kept)?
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
            } => group(
                steps,
                *opacity,
                *blend,
                clip.as_ref(),
                effects,
                outlines_kept,
            )?,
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
    outlines_kept: &mut Outlines,
) -> Result<Option<Node>, SceneError> {
    finite(&[opacity])?;
    let nodes = prepare(steps, outlines_kept)?;
    let content = content(steps, clip, effects);
    let Some(mut object) = union_of(&nodes) else {
        return Ok(None);
    };
    let clip = match clip {
        None => None,
        Some(path) if !path.is_finite() => return Err(SceneError::BadGeometry),
        Some(path) => {
            // A clip with no area leaves nothing.
            let Some(path) = skia(path, FillRule::NonZero) else {
                return Ok(None);
            };
            let Some(inside) = geometry::overlap(object, box_of(&path)) else {
                return Ok(None);
            };
            object = inside;
            Some(path)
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
        bare: false,
        object,
        content,
        bounds,
    }))
}

/// Names what a group's shadows and reflections are copies of: its steps, its
/// clip, and the blur and soft edge the copies carry. None where the group
/// casts nothing.
fn content(steps: &[Step], clip: Option<&Path>, effects: &[Effect]) -> Option<Box<Key>> {
    let casts = |effect: &Effect| {
        matches!(
            effect,
            Effect::OuterShadow { .. } | Effect::Reflection { .. }
        )
    };
    if !effects.iter().any(casts) {
        return None;
    }
    let mut key = Key::of(EFFECT);
    key.steps(steps);
    key.clip(clip);
    for effect in effects {
        if matches!(effect, Effect::Blur { .. } | Effect::SoftEdge { .. }) {
            key.effect(effect);
        }
    }
    Some(Box::new(key))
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

/// The map from a glyph's outline, one em high at zero, to the step's space.
pub(crate) fn placing(glyph: &Glyph) -> Transform {
    let sized = Transform {
        xx: glyph.size,
        yy: glyph.size,
        x0: glyph.x,
        y0: glyph.y,
        ..Transform::default()
    };
    match glyph.turn_about {
        None => sized,
        // A quarter anticlockwise about the point, `y` down.
        Some((x, y)) => geometry::then(
            &sized,
            &Transform {
                xx: 0.0,
                xy: 1.0,
                x0: x - y,
                yx: -1.0,
                yy: 0.0,
                y0: y + x,
            },
        ),
    }
}

/// The node of a run of glyphs. In one opaque colour they are kept apart. Any
/// other paint goes over their union at once, so that a see-through letter is
/// no darker where it meets the next.
fn letters(
    face: &Arc<Face>,
    glyphs: &[Glyph],
    paint: &Paint,
    transform: &Transform,
    outlines_kept: &mut Outlines,
) -> Result<Option<Node>, SceneError> {
    for glyph in glyphs {
        finite(&[glyph.x, glyph.y, glyph.size])?;
        if let Some((x, y)) = glyph.turn_about {
            finite(&[x, y])?;
        }
    }
    let mut placed = Vec::with_capacity(glyphs.len());
    let mut bounds = None;
    let kept = outlines_kept.of(face, glyphs)?;
    for (glyph, path) in glyphs.iter().zip(kept) {
        let Some(path) = path else { continue };
        let place = geometry::then(&placing(glyph), transform);
        let held = geometry::mapped(box_of(&path), &place);
        // A letter placed past the last number draws nothing.
        if [held.x, held.y, held.width, held.height]
            .iter()
            .all(|v| v.is_finite())
        {
            bounds = geometry::union(bounds, Some(held));
            placed.push((path, place));
        }
    }
    let Some(bounds) = bounds else {
        return Ok(None);
    };
    Ok(match *paint {
        Paint::Solid(colour) if colour.a == u8::MAX => Some(Node::Glyphs {
            glyphs: placed,
            colour,
            bounds,
        }),
        _ => {
            let mut union = PathBuilder::new_with_fill_type(PathFillType::Winding);
            for (path, place) in &placed {
                union.add_path_with_transform(path, &matrix(place), None);
            }
            filled(union.detach()).and_then(|union| shape(vec![union], paint))
        }
    })
}
