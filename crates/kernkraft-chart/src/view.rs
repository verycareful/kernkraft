// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! The view of a three-dimensional chart whose axes are not at right angles
//! (`c:rAngAx` 0, ECMA-376 part 1 section 21.2.2.158): a box turned, then
//! tilted, and seen in perspective, framed in the plot as PowerPoint frames
//! it.

use kernkraft_model3d::{Rotation, Vec3};
use kernkraft_scene::Rect;

use crate::model::View;

/// How far inside the plot's top and bottom the box stands, as a share of the
/// plot's height, measured in PowerPoint's pictures.
const INSET: f64 = 0.014;
/// The heights, as shares of its width, between which a box that is given none
/// is fitted to its plot.
const HEIGHTS: (f64, f64) = (0.01, 10.0);
/// The widest angle of view drawn (`c:perspective`, half of it either side).
const WIDEST: f64 = 180.0;

/// Why a view that asks for perspective cannot be drawn that way.
pub(crate) fn refusal(view: &View) -> Option<&'static str> {
    if !(0.0..=90.0).contains(&view.rotate_x) || !(0.0..=90.0).contains(&view.rotate_y) {
        Some("a 3-D chart seen from behind or below")
    } else if view.perspective >= WIDEST {
        Some("a perspective this wide")
    } else {
        None
    }
}

/// Places the points of the box on the page. A point is given as shares of the
/// box: along its width, up its height and back from its front.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Lens {
    turn: Rotation,
    /// The box's height and depth as shares of its width.
    height: f64,
    depth: f64,
    /// The tangent of half the angle of view across the plot; 0 for a
    /// parallel view.
    half: f64,
    /// How far the eye is from the box's middle, and where beside it.
    distance: f64,
    eye: (f64, f64),
    centre: (f64, f64),
    scale: f64,
}

impl Lens {
    /// The view of a box `depth` as deep as it is wide in the plot `rect`.
    pub(crate) fn new(view: &View, rect: Rect, depth: f64) -> Self {
        let mut lens = Self {
            turn: Rotation::about_y(-view.rotate_y.to_radians())
                .then(Rotation::about_x(view.rotate_x.to_radians())),
            height: 1.0,
            depth,
            half: (view.perspective.max(0.0) / 2.0).to_radians().tan(),
            distance: 0.0,
            eye: (0.0, 0.0),
            centre: (rect.x + rect.width / 2.0, rect.y + rect.height / 2.0),
            scale: 1.0,
        };
        let room = rect.height * (1.0 - 2.0 * INSET);
        match view.height {
            Some(percent) => lens.height = (percent / 100.0).max(HEIGHTS.0),
            None => {
                // A taller box stands taller on the page.
                let (mut low, mut high) = HEIGHTS;
                for _ in 0..50 {
                    lens.height = (low + high) / 2.0;
                    lens.frame(rect);
                    if lens.tall() < room {
                        low = lens.height;
                    } else {
                        high = lens.height;
                    }
                }
                lens.height = low;
            }
        }
        lens.frame(rect);
        let tall = lens.tall();
        if tall > room {
            lens.scale *= room / tall;
        }
        lens
    }

    /// A point from the box's middle as the eye has it: across, up and
    /// towards the eye.
    fn turned(&self, along: f64, up: f64, back: f64) -> Vec3 {
        self.turn.apply(Vec3::new(
            along - 0.5,
            (up - 0.5) * self.height,
            (0.5 - back) * self.depth,
        ))
    }

    fn corners(&self) -> [Vec3; 8] {
        std::array::from_fn(|i| {
            let share = |bit: usize| if i & bit == 0 { 0.0 } else { 1.0 };
            self.turned(share(1), share(2), share(4))
        })
    }

    /// Sets the eye where the box fills the angle of view across, and in the
    /// middle of what it sees.
    fn frame(&mut self, rect: Rect) {
        let corners = self.corners();
        let most =
            |of: &dyn Fn(&Vec3) -> f64| corners.iter().map(of).fold(f64::NEG_INFINITY, f64::max);
        let half = self.half;
        if half > 0.0 {
            self.distance = most(&|p| p.x.abs() / half + p.z);
            let middle = |half: f64, of: &dyn Fn(&Vec3) -> f64| {
                (most(&|p| of(p) + half * p.z) - most(&|p| half * p.z - of(p))) / 2.0
            };
            self.eye = (
                middle(half, &|p| p.x),
                middle(half * rect.height / rect.width, &|p| p.y),
            );
            self.scale = rect.width / 2.0 / half;
        } else {
            self.eye = (0.0, 0.0);
            self.scale = rect.width / 2.0 / most(&|p| p.x.abs());
        }
    }

    fn page(&self, p: Vec3) -> (f64, f64) {
        let shrink = if self.half > 0.0 {
            self.scale / (self.distance - p.z)
        } else {
            self.scale
        };
        (
            self.centre.0 + shrink * (p.x - self.eye.0),
            self.centre.1 - shrink * (p.y - self.eye.1),
        )
    }

    /// How tall the box stands on the page.
    fn tall(&self) -> f64 {
        let ys = self.corners().map(|p| self.page(p).1);
        ys.into_iter().fold(f64::NEG_INFINITY, f64::max)
            - ys.into_iter().fold(f64::INFINITY, f64::min)
    }

    pub(crate) fn at(&self, along: f64, up: f64, back: f64) -> (f64, f64) {
        self.page(self.turned(along, up, back))
    }

    /// Larger for what stands nearer the eye.
    pub(crate) fn nearness(&self, along: f64, up: f64, back: f64) -> f64 {
        self.turned(along, up, back).z
    }
}
