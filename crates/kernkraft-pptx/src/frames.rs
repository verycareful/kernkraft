// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! A moment of a slide's animations as pictures to place. Each animated shape
//! is one picture, or one for each part that moves on its own, drawn where the
//! shape rests and carried to where it stands by a transform.

use std::collections::{BTreeMap, BTreeSet};

use kernkraft_drawing::{composed, turn_of, turned, Frame as Box2d};
use kernkraft_scene::{BlendMode, Path, Rect, Step, Transform};

use crate::{
    AnimationTarget, Deck, Frame, Layer, LayerFrame, Origin, PptxError, SlideDrawing, SlideId,
    TargetPart, Tint,
};

/// One picture of a moment.
#[derive(Debug, Clone, PartialEq)]
pub struct PieceFrame {
    /// The part to draw with [`Deck::layer_part`], or none for the whole
    /// shape as the slide draws it.
    pub part: Option<TargetPart>,
    /// What of the slide the picture covers where it rests, in slide points
    /// before the shape is turned.
    pub bounds: Rect,
    pub visible: bool,
    pub opacity: f64,
    /// Carries the picture, drawn where it rests and not turned, to where it
    /// stands.
    pub transform: Transform,
    /// The areas of the picture that show, in its own coordinates, or all of
    /// it.
    pub clip: Option<Vec<Vec<(f64, f64)>>>,
    pub tints: Vec<Tint>,
    pub styles: BTreeMap<String, String>,
}

/// The pictures of one animated shape, back to front.
#[derive(Debug, Clone, PartialEq)]
pub struct ShapeFrame {
    pub shape: u32,
    /// The layer of the slide drawing that holds it.
    pub layer: u64,
    pub pieces: Vec<PieceFrame>,
}

/// A rotation by `degrees` clockwise about `(x, y)`.
fn rotation((x, y): (f64, f64), degrees: f64) -> Transform {
    let (sin, cos) = degrees.to_radians().sin_cos();
    Transform {
        xx: cos,
        xy: -sin,
        x0: x - cos * x + sin * y,
        yx: sin,
        yy: cos,
        y0: y - sin * x - cos * y,
    }
}

/// A scaling by `(sx, sy)` about `(x, y)`.
fn scaling((x, y): (f64, f64), (sx, sy): (f64, f64)) -> Transform {
    Transform {
        xx: sx,
        xy: 0.0,
        x0: x - sx * x,
        yx: 0.0,
        yy: sy,
        y0: y - sy * y,
    }
}

fn centre(r: Rect) -> (f64, f64) {
    (r.x + r.width / 2.0, r.y + r.height / 2.0)
}

/// What one animated target changes of its shape.
struct Change {
    shift: (f64, f64),
    scale: (f64, f64),
    rotation: f64,
}

/// What `frame` changes, against the shape resting in `rest`.
fn change(frame: &LayerFrame, rest: Rect, slide: (f64, f64)) -> Change {
    let middle = centre(rest);
    let ratio = |now: f64, was: f64| if was > 0.0 { now / was } else { 1.0 };
    Change {
        shift: (
            frame.centre.0 * slide.0 - middle.0,
            frame.centre.1 * slide.1 - middle.1,
        ),
        scale: (
            ratio(frame.size.0 * slide.0, rest.width),
            ratio(frame.size.1 * slide.1, rest.height),
        ),
        rotation: frame.rotation,
    }
}

/// The areas a filter shows of a box, in slide points.
fn areas(frame: &LayerFrame, of: Rect) -> Option<Vec<Vec<(f64, f64)>>> {
    frame.clip.as_ref().map(|clip| {
        clip.shown()
            .into_iter()
            .map(|polygon| {
                polygon
                    .into_iter()
                    .map(|(x, y)| (of.x + x * of.width, of.y + y * of.height))
                    .collect()
            })
            .collect()
    })
}

/// A picture of a shape resting at `layer`'s box, moved as its own target
/// `part` and the whole shape's `whole` say.
fn piece(
    layer: &Layer,
    part: Option<TargetPart>,
    bounds: Rect,
    whole: Option<&LayerFrame>,
    own: Option<&LayerFrame>,
    slide: (f64, f64),
) -> PieceFrame {
    let rest = layer.rect;
    let (whole_change, own_change) = (
        whole.map(|f| change(f, rest, slide)),
        own.map(|f| change(f, rest, slide)),
    );
    let mut transform = Transform::default();
    let mut shift = (0.0, 0.0);
    if let Some(c) = &own_change {
        // A part grows and turns about its own middle.
        let about = centre(bounds);
        transform = composed(&scaling(about, c.scale), &rotation(about, c.rotation));
        shift = c.shift;
    }
    if let Some(c) = &whole_change {
        let about = centre(rest);
        let moved = composed(&scaling(about, c.scale), &rotation(about, c.rotation));
        transform = composed(&transform, &moved);
        shift = (shift.0 + c.shift.0, shift.1 + c.shift.1);
    }
    let turn = turn_of(&Box2d {
        rect: rest,
        rotation: layer.rotation,
        flip_horizontal: layer.flip_horizontal,
        flip_vertical: layer.flip_vertical,
    });
    transform = composed(&transform, &turn);
    transform = composed(
        &transform,
        &Transform {
            x0: shift.0,
            y0: shift.1,
            ..Transform::default()
        },
    );
    let both = [whole, own].into_iter().flatten();
    PieceFrame {
        part,
        bounds,
        visible: both.clone().all(|f| f.visible),
        opacity: both.clone().map(|f| f.opacity).product(),
        transform,
        clip: own
            .and_then(|f| areas(f, bounds))
            .or_else(|| whole.and_then(|f| areas(f, rest))),
        tints: both.clone().flat_map(|f| f.tints.clone()).collect(),
        styles: both.flat_map(|f| f.styles.clone()).collect(),
    }
}

/// The path round each of the areas, carried by `transform`.
fn outline(areas: &[Vec<(f64, f64)>], transform: &Transform) -> Path {
    let mut path = Path::new();
    for polygon in areas {
        let mut points = polygon.iter().map(|&p| transform.apply(p));
        let Some(first) = points.next() else {
            continue;
        };
        path.move_to(first);
        for point in points {
            path.line_to(point);
        }
        path.close();
    }
    path
}

impl Deck {
    /// The pictures of each shape `frame` moves, shows or hides. A shape not
    /// listed is as the slide draws it.
    pub fn shape_frames(
        &mut self,
        id: SlideId,
        frame: &Frame,
    ) -> Result<Vec<ShapeFrame>, PptxError> {
        let drawing = self.layers(id)?;
        self.frames_of(id, &drawing, frame)
    }

    fn frames_of(
        &mut self,
        id: SlideId,
        drawing: &SlideDrawing,
        frame: &Frame,
    ) -> Result<Vec<ShapeFrame>, PptxError> {
        let slide = self.size();
        let shapes: BTreeSet<u32> = frame.layers.iter().map(|l| l.target.shape).collect();
        let mut found = Vec::new();
        for shape in shapes {
            let layer = drawing
                .layers
                .iter()
                .find(|l| l.origin == Origin::Slide && l.shape == shape);
            let Some(layer) = layer else {
                self.report(
                    id,
                    "an animation of a shape inside a group is not played".to_owned(),
                );
                continue;
            };
            let of = |part: TargetPart| {
                let target = AnimationTarget { shape, part };
                frame.layers.iter().find(|l| l.target == target)
            };
            let parts: Vec<TargetPart> = frame
                .layers
                .iter()
                .filter(|l| l.target.shape == shape)
                .map(|l| l.target.part)
                .collect();
            let whole = of(TargetPart::Shape);
            let cuts = self.animation_pieces(id, shape, &parts)?;
            let pieces = if cuts.is_empty() {
                vec![piece(layer, None, layer.scene.bounds, whole, None, slide)]
            } else {
                cuts.into_iter()
                    .map(|cut| {
                        let own = cut.follows.and_then(of);
                        piece(layer, Some(cut.draw), cut.bounds, whole, own, slide)
                    })
                    .collect()
            };
            found.push(ShapeFrame {
                shape,
                layer: layer.scene.id.0,
                pieces,
            });
        }
        Ok(found)
    }

    /// The steps of the whole slide at the moment `frame` describes, in slide
    /// points, over whatever the caller paints first. Colour changes under way
    /// are not applied.
    pub fn still(&mut self, id: SlideId, frame: &Frame) -> Result<Vec<Step>, PptxError> {
        let drawing = self.layers(id)?;
        let moved = self.frames_of(id, &drawing, frame)?;
        let mut steps = Vec::new();
        for layer in &drawing.layers {
            let found = moved.iter().find(|s| s.layer == layer.scene.id.0);
            let Some(found) = found else {
                let turn = turn_of(&Box2d {
                    rect: layer.rect,
                    rotation: layer.rotation,
                    flip_horizontal: layer.flip_horizontal,
                    flip_vertical: layer.flip_vertical,
                });
                steps.extend(turned(layer.scene.steps.clone(), &turn));
                continue;
            };
            for piece in &found.pieces {
                if !piece.visible || piece.opacity <= 0.0 {
                    continue;
                }
                let drawn = match piece.part {
                    None => layer.scene.clone(),
                    Some(part) => self.layer_part(id, found.shape, part)?,
                };
                steps.push(Step::Group {
                    steps: turned(drawn.steps, &piece.transform),
                    opacity: piece.opacity.min(1.0),
                    blend: BlendMode::Normal,
                    clip: piece
                        .clip
                        .as_ref()
                        .map(|areas| outline(areas, &piece.transform)),
                    effects: Vec::new(),
                });
            }
        }
        Ok(steps)
    }
}
