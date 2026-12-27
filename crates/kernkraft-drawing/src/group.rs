// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Groups (ECMA-376 Part 1, 20.1.7.5): where a group's transform puts a
//! child, and drawing steps turned and mirrored into that place.

use kernkraft_opc::{NodeId, XmlDoc};
use kernkraft_scene::{Paint, Path, Rect, Segment, Step, Transform};

use crate::frame::Frame;
use crate::xml;
use crate::DrawingError;

/// A group's `xfrm`: its box, and the box its children are given in.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GroupTransform {
    pub frame: Frame,
    pub children: Rect,
}

impl GroupTransform {
    pub fn read(doc: &XmlDoc, node: NodeId) -> Result<GroupTransform, DrawingError> {
        let pair = |element, x, y| -> Result<(f64, f64), DrawingError> {
            let at = xml::required_child(doc, node, element)?;
            Ok((
                xml::needed(doc, at, x, xml::points)?,
                xml::needed(doc, at, y, xml::points)?,
            ))
        };
        let off = pair("off", "x", "y")?;
        let ext = pair("ext", "cx", "cy")?;
        let child_off = pair("chOff", "x", "y")?;
        let child_ext = pair("chExt", "cx", "cy")?;
        let flag = |name| {
            Ok::<_, DrawingError>(xml::optional(doc, node, name, xml::boolean)?.unwrap_or_default())
        };
        Ok(GroupTransform {
            frame: Frame {
                rect: Rect {
                    x: off.0,
                    y: off.1,
                    width: ext.0,
                    height: ext.1,
                },
                rotation: xml::optional(doc, node, "rot", xml::angle)?.unwrap_or_default(),
                flip_horizontal: flag("flipH")?,
                flip_vertical: flag("flipV")?,
            },
            children: Rect {
                x: child_off.0,
                y: child_off.1,
                width: child_ext.0,
                height: child_ext.1,
            },
        })
    }
}

/// Where a child of the group stands in the space the group's box is in.
/// PowerPoint stretches a child's box and not its outline: one turned nearer
/// to its side than to upright has the two scales exchanged.
pub fn carry(child: Frame, group: &GroupTransform) -> Frame {
    let (to, from) = (group.frame.rect, group.children);
    let share = |to: f64, from: f64| if from > 0.0 { to / from } else { 1.0 };
    let (sx, sy) = (share(to.width, from.width), share(to.height, from.height));
    let r = child.rect;
    let sideways = (45.0..135.0).contains(&child.rotation.rem_euclid(180.0));
    let (width, height) = if sideways {
        (r.width * sy, r.height * sx)
    } else {
        (r.width * sx, r.height * sy)
    };
    let mut centre = (
        to.x + (r.x + r.width / 2.0 - from.x) * sx,
        to.y + (r.y + r.height / 2.0 - from.y) * sy,
    );
    let middle = (to.x + to.width / 2.0, to.y + to.height / 2.0);
    let mut placed = child;
    if group.frame.flip_horizontal {
        centre.0 = 2.0 * middle.0 - centre.0;
        placed.flip_horizontal = !placed.flip_horizontal;
        placed.rotation = -placed.rotation;
    }
    if group.frame.flip_vertical {
        centre.1 = 2.0 * middle.1 - centre.1;
        placed.flip_vertical = !placed.flip_vertical;
        placed.rotation = -placed.rotation;
    }
    let (sin, cos) = group.frame.rotation.to_radians().sin_cos();
    let (dx, dy) = (centre.0 - middle.0, centre.1 - middle.1);
    centre = (
        middle.0 + cos * dx - sin * dy,
        middle.1 + sin * dx + cos * dy,
    );
    placed.rotation = (placed.rotation + group.frame.rotation).rem_euclid(360.0);
    placed.rect = Rect {
        x: centre.0 - width / 2.0,
        y: centre.1 - height / 2.0,
        width,
        height,
    };
    placed
}

/// The turn and mirroring of a shape about the centre of its box: mirrored
/// first, then turned.
pub fn turn_of(frame: &Frame) -> Transform {
    let r = frame.rect;
    let (cx, cy) = (r.x + r.width / 2.0, r.y + r.height / 2.0);
    let (sin, cos) = frame.rotation.to_radians().sin_cos();
    let mirror = |flip: bool| if flip { -1.0 } else { 1.0 };
    let (mx, my) = (mirror(frame.flip_horizontal), mirror(frame.flip_vertical));
    let (xx, xy, yx, yy) = (cos * mx, -sin * my, sin * mx, cos * my);
    Transform {
        xx,
        xy,
        x0: cx - xx * cx - xy * cy,
        yx,
        yy,
        y0: cy - yx * cx - yy * cy,
    }
}

/// The map that undoes a turn and mirroring.
pub(crate) fn undone(by: &Transform) -> Transform {
    // The linear part of a turn or a mirroring undoes as its transpose.
    Transform {
        xx: by.xx,
        xy: by.yx,
        x0: -(by.xx * by.x0 + by.yx * by.y0),
        yx: by.xy,
        yy: by.yy,
        y0: -(by.xy * by.x0 + by.yy * by.y0),
    }
}

/// `first`, then `then`.
pub fn composed(first: &Transform, then: &Transform) -> Transform {
    Transform {
        xx: then.xx * first.xx + then.xy * first.yx,
        xy: then.xx * first.xy + then.xy * first.yy,
        x0: then.xx * first.x0 + then.xy * first.y0 + then.x0,
        yx: then.yx * first.xx + then.yy * first.yx,
        yy: then.yx * first.xy + then.yy * first.yy,
        y0: then.yx * first.x0 + then.yy * first.y0 + then.y0,
    }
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

/// Whether a map takes boxes with level sides to boxes with level sides.
fn keeps_level(map: &Transform) -> bool {
    const LEVEL: f64 = 1e-9;
    (map.xy.abs() < LEVEL && map.yx.abs() < LEVEL) || (map.xx.abs() < LEVEL && map.yy.abs() < LEVEL)
}

fn mapped(r: Rect, map: &Transform) -> Rect {
    let a = map.apply((r.x, r.y));
    let b = map.apply((r.x + r.width, r.y + r.height));
    Rect {
        x: a.0.min(b.0),
        y: a.1.min(b.1),
        width: (a.0 - b.0).abs(),
        height: (a.1 - b.1).abs(),
    }
}

/// A paint moved with what it fills.
pub(crate) fn moved_paint(paint: Paint, map: &Transform) -> Paint {
    let centre = |r: Rect| (r.x + r.width / 2.0, r.y + r.height / 2.0);
    match paint {
        Paint::Linear { from, to, stops } => Paint::Linear {
            from: map.apply(from),
            to: map.apply(to),
            stops,
        },
        Paint::Radial {
            inner,
            outer,
            stops,
        } if keeps_level(map) => Paint::Radial {
            inner: mapped(inner, map),
            outer: mapped(outer, map),
            stops,
        },
        Paint::Rect {
            inner,
            outer,
            stops,
        } if keeps_level(map) => Paint::Rect {
            inner: mapped(inner, map),
            outer: mapped(outer, map),
            stops,
        },
        // A tilted ellipse or box is drawn as copies of its outline, which
        // shrink to the middle of where the gradient started.
        Paint::Radial {
            inner,
            outer,
            stops,
        } => Paint::PathGradient {
            outline: moved(&Path::ellipse(outer), map),
            centre: map.apply(centre(inner)),
            stops,
        },
        Paint::Rect {
            inner,
            outer,
            stops,
        } => Paint::PathGradient {
            outline: moved(&Path::rect(outer), map),
            centre: map.apply(centre(inner)),
            stops,
        },
        Paint::PathGradient {
            outline,
            centre,
            stops,
        } => Paint::PathGradient {
            outline: moved(&outline, map),
            centre: map.apply(centre),
            stops,
        },
        Paint::Tile {
            image,
            placement,
            mirror_x,
            mirror_y,
        } => Paint::Tile {
            image,
            placement: composed(&placement, map),
            mirror_x,
            mirror_y,
        },
        other @ (Paint::Solid(_) | Paint::Pattern { .. }) => other,
    }
}

/// The steps of a shape drawn upright, turned by `by`. Effects are applied
/// to the result and keep their own directions.
pub fn turned(steps: Vec<Step>, by: &Transform) -> Vec<Step> {
    steps
        .into_iter()
        .map(|step| match step {
            Step::Fill { path, paint, rule } => Step::Fill {
                path: moved(&path, by),
                paint: moved_paint(paint, by),
                rule,
            },
            Step::Stroke {
                path,
                paint,
                stroke,
            } => Step::Stroke {
                path: moved(&path, by),
                paint: moved_paint(paint, by),
                stroke,
            },
            Step::Glyphs {
                face,
                glyphs,
                text,
                paint,
                transform,
            } => Step::Glyphs {
                face,
                glyphs,
                text,
                paint: moved_paint(paint, by),
                transform: composed(&transform, by),
            },
            Step::Image {
                image,
                placement,
                crop,
                adjust,
            } => Step::Image {
                image,
                placement: composed(&placement, by),
                crop,
                adjust,
            },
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
                clip: clip.map(|path| moved(&path, by)),
                effects,
            },
        })
        .collect()
}
