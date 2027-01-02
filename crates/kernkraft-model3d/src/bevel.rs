// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! The bevel profiles Office draws for `ST_BevelPresetType` (ECMA-376 Part 1,
//! 20.1.10.9), which the standard only names. The curves are those of
//! [MS-OI29500] 2.1.1316: each starts at (0, 0), the outer edge of the face;
//! x runs along the bevel's height and y inwards along its width.

use Segment::{Cubic, Line, Quadratic};

#[derive(Debug, Clone, Copy, PartialEq)]
enum Segment {
    Line([f64; 2]),
    Quadratic([f64; 2], [f64; 2]),
    Cubic([f64; 2], [f64; 2], [f64; 2]),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Bevel {
    Angle,
    ArtDeco,
    Circle,
    Convex,
    CoolSlant,
    Cross,
    Divot,
    HardEdge,
    RelaxedInset,
    Riblet,
    Slope,
    SoftRound,
}

impl Bevel {
    fn segments(self) -> &'static [Segment] {
        match self {
            Self::Angle => &[Line([1.0, 1.0])],
            Self::ArtDeco => &[
                Cubic([0.0, 0.184095], [0.149238, 0.333333], [0.333333, 0.333333]),
                Cubic([0.333333, 0.701523], [0.63181, 1.0], [1.0, 1.0]),
            ],
            Self::Circle => &[Cubic([0.0, 0.55627], [0.44373, 1.0], [1.0, 1.0])],
            Self::Convex => &[
                Cubic([0.0, 0.07082], [0.0297458, 0.1], [0.101416, 0.1]),
                Cubic([0.501416, 0.1], [0.9, 0.7], [0.901416, 0.899999]),
                Cubic([0.9, 0.97167], [0.93343, 1.0], [1.0, 1.0]),
            ],
            Self::CoolSlant => &[
                Cubic([0.0, 0.138122], [0.0, 0.2], [0.271356, 0.775535]),
                Cubic([0.377654, 1.0], [0.519455, 1.0], [0.583589, 1.0]),
            ],
            Self::Cross => &[
                Cubic([0.0, 0.05563], [0.04437, 0.1], [0.1, 0.1]),
                Line([0.4, 0.1]),
                Cubic([0.45563, 0.1], [0.5, 0.14437], [0.5, 0.2]),
                Line([0.5, 0.9]),
                Cubic([0.5, 0.95563], [0.54437, 1.0], [0.6, 1.0]),
            ],
            Self::Divot => &[
                Cubic([0.0, 0.236604], [0.119276, 0.607024], [0.263046, 0.760235]),
                Cubic(
                    [0.361098, 0.864726],
                    [0.457934, 0.909567],
                    [0.537806, 0.925082],
                ),
                Cubic(
                    [0.559245, 0.929246],
                    [0.567625, 0.89793],
                    [0.542066, 0.845567],
                ),
                Cubic(
                    [0.484073, 0.726757],
                    [0.477103, 0.393693],
                    [0.551651, 0.393693],
                ),
                Line([0.899894, 0.393693]),
                Cubic(
                    [0.99148, 0.393693],
                    [0.958466, 0.746659],
                    [0.907348, 0.779629],
                ),
                Line([0.879394, 0.797658]),
                Cubic(
                    [0.845545, 0.819489],
                    [0.848775, 0.954172],
                    [0.874334, 0.971627],
                ),
                Quadratic([0.915883, 1.0], [1.0, 1.0]),
            ],
            Self::HardEdge => &[
                Quadratic([0.0, 0.092437], [0.042353, 0.305322]),
                Line([0.170124, 0.947558]),
                Cubic([0.177203, 0.983142], [0.2, 1.0], [0.268235, 0.998599]),
                Line([0.614118, 0.998599]),
                Cubic(
                    [0.647059, 0.998599],
                    [0.656471, 0.987395],
                    [0.663529, 0.969188],
                ),
                Cubic([0.687006, 0.908633], [0.802353, 0.822129], [1.0, 0.822129]),
            ],
            Self::RelaxedInset => &[
                Cubic([0.0, 0.367], [0.124605, 0.82], [0.507899, 1.0]),
                Cubic([0.724115, 0.737], [0.790455, 0.64], [1.0, 0.64]),
            ],
            Self::Riblet => &[
                Cubic([0.0, 0.238519], [0.132047, 0.500741], [0.357567, 0.731852]),
                Cubic(
                    [0.513167, 0.891311],
                    [0.563798, 0.912593],
                    [0.735905, 0.912593],
                ),
                Line([0.873887, 0.912593]),
                Cubic([0.956973, 0.912593], [0.878338, 1.0], [1.0, 1.0]),
            ],
            Self::Slope => &[
                Quadratic([0.0, 0.125], [0.025, 0.25]),
                Line([0.125, 0.75]),
                Cubic([0.175, 1.0], [0.25, 1.0], [0.375, 1.0]),
                Line([0.5, 1.0]),
                Cubic([0.625, 1.0], [0.7, 1.0], [0.75, 0.75]),
                Line([0.875, 0.125]),
                Cubic([0.9, 0.01], [0.98, 0.01], [1.0, 0.01]),
            ],
            Self::SoftRound => &[
                Cubic([0.0, 0.4775], [0.0968736, 1.0], [0.156301, 1.0]),
                Cubic([0.264179, 1.0], [0.376919, 0.33333], [1.0, 0.33333]),
            ],
        }
    }

    /// The profile as points of [height, inset], each curve cut into `steps`
    /// chords. Height is stretched so that the profile's highest point fills
    /// the bevel's height; inset is left as drawn, so a profile that stops
    /// short of 1 does not reach as far into the shape.
    pub fn profile(self, steps: u32) -> Vec<[f64; 2]> {
        let steps = steps.max(1);
        let mut points = vec![[0.0, 0.0]];
        for &segment in self.segments() {
            let from = points.last().copied().unwrap_or_default();
            match segment {
                Line(to) => points.push(to),
                Quadratic(c, to) => curve(&mut points, &[from, c, to], steps),
                Cubic(c, d, to) => curve(&mut points, &[from, c, d, to], steps),
            }
        }
        let highest = points.iter().fold(0.0_f64, |high, p| high.max(p[0]));
        for point in &mut points {
            point[0] /= highest;
        }
        points
    }
}

/// Appends a Bezier curve's points after its first, by de Casteljau.
fn curve<const N: usize>(points: &mut Vec<[f64; 2]>, control: &[[f64; 2]; N], steps: u32) {
    for step in 1..=steps {
        let t = f64::from(step) / f64::from(steps);
        let mut work = *control;
        for left in (1..N).rev() {
            for i in 0..left {
                let (a, b) = (work[i], work[i + 1]);
                work[i] = [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t];
            }
        }
        points.push(work[0]);
    }
}
