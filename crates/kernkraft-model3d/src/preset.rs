// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! `a:camera` (ECMA-376 Part 1, 20.1.5.5) as this crate's rotation. The
//! standard says neither how `rot`'s angles turn nor what a preset holds, so
//! both were measured from PowerPoint's own PDF export: of squares with given
//! angles, and of one square for each preset (angles good to about half a
//! degree, fields of view to about a degree).

use crate::Rotation;

/// `a:rot`'s `lat`, `lon` and `rev`, in degrees: `lon` turns about the vertical
/// first, then `lat` about the horizontal, then `rev` in the plane.
pub fn camera_rotation(lat: f64, lon: f64, rev: f64) -> Rotation {
    Rotation::about_y(-lon.to_radians())
        .then(Rotation::about_x(-lat.to_radians()))
        .then(Rotation::about_z(-rev.to_radians()))
}

/// What a preset stands for, in degrees.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PresetView {
    pub lat: f64,
    pub lon: f64,
    pub rev: f64,
    /// The field of view of a perspective preset. `None` leaves it flat: the
    /// orthographic preset, and `perspectiveFront`, where a flat face shows
    /// no perspective to measure.
    pub fov: Option<f64>,
}

/// The `prstCamera` values measured so far. The isometric ones are not here:
/// a flat face looks the same from two of their possible views. Nor are the
/// oblique and legacy ones, which do not show on a flat face at all.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PresetCamera {
    OrthographicFront,
    PerspectiveFront,
    PerspectiveLeft,
    PerspectiveRight,
    PerspectiveBelow,
    PerspectiveAbove,
    PerspectiveRelaxedModerately,
    PerspectiveRelaxed,
    PerspectiveContrastingLeftFacing,
    PerspectiveContrastingRightFacing,
    PerspectiveHeroicExtremeLeftFacing,
    PerspectiveHeroicExtremeRightFacing,
    PerspectiveHeroicLeftFacing,
    PerspectiveHeroicRightFacing,
    PerspectiveAboveLeftFacing,
    PerspectiveAboveRightFacing,
}

impl PresetCamera {
    pub fn view(self) -> PresetView {
        let (lat, lon, rev, fov) = match self {
            Self::OrthographicFront => (0.0, 0.0, 0.0, None),
            Self::PerspectiveFront => (0.0, 0.0, 0.0, None),
            Self::PerspectiveLeft => (359.6, 20.2, 0.0, Some(45.0)),
            Self::PerspectiveRight => (359.6, 339.8, 0.0, Some(45.1)),
            Self::PerspectiveBelow => (19.5, 0.0, 0.0, Some(45.9)),
            Self::PerspectiveAbove => (339.6, 0.0, 0.0, Some(44.7)),
            Self::PerspectiveRelaxedModerately => (324.4, 0.0, 0.0, Some(44.1)),
            Self::PerspectiveRelaxed => (309.4, 0.0, 0.0, Some(44.9)),
            Self::PerspectiveContrastingLeftFacing => (9.9, 44.0, 356.4, Some(45.2)),
            Self::PerspectiveContrastingRightFacing => (9.9, 316.0, 3.5, Some(46.0)),
            Self::PerspectiveHeroicExtremeLeftFacing => (7.1, 34.5, 357.1, Some(80.5)),
            Self::PerspectiveHeroicExtremeRightFacing => (8.5, 326.0, 2.9, Some(68.0)),
            Self::PerspectiveHeroicLeftFacing => (350.9, 18.6, 2.5, Some(36.2)),
            Self::PerspectiveHeroicRightFacing => (349.0, 345.9, 357.2, Some(52.0)),
            Self::PerspectiveAboveLeftFacing => (38.9, 14.4, 341.1, Some(45.6)),
            Self::PerspectiveAboveRightFacing => (40.3, 345.5, 18.8, Some(44.3)),
        };
        PresetView { lat, lon, rev, fov }
    }
}
