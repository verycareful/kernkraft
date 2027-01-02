// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Points, boxes and affine maps. The map and box types are the typesetter's,
//! so a text layout's `to_box` is used as it is.

pub use kernkraft_typeset::frame::Transform;
pub use kernkraft_typeset::line::Rect;

/// A point as `(x, y)`.
pub type Point = (f64, f64);

/// The map that applies `first`, then `next`.
pub(crate) fn then(first: &Transform, next: &Transform) -> Transform {
    Transform {
        xx: next.xx * first.xx + next.xy * first.yx,
        xy: next.xx * first.xy + next.xy * first.yy,
        x0: next.xx * first.x0 + next.xy * first.y0 + next.x0,
        yx: next.yx * first.xx + next.yy * first.yx,
        yy: next.yx * first.xy + next.yy * first.yy,
        y0: next.yx * first.x0 + next.yy * first.y0 + next.y0,
    }
}

/// The inverse of any map that does not flatten the plane.
/// [`Transform::undo`] is for turns and moves only.
pub(crate) fn inverse(map: &Transform) -> Option<Transform> {
    let determinant = map.xx * map.yy - map.xy * map.yx;
    if !determinant.is_normal() {
        return None;
    }
    let (xx, xy) = (map.yy / determinant, -map.xy / determinant);
    let (yx, yy) = (-map.yx / determinant, map.xx / determinant);
    Some(Transform {
        xx,
        xy,
        x0: -(xx * map.x0 + xy * map.y0),
        yx,
        yy,
        y0: -(yx * map.x0 + yy * map.y0),
    })
}

pub(crate) fn scaling(scale: f64) -> Transform {
    Transform {
        xx: scale,
        yy: scale,
        ..Transform::default()
    }
}

pub(crate) fn moving(x: f64, y: f64) -> Transform {
    Transform {
        x0: x,
        y0: y,
        ..Transform::default()
    }
}

/// The box that holds both, where either may be empty.
pub(crate) fn union(a: Option<Rect>, b: Option<Rect>) -> Option<Rect> {
    let (Some(a), Some(b)) = (a, b) else {
        return a.or(b);
    };
    let x = a.x.min(b.x);
    let y = a.y.min(b.y);
    Some(Rect {
        x,
        y,
        width: (a.x + a.width).max(b.x + b.width) - x,
        height: (a.y + a.height).max(b.y + b.height) - y,
    })
}

pub(crate) fn overlap(a: Rect, b: Rect) -> Option<Rect> {
    let x = a.x.max(b.x);
    let y = a.y.max(b.y);
    let width = (a.x + a.width).min(b.x + b.width) - x;
    let height = (a.y + a.height).min(b.y + b.height) - y;
    (width > 0.0 && height > 0.0).then_some(Rect {
        x,
        y,
        width,
        height,
    })
}

pub(crate) fn grown(r: Rect, by: f64) -> Rect {
    Rect {
        x: r.x - by,
        y: r.y - by,
        width: r.width + 2.0 * by,
        height: r.height + 2.0 * by,
    }
}

/// The box around `r` after `map`.
pub(crate) fn mapped(r: Rect, map: &Transform) -> Rect {
    let corners = [
        (r.x, r.y),
        (r.x + r.width, r.y),
        (r.x, r.y + r.height),
        (r.x + r.width, r.y + r.height),
    ]
    .map(|p| map.apply(p));
    let mut low = corners[0];
    let mut high = corners[0];
    for (x, y) in corners {
        low = (low.0.min(x), low.1.min(y));
        high = (high.0.max(x), high.1.max(y));
    }
    Rect {
        x: low.0,
        y: low.1,
        width: high.0 - low.0,
        height: high.1 - low.1,
    }
}
