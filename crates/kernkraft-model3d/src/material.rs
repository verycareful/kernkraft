// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! What each `ST_PresetMaterialType` (ECMA-376 Part 1, 20.1.10.50) does with a
//! shape's colour, as [MS-OI29500] 2.1.1334 defines it for Office. That table
//! has no `legacyWireframe`.

/// Red, green, blue and alpha, each from 0 to 1.
pub type Rgba = [f64; 4];

const BLACK: Rgba = [0.0, 0.0, 0.0, 1.0];
const WHITE: Rgba = [1.0, 1.0, 1.0, 1.0];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Material {
    LegacyMatte,
    LegacyPlastic,
    LegacyMetal,
    Matte,
    Plastic,
    Metal,
    WarmMatte,
    TranslucentPowder,
    Powder,
    DkEdge,
    SoftEdge,
    Clear,
    Flat,
    SoftMetal,
}

/// A material applied to one colour.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Surface {
    pub specular: Rgba,
    pub diffuse: Rgba,
    pub ambient: Rgba,
    pub emissive: Rgba,
    pub specular_power: f64,
    pub blinn_highlight: bool,
    pub diffuse_fresnel: f64,
    pub alpha_fresnel: f64,
    pub metal: bool,
}

/// From `from` to `to`, `t` of the way.
fn lerp(from: Rgba, to: Rgba, t: f64) -> Rgba {
    std::array::from_fn(|i| from[i] * (1.0 - t) + to[i] * t)
}

/// Towards white by `factor`, or towards black when it is negative. The alpha
/// is kept.
fn brighten(colour: Rgba, factor: f64) -> Rgba {
    let [r, g, b, a] = colour;
    let move_one = |c: f64| {
        if factor > 0.0 {
            c * (1.0 - factor) + factor
        } else {
            c * (1.0 + factor)
        }
    };
    [move_one(r), move_one(g), move_one(b), a]
}

fn grey(value: f64) -> Rgba {
    [value, value, value, 1.0]
}

impl Material {
    pub fn surface(self, shape: Rgba) -> Surface {
        // Specular, diffuse, ambient, specular power, Blinn highlight, diffuse
        // Fresnel, alpha Fresnel.
        let [r, g, b, a] = shape;
        let alpha = |alpha: f64| [r, g, b, alpha];
        let dimmed = lerp(shape, BLACK, 1.0 / 3.0);
        let pale = lerp(shape, WHITE, 0.5);
        #[rustfmt::skip]
        let (specular, diffuse, ambient, specular_power, blinn_highlight, diffuse_fresnel, alpha_fresnel) =
            match self {
                Self::LegacyMatte => (BLACK, shape, shape, 0.0, true, 0.0, 0.0),
                Self::LegacyPlastic => (WHITE, shape, shape, 32.0, true, 0.0, 0.0),
                Self::LegacyMetal => (shape, dimmed, dimmed, 32.0, true, 0.0, 0.0),
                Self::Matte => (BLACK, shape, shape, 0.0, false, 0.0, 0.0),
                Self::Plastic => (grey(0.6), shape, shape, 12.0, false, 0.0, 0.0),
                Self::Metal => (brighten(lerp(shape, WHITE, 0.2), 1.4), shape, shape, 12.0, false, 4.0, 0.0),
                Self::WarmMatte => (grey(0.3), shape, shape, 8.0, false, 0.0, 0.0),
                Self::TranslucentPowder => (grey(0.3), alpha(0.7), alpha(0.7), 10.0, true, 2.0, -1.0),
                Self::Powder => (grey(0.3), pale, pale, 10.0, true, 2.0, 0.0),
                Self::DkEdge => (WHITE, shape, shape, 35.0, false, -2.0, 0.0),
                Self::SoftEdge => (WHITE, shape, shape, 35.0, false, 4.0, -10.0),
                Self::Clear => (grey(0.6), alpha(0.1), alpha(1.0), 20.0, false, -8.0, 1.0),
                Self::Flat => (grey(0.8), [0.0, 0.0, 0.0, a], BLACK, 50.0, false, -4.0, 0.0),
                Self::SoftMetal => (pale, shape, shape, 8.0, false, 0.0, 0.0),
            };
        Surface {
            specular,
            diffuse,
            ambient,
            emissive: if self == Self::Flat { shape } else { BLACK },
            specular_power,
            blinn_highlight,
            diffuse_fresnel,
            alpha_fresnel,
            metal: matches!(self, Self::LegacyMetal | Self::Metal | Self::SoftMetal),
        }
    }
}
