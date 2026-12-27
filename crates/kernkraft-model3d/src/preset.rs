// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! `a:camera` (ECMA-376 Part 1, 20.1.5.5) as this crate's rotation. The
//! standard says neither how `rot`'s angles turn nor what a preset holds, so
//! both were measured from PowerPoint's own PDF export: of squares with given
//! angles, and of one square for each preset, flat or with depth (angles good
//! to about half a degree, fields of view to about a degree). The oblique
//! presets shift depth by 0.3, the legacy oblique ones by 0.5.

use crate::Rotation;

/// Times the tangent of half the field of view: how far the eye stands from a
/// shape, in points, whatever the shape's size (measured with squares of 0.7,
/// 1.4 and 2.8 inches).
const EYE_POINTS: f64 = 453.0;

/// The eye distance in points for a perspective camera's field of view.
pub fn eye_distance(fov: f64) -> f64 {
    EYE_POINTS / (fov.to_radians() / 2.0).tan()
}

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
    /// parallel presets, and `perspectiveFront`, where a flat face shows no
    /// perspective to measure.
    pub fov: Option<f64>,
    /// An oblique preset's shift on the canvas for each unit of depth; zero for
    /// the others.
    pub shift: [f64; 2],
}

/// The `prstCamera` values measured so far: all but the nine legacy perspective
/// ones.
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
    IsometricTopUp,
    IsometricTopDown,
    IsometricBottomUp,
    IsometricBottomDown,
    IsometricLeftUp,
    IsometricLeftDown,
    IsometricRightUp,
    IsometricRightDown,
    IsometricOffAxis1Left,
    IsometricOffAxis1Right,
    IsometricOffAxis1Top,
    IsometricOffAxis2Left,
    IsometricOffAxis2Right,
    IsometricOffAxis2Top,
    IsometricOffAxis3Left,
    IsometricOffAxis3Right,
    IsometricOffAxis3Bottom,
    IsometricOffAxis4Left,
    IsometricOffAxis4Right,
    IsometricOffAxis4Bottom,
    ObliqueTopLeft,
    ObliqueTop,
    ObliqueTopRight,
    ObliqueLeft,
    ObliqueRight,
    ObliqueBottomLeft,
    ObliqueBottom,
    ObliqueBottomRight,
    LegacyObliqueTopLeft,
    LegacyObliqueTop,
    LegacyObliqueTopRight,
    LegacyObliqueLeft,
    LegacyObliqueFront,
    LegacyObliqueRight,
    LegacyObliqueBottomLeft,
    LegacyObliqueBottom,
    LegacyObliqueBottomRight,
}

impl PresetCamera {
    /// Every preset measured, for finding one by name.
    pub const ALL: [Self; 53] = [
        Self::OrthographicFront,
        Self::PerspectiveFront,
        Self::PerspectiveLeft,
        Self::PerspectiveRight,
        Self::PerspectiveBelow,
        Self::PerspectiveAbove,
        Self::PerspectiveRelaxedModerately,
        Self::PerspectiveRelaxed,
        Self::PerspectiveContrastingLeftFacing,
        Self::PerspectiveContrastingRightFacing,
        Self::PerspectiveHeroicExtremeLeftFacing,
        Self::PerspectiveHeroicExtremeRightFacing,
        Self::PerspectiveHeroicLeftFacing,
        Self::PerspectiveHeroicRightFacing,
        Self::PerspectiveAboveLeftFacing,
        Self::PerspectiveAboveRightFacing,
        Self::IsometricTopUp,
        Self::IsometricTopDown,
        Self::IsometricBottomUp,
        Self::IsometricBottomDown,
        Self::IsometricLeftUp,
        Self::IsometricLeftDown,
        Self::IsometricRightUp,
        Self::IsometricRightDown,
        Self::IsometricOffAxis1Left,
        Self::IsometricOffAxis1Right,
        Self::IsometricOffAxis1Top,
        Self::IsometricOffAxis2Left,
        Self::IsometricOffAxis2Right,
        Self::IsometricOffAxis2Top,
        Self::IsometricOffAxis3Left,
        Self::IsometricOffAxis3Right,
        Self::IsometricOffAxis3Bottom,
        Self::IsometricOffAxis4Left,
        Self::IsometricOffAxis4Right,
        Self::IsometricOffAxis4Bottom,
        Self::ObliqueTopLeft,
        Self::ObliqueTop,
        Self::ObliqueTopRight,
        Self::ObliqueLeft,
        Self::ObliqueRight,
        Self::ObliqueBottomLeft,
        Self::ObliqueBottom,
        Self::ObliqueBottomRight,
        Self::LegacyObliqueTopLeft,
        Self::LegacyObliqueTop,
        Self::LegacyObliqueTopRight,
        Self::LegacyObliqueLeft,
        Self::LegacyObliqueFront,
        Self::LegacyObliqueRight,
        Self::LegacyObliqueBottomLeft,
        Self::LegacyObliqueBottom,
        Self::LegacyObliqueBottomRight,
    ];

    pub fn view(self) -> PresetView {
        let (lat, lon, rev, fov, shift) = match self {
            Self::OrthographicFront => (0.0, 0.0, 0.0, None, [0.0, 0.0]),
            Self::PerspectiveFront => (0.0, 0.0, 0.0, None, [0.0, 0.0]),
            Self::PerspectiveLeft => (359.6, 20.2, 0.0, Some(45.0), [0.0, 0.0]),
            Self::PerspectiveRight => (359.6, 339.8, 0.0, Some(45.1), [0.0, 0.0]),
            Self::PerspectiveBelow => (19.5, 0.0, 0.0, Some(45.9), [0.0, 0.0]),
            Self::PerspectiveAbove => (339.6, 0.0, 0.0, Some(44.7), [0.0, 0.0]),
            Self::PerspectiveRelaxedModerately => (324.4, 0.0, 0.0, Some(44.1), [0.0, 0.0]),
            Self::PerspectiveRelaxed => (309.4, 0.0, 0.0, Some(44.9), [0.0, 0.0]),
            Self::PerspectiveContrastingLeftFacing => (9.9, 44.0, 356.4, Some(45.2), [0.0, 0.0]),
            Self::PerspectiveContrastingRightFacing => (9.9, 316.0, 3.5, Some(46.0), [0.0, 0.0]),
            Self::PerspectiveHeroicExtremeLeftFacing => (7.1, 34.5, 357.1, Some(80.5), [0.0, 0.0]),
            Self::PerspectiveHeroicExtremeRightFacing => (8.5, 326.0, 2.9, Some(68.0), [0.0, 0.0]),
            Self::PerspectiveHeroicLeftFacing => (350.9, 18.6, 2.5, Some(36.2), [0.0, 0.0]),
            Self::PerspectiveHeroicRightFacing => (349.0, 345.9, 357.2, Some(52.0), [0.0, 0.0]),
            Self::PerspectiveAboveLeftFacing => (38.9, 14.4, 341.1, Some(45.6), [0.0, 0.0]),
            Self::PerspectiveAboveRightFacing => (40.3, 345.5, 18.8, Some(44.3), [0.0, 0.0]),
            Self::IsometricTopUp => (324.6, 314.7, 60.2, None, [0.0, 0.0]),
            Self::IsometricTopDown => (324.6, 45.4, 299.8, None, [0.0, 0.0]),
            Self::IsometricBottomUp => (35.4, 45.2, 60.2, None, [0.0, 0.0]),
            Self::IsometricBottomDown => (35.4, 314.6, 299.8, None, [0.0, 0.0]),
            Self::IsometricLeftUp => (325.1, 45.1, 0.0, None, [0.0, 0.0]),
            Self::IsometricLeftDown => (34.9, 45.1, 0.0, None, [0.0, 0.0]),
            Self::IsometricRightUp => (34.9, 314.9, 0.0, None, [0.0, 0.0]),
            Self::IsometricRightDown => (325.1, 314.9, 0.0, None, [0.0, 0.0]),
            Self::IsometricOffAxis1Left => (18.1, 63.9, 0.0, None, [0.0, 0.0]),
            Self::IsometricOffAxis1Right => (17.8, 333.7, 0.0, None, [0.0, 0.0]),
            Self::IsometricOffAxis1Top => (301.3, 306.5, 57.7, None, [0.0, 0.0]),
            Self::IsometricOffAxis2Left => (17.8, 26.3, 0.0, None, [0.0, 0.0]),
            Self::IsometricOffAxis2Right => (18.1, 296.2, 0.0, None, [0.0, 0.0]),
            Self::IsometricOffAxis2Top => (301.3, 53.5, 302.4, None, [0.0, 0.0]),
            Self::IsometricOffAxis3Left => (341.9, 63.8, 0.0, None, [0.0, 0.0]),
            Self::IsometricOffAxis3Right => (342.2, 333.7, 0.0, None, [0.0, 0.0]),
            Self::IsometricOffAxis3Bottom => (58.7, 306.5, 302.4, None, [0.0, 0.0]),
            Self::IsometricOffAxis4Left => (342.2, 26.3, 0.0, None, [0.0, 0.0]),
            Self::IsometricOffAxis4Right => (341.9, 296.1, 0.0, None, [0.0, 0.0]),
            Self::IsometricOffAxis4Bottom => (58.7, 53.5, 57.7, None, [0.0, 0.0]),
            Self::ObliqueTopLeft => (0.0, 0.0, 0.0, None, [-0.212, -0.212]),
            Self::ObliqueTop => (0.0, 0.0, 0.0, None, [0.0, -0.300]),
            Self::ObliqueTopRight => (0.0, 0.0, 0.0, None, [0.212, -0.212]),
            Self::ObliqueLeft => (0.0, 0.0, 0.0, None, [-0.300, 0.0]),
            Self::ObliqueRight => (0.0, 0.0, 0.0, None, [0.300, 0.0]),
            Self::ObliqueBottomLeft => (0.0, 0.0, 0.0, None, [-0.212, 0.212]),
            Self::ObliqueBottom => (0.0, 0.0, 0.0, None, [0.0, 0.300]),
            Self::ObliqueBottomRight => (0.0, 0.0, 0.0, None, [0.212, 0.212]),
            Self::LegacyObliqueTopLeft => (0.0, 0.0, 0.0, None, [-0.354, -0.354]),
            Self::LegacyObliqueTop => (0.0, 0.0, 0.0, None, [0.0, -0.500]),
            Self::LegacyObliqueTopRight => (0.0, 0.0, 0.0, None, [0.354, -0.354]),
            Self::LegacyObliqueLeft => (0.0, 0.0, 0.0, None, [-0.500, 0.0]),
            Self::LegacyObliqueFront => (0.0, 0.0, 0.0, None, [0.0, 0.0]),
            Self::LegacyObliqueRight => (0.0, 0.0, 0.0, None, [0.500, 0.0]),
            Self::LegacyObliqueBottomLeft => (0.0, 0.0, 0.0, None, [-0.354, 0.354]),
            Self::LegacyObliqueBottom => (0.0, 0.0, 0.0, None, [0.0, 0.500]),
            Self::LegacyObliqueBottomRight => (0.0, 0.0, 0.0, None, [0.354, 0.354]),
        };
        PresetView {
            lat,
            lon,
            rev,
            fov,
            shift,
        }
    }
}
