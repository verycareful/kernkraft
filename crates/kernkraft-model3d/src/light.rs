// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! The lights of each `ST_LightRigType` (ECMA-376 Part 1, 20.1.10.30), which
//! the standard only names: the values of [MS-OI29500] 2.1.1274. The legacy
//! rigs are described elsewhere there and are not included.

use crate::Vec3;

/// One distant light, its values as published.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RigLight {
    pub colour: [f64; 3],
    /// In the table's own axes; `towards` turns it into model space.
    pub direction: [f64; 3],
    pub scale: f64,
    pub offset: f64,
    pub specular: bool,
    pub diffuse: bool,
}

impl RigLight {
    /// Towards the light in model space. [MS-OI29500] 2.1.1274 gives a matrix
    /// without saying how its result lies against the shape; the axes and signs
    /// here were measured from PowerPoint's export of every rig.
    pub fn towards(&self) -> Vec3 {
        let [x, y, z] = self.direction;
        Vec3::new(y, x, -z).normalised()
    }
}

const fn light(
    colour: [f64; 3],
    direction: [f64; 3],
    scale: f64,
    offset: f64,
    specular: bool,
    diffuse: bool,
) -> RigLight {
    RigLight {
        colour,
        direction,
        scale,
        offset,
        specular,
        diffuse,
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rig {
    pub ambient: [f64; 3],
    pub lights: &'static [RigLight],
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LightRig {
    ThreePoint,
    Balanced,
    Soft,
    Harsh,
    Flood,
    Contrasting,
    Morning,
    Sunrise,
    Sunset,
    Chilly,
    Freezing,
    Flat,
    TwoPoint,
    Glow,
    BrightRoom,
}

impl LightRig {
    pub fn rig(self) -> Rig {
        match self {
            Self::ThreePoint => Rig {
                ambient: [0.0, 0.0, 0.0],
                lights: const {
                    &[
                        light(
                            [1.141, 1.141, 1.141],
                            [-0.6515, -0.2693, -0.7093],
                            1.0,
                            0.0,
                            true,
                            true,
                        ),
                        light(
                            [0.5, 0.5, 0.5],
                            [0.8482, 0.2469, -0.4686],
                            1.0,
                            0.0,
                            true,
                            true,
                        ),
                        light(
                            [1.0, 1.0, 1.0],
                            [0.5634, -0.2812, 0.7769],
                            1.0,
                            0.0,
                            true,
                            true,
                        ),
                    ]
                },
            },
            Self::Balanced => Rig {
                ambient: [0.13, 0.13, 0.13],
                lights: const {
                    &[
                        light(
                            [1.05, 1.05, 1.05],
                            [0.5263, -0.4092, -0.7453],
                            1.0,
                            0.0,
                            true,
                            true,
                        ),
                        light(
                            [1.0, 1.0, 1.0],
                            [-0.9386, 0.3426, -0.041],
                            1.0,
                            0.0,
                            true,
                            true,
                        ),
                        light(
                            [0.5, 0.5, 0.5],
                            [0.0934, 0.763, 0.6396],
                            1.0,
                            0.0,
                            true,
                            true,
                        ),
                    ]
                },
            },
            Self::Soft => Rig {
                ambient: [0.3, 0.3, 0.3],
                lights: const {
                    &[light(
                        [0.8, 0.8, 0.8],
                        [-0.6897, 0.2484, -0.6802],
                        0.5,
                        0.5,
                        true,
                        true,
                    )]
                },
            },
            Self::Harsh => Rig {
                ambient: [0.28, 0.28, 0.28],
                lights: const {
                    &[
                        light(
                            [0.88, 0.88, 0.88],
                            [0.6689, -0.6755, -0.3104],
                            1.0,
                            0.0,
                            true,
                            true,
                        ),
                        light(
                            [0.88, 0.88, 0.88],
                            [-0.592, -0.7371, -0.326],
                            1.0,
                            0.0,
                            true,
                            true,
                        ),
                    ]
                },
            },
            Self::Flood => Rig {
                ambient: [0.13, 0.13, 0.13],
                lights: const {
                    &[
                        light(
                            [1.1, 1.1, 1.1],
                            [0.5685, -0.7651, -0.3022],
                            1.0,
                            0.0,
                            true,
                            true,
                        ),
                        light(
                            [1.1, 1.1, 1.1],
                            [-0.2366, -0.9595, -0.1531],
                            1.0,
                            0.0,
                            true,
                            true,
                        ),
                        light(
                            [0.55, 0.55, 0.55],
                            [-0.8982, 0.1386, -0.4171],
                            1.0,
                            0.0,
                            true,
                            true,
                        ),
                    ]
                },
            },
            Self::Contrasting => Rig {
                ambient: [1.0, 1.0, 1.0],
                lights: const {
                    &[
                        light([1.0, 1.0, 1.0], [0.0, -1.0, 0.0], 1.0, 0.0, true, false),
                        light([1.0, 1.0, 1.0], [0.0, 1.0, 0.0], 1.0, 0.0, true, false),
                    ]
                },
            },
            Self::Morning => Rig {
                ambient: [0.0, 0.0, 0.0],
                lights: const {
                    &[
                        light(
                            [0.669, 0.648, 0.596],
                            [0.6574, -0.7316, -0.1806],
                            1.0,
                            0.0,
                            true,
                            true,
                        ),
                        light(
                            [0.459, 0.454, 0.385],
                            [-0.2781, -0.4509, -0.8482],
                            1.0,
                            0.0,
                            false,
                            true,
                        ),
                        light(
                            [0.9, 0.86, 0.83],
                            [0.672, -0.6185, -0.4073],
                            1.0,
                            0.0,
                            false,
                            true,
                        ),
                        light(
                            [0.911, 0.846, 0.728],
                            [-0.1825, 0.968, 0.1722],
                            1.0,
                            0.0,
                            true,
                            true,
                        ),
                    ]
                },
            },
            Self::Sunrise => Rig {
                ambient: [0.0, 0.0, 0.0],
                lights: const {
                    &[
                        light(
                            [0.667, 0.63, 0.527],
                            [0.6574, -0.7316, -0.1806],
                            1.0,
                            0.0,
                            true,
                            true,
                        ),
                        light(
                            [0.459, 0.459, 0.371],
                            [-0.2781, -0.4509, -0.8482],
                            1.0,
                            0.0,
                            false,
                            true,
                        ),
                        light(
                            [0.826, 0.712, 0.638],
                            [0.672, -0.6185, -0.4073],
                            1.0,
                            0.0,
                            false,
                            true,
                        ),
                        light(
                            [1.511, 1.319, 0.994],
                            [-0.1825, 0.968, 0.1722],
                            1.0,
                            0.0,
                            false,
                            true,
                        ),
                    ]
                },
            },
            Self::Sunset => Rig {
                ambient: [0.0, 0.0, 0.0],
                lights: const {
                    &[
                        light(
                            [0.672, 0.169, 0.169],
                            [0.6574, -0.7316, -0.1806],
                            1.0,
                            0.0,
                            true,
                            true,
                        ),
                        light(
                            [0.459, 0.448, 0.327],
                            [0.0922, -0.3551, -0.9303],
                            1.0,
                            0.0,
                            false,
                            true,
                        ),
                        light(
                            [0.775, 0.612, 0.502],
                            [0.672, -0.6185, -0.4073],
                            1.0,
                            0.0,
                            false,
                            true,
                        ),
                        light(
                            [0.761, 0.69, 0.397],
                            [-0.424, 0.8891, 0.1722],
                            1.0,
                            0.0,
                            false,
                            true,
                        ),
                    ]
                },
            },
            Self::Chilly => Rig {
                ambient: [0.11, 0.11, 0.11],
                lights: const {
                    &[
                        light(
                            [0.31, 0.32, 0.32],
                            [0.6574, -0.7316, -0.1806],
                            1.0,
                            0.0,
                            true,
                            true,
                        ),
                        light(
                            [0.45, 0.45, 0.45],
                            [-0.3539, -0.1505, -0.9231],
                            1.0,
                            0.0,
                            false,
                            true,
                        ),
                        light(
                            [1.03, 1.02, 1.15],
                            [0.672, -0.6185, -0.4073],
                            1.0,
                            0.0,
                            false,
                            true,
                        ),
                        light(
                            [0.41, 0.45, 0.48],
                            [-0.5781, 0.7976, 0.1722],
                            1.0,
                            0.0,
                            true,
                            true,
                        ),
                    ]
                },
            },
            Self::Freezing => Rig {
                ambient: [0.0, 0.0, 0.0],
                lights: const {
                    &[
                        light(
                            [0.53, 0.567, 0.661],
                            [0.6574, -0.7316, -0.1806],
                            1.0,
                            0.0,
                            true,
                            true,
                        ),
                        light(
                            [0.37, 0.461, 0.461],
                            [-0.2781, -0.4509, -0.8482],
                            1.0,
                            0.0,
                            false,
                            true,
                        ),
                        light(
                            [0.649, 0.638, 0.904],
                            [0.672, -0.6185, -0.4073],
                            1.0,
                            0.0,
                            false,
                            true,
                        ),
                        light(
                            [0.971, 1.19, 1.363],
                            [-0.1825, 0.968, 0.1722],
                            1.0,
                            0.0,
                            true,
                            true,
                        ),
                    ]
                },
            },
            Self::Flat => Rig {
                ambient: [1.0, 1.0, 1.0],
                lights: const {
                    &[
                        light(
                            [0.821, 0.821, 0.821],
                            [-0.9546, -0.1619, -0.2502],
                            1.0,
                            0.0,
                            true,
                            false,
                        ),
                        light(
                            [2.072, 2.54, 2.91],
                            [0.0009, 0.8605, 0.5095],
                            1.0,
                            0.0,
                            true,
                            false,
                        ),
                        light(
                            [3.843, 3.843, 3.843],
                            [0.6574, -0.7316, -0.1806],
                            1.0,
                            0.0,
                            true,
                            false,
                        ),
                    ]
                },
            },
            Self::TwoPoint => Rig {
                ambient: [0.25, 0.25, 0.25],
                lights: const {
                    &[
                        light(
                            [0.84, 0.84, 0.84],
                            [0.5266, -0.4089, -0.7454],
                            1.0,
                            0.0,
                            true,
                            true,
                        ),
                        light(
                            [0.3, 0.3, 0.3],
                            [-0.8983, 0.2365, -0.3704],
                            1.0,
                            0.0,
                            true,
                            true,
                        ),
                    ]
                },
            },
            Self::Glow => Rig {
                ambient: [1.0, 1.0, 1.0],
                lights: const {
                    &[
                        light([1.0, 1.0, 1.0], [0.0, -1.0, 0.0], 1.0, 0.0, true, true),
                        light([0.7, 0.7, 0.7], [0.0, 1.0, 0.0], 1.0, 0.0, true, true),
                    ]
                },
            },
            Self::BrightRoom => Rig {
                ambient: [1.5, 1.5, 1.5],
                lights: const {
                    &[
                        light([1.0, 1.0, 1.0], [0.0, -1.0, 0.0], 1.0, 0.0, false, true),
                        light(
                            [1.0, 1.0, 1.0],
                            [0.8227, -0.1882, -0.5364],
                            1.0,
                            0.0,
                            true,
                            false,
                        ),
                        light([-0.5, -0.5, -0.5], [0.0, 0.0, -1.0], 1.0, 0.0, false, true),
                        light([0.5, 0.5, 0.5], [0.0, 1.0, 0.0], 1.0, 0.0, false, true),
                    ]
                },
            },
        }
    }
}
