// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Where a shape is, and what its fills and lines are worked out against.

use std::sync::Arc;

use kernkraft_scene::{Bitmap, Rect, Transform};

use crate::colour::Palette;
use crate::fill::Fill;

/// A shape's box in its layer, in points, and how the shape is turned there
/// (ECMA-376 Part 1, 20.1.7.6). The layer's picture is turned and mirrored as
/// a whole, so only what stays still under a turn needs to know it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Frame {
    pub rect: Rect,
    /// Degrees clockwise.
    pub rotation: f64,
    pub flip_horizontal: bool,
    pub flip_vertical: bool,
}

impl Frame {
    pub fn upright(rect: Rect) -> Frame {
        Frame {
            rect,
            rotation: 0.0,
            flip_horizontal: false,
            flip_vertical: false,
        }
    }

    /// Whether a fill that turns with the shape or not is turned against it.
    pub(crate) fn turned(&self, turns_with_shape: bool) -> bool {
        !turns_with_shape
            && (self.rotation.rem_euclid(360.0) != 0.0
                || self.flip_horizontal
                || self.flip_vertical)
    }

    /// The box a fill is laid over, and the map from there into the shape's
    /// space. A fill that does not turn with the shape covers the box around
    /// the turned shape, as it stands on the slide.
    pub(crate) fn laid(&self, turns_with_shape: bool) -> (Rect, Transform) {
        if !self.turned(turns_with_shape) {
            return (self.rect, Transform::default());
        }
        let r = self.rect;
        let (cx, cy) = (r.x + r.width / 2.0, r.y + r.height / 2.0);
        let (sin, cos) = self.rotation.to_radians().sin_cos();
        let width = (r.width * cos).abs() + (r.height * sin).abs();
        let height = (r.width * sin).abs() + (r.height * cos).abs();
        let around = Rect {
            x: cx - width / 2.0,
            y: cy - height / 2.0,
            width,
            height,
        };
        let mirror = |flip: bool| if flip { -1.0 } else { 1.0 };
        let (mx, my) = (mirror(self.flip_horizontal), mirror(self.flip_vertical));
        // The turn undone, then the mirroring, both about the centre.
        let (xx, xy, yx, yy) = (mx * cos, mx * sin, -my * sin, my * cos);
        let back = Transform {
            xx,
            xy,
            x0: cx - xx * cx - xy * cy,
            yx,
            yy,
            y0: cy - yx * cx - yy * cy,
        };
        (around, back)
    }
}

/// A decoded picture and the size it has on its own, in points.
#[derive(Debug, Clone)]
pub struct Picture {
    pub image: Arc<Bitmap>,
    pub width: f64,
    pub height: f64,
}

/// What a shape's fill and line are worked out against.
#[derive(Clone, Copy)]
pub struct Surroundings<'a> {
    pub palette: Palette<'a>,
    pub frame: Frame,
    /// The fill of the group the shape is in, with that group's colours and
    /// its box in the shape's layer.
    pub group: Option<(&'a Fill, Palette<'a>, Frame)>,
    /// The picture a relationship of the shape's part stands for.
    pub pictures: &'a dyn Fn(&str) -> Option<Picture>,
}

impl<'a> Surroundings<'a> {
    /// `fill`, or the group's in its place, with what it is worked out
    /// against.
    pub(crate) fn inherited<'f>(&self, fill: &'f Fill) -> (&'f Fill, Surroundings<'a>)
    where
        'a: 'f,
    {
        match (fill, self.group) {
            (Fill::Group, Some((group, palette, frame))) => (
                group,
                Surroundings {
                    palette,
                    frame,
                    group: None,
                    ..*self
                },
            ),
            _ => (fill, *self),
        }
    }
}
