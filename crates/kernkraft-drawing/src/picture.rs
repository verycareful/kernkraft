// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Pictures (ECMA-376 Part 1, 20.1.8 and 20.2): what is done to their
//! colours, and how one is drawn in its shape.

use std::sync::Arc;

use kernkraft_opc::{NodeId, XmlDoc};
use kernkraft_scene::{Adjust, Bitmap, FillRule, Step};

use crate::colour::{Colour, LinearRgba, Palette};
use crate::fill::{fill_step, Fill};
use crate::frame::Surroundings;
use crate::geometry::{shape_steps, Outline, PathFill};
use crate::line::{line_step, Line};
use crate::xml;
use crate::DrawingError;

/// A change of a picture's colours that rewrites its pixels.
#[derive(Debug, Clone, PartialEq)]
pub enum Recolour {
    /// Black below this luminance, white from it on (`biLevel`).
    BiLevel(f64),
    /// Luminance mapped from the first colour to the second.
    Duotone(Box<(Colour, Colour)>),
    /// Pixels of the first colour take the second (`clrChange`); `alpha`
    /// says whether the second's opacity is used (`useA`).
    Change {
        from: Box<Colour>,
        to: Box<Colour>,
        alpha: bool,
    },
}

/// What a `blip` does to its picture.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct PictureEffects {
    pub recolour: Vec<Recolour>,
    pub brightness: f64,
    pub contrast: f64,
    pub transparency: f64,
    pub grey: bool,
}

impl PictureEffects {
    pub(crate) fn read(doc: &XmlDoc, blip: NodeId) -> Result<PictureEffects, DrawingError> {
        let mut effects = PictureEffects::default();
        for child in xml::elements(doc, blip) {
            let share = |name| -> Result<f64, DrawingError> {
                Ok(xml::optional(doc, child, name, xml::percent)?.unwrap_or_default())
            };
            match xml::local(doc, child) {
                "grayscl" => effects.grey = true,
                "lum" => {
                    effects.brightness = share("bright")?;
                    effects.contrast = share("contrast")?;
                }
                "alphaModFix" => {
                    let amount = xml::optional(doc, child, "amt", xml::percent)?.unwrap_or(1.0);
                    effects.transparency = 1.0 - amount.clamp(0.0, 1.0);
                }
                "biLevel" => effects.recolour.push(Recolour::BiLevel(xml::needed(
                    doc,
                    child,
                    "thresh",
                    xml::percent,
                )?)),
                "duotone" => {
                    let mut colours = Vec::new();
                    for element in xml::elements(doc, child) {
                        colours.extend(Colour::read(doc, element)?);
                    }
                    let [dark, light] = <[Colour; 2]>::try_from(colours)
                        .map_err(|_| xml::missing(doc, child, "colour"))?;
                    effects
                        .recolour
                        .push(Recolour::Duotone(Box::new((dark, light))));
                }
                "clrChange" => {
                    let from = xml::required_child(doc, child, "clrFrom")?;
                    let to = xml::required_child(doc, child, "clrTo")?;
                    effects.recolour.push(Recolour::Change {
                        from: Box::new(Colour::required_inside(doc, from)?),
                        to: Box::new(Colour::required_inside(doc, to)?),
                        alpha: xml::optional(doc, child, "useA", xml::boolean)?.unwrap_or(true),
                    });
                }
                _ => {}
            }
        }
        Ok(effects)
    }

    /// What the painter does as it draws.
    pub(crate) fn adjust(&self) -> Adjust {
        Adjust {
            brightness: self.brightness,
            contrast: self.contrast,
            transparency: self.transparency,
            grey: self.grey,
        }
    }

    /// The picture with everything done to it, for a tile: the painter
    /// adjusts only pictures it draws once, and this is its arithmetic.
    pub(crate) fn baked(
        &self,
        image: &Arc<Bitmap>,
        palette: &Palette<'_>,
    ) -> Result<Arc<Bitmap>, DrawingError> {
        let image = self.recoloured(image, palette)?;
        if self.adjust() == Adjust::default() {
            return Ok(image);
        }
        let mut copy = (*image).clone();
        each(&mut copy, |p| {
            let mut colour = [p[0], p[1], p[2]].map(|v| f64::from(v) / 255.0);
            if self.grey {
                let grey = colour.iter().zip(LUMA).map(|(v, w)| v * w).sum();
                colour = [grey; 3];
            }
            let [r, g, b] =
                colour.map(|v| byte((v - 0.5) * (1.0 + self.contrast) + 0.5 + self.brightness));
            let alpha = f64::from(p[3]) / 255.0 * (1.0 - self.transparency);
            [r, g, b, byte(alpha)]
        });
        Ok(Arc::new(copy))
    }

    /// The picture with its colours changed, or itself where none is.
    pub(crate) fn recoloured(
        &self,
        image: &Arc<Bitmap>,
        palette: &Palette<'_>,
    ) -> Result<Arc<Bitmap>, DrawingError> {
        if self.recolour.is_empty() {
            return Ok(Arc::clone(image));
        }
        let mut copy = (**image).clone();
        for change in &self.recolour {
            match change {
                Recolour::BiLevel(threshold) => each(&mut copy, |p| {
                    let level = if luminance(p) < *threshold { 0 } else { 255 };
                    [level, level, level, p[3]]
                }),
                Recolour::Duotone(colours) => {
                    let (dark, light) = &**colours;
                    let (dark, light) = (dark.resolve(palette)?, light.resolve(palette)?);
                    each(&mut copy, |p| {
                        let t = luminance(p);
                        let between = |a: f64, b: f64| a + (b - a) * t;
                        let mixed = LinearRgba {
                            r: between(dark.r, light.r),
                            g: between(dark.g, light.g),
                            b: between(dark.b, light.b),
                            a: 1.0,
                        }
                        .to_rgba();
                        [mixed.r, mixed.g, mixed.b, p[3]]
                    });
                }
                Recolour::Change { from, to, alpha } => {
                    let from = from.resolve(palette)?.to_rgba();
                    let to = to.resolve(palette)?.to_rgba();
                    each(&mut copy, |p| {
                        if [p[0], p[1], p[2]] == [from.r, from.g, from.b] {
                            [to.r, to.g, to.b, if *alpha { to.a } else { p[3] }]
                        } else {
                            p
                        }
                    });
                }
            }
        }
        Ok(Arc::new(copy))
    }
}

/// The weights of red, green and blue in the painter's grey.
const LUMA: [f64; 3] = [0.2126, 0.7152, 0.0722];

fn byte(share: f64) -> u8 {
    // In range once clamped.
    (share.clamp(0.0, 1.0) * 255.0).round() as u8
}

fn each(image: &mut Bitmap, change: impl Fn([u8; 4]) -> [u8; 4]) {
    for pixel in image.rgba.as_chunks_mut::<4>().0 {
        *pixel = change(*pixel);
    }
}

/// The relative luminance of a pixel (IEC 61966-2-1), from 0 to 1.
fn luminance(p: [u8; 4]) -> f64 {
    let linear = LinearRgba::from_srgb([p[0], p[1], p[2]].map(|v| f64::from(v) / 255.0));
    LUMA[0] * linear.r + LUMA[1] * linear.g + LUMA[2] * linear.b
}

/// The steps of a picture in its shape: the shape's fill, which shows where
/// the picture does not reach, the picture cut to the shape, and the line.
pub fn picture_steps(
    outline: &Outline,
    picture: &Fill,
    fill: &Fill,
    line: Option<&Line>,
    around: &Surroundings<'_>,
) -> Result<Vec<Step>, DrawingError> {
    let mut steps = shape_steps(outline, fill, None, around)?;
    for one in outline.paths.iter().filter(|p| p.fill != PathFill::None) {
        steps.extend(fill_step(
            picture,
            one.path.clone(),
            FillRule::EvenOdd,
            around,
        )?);
    }
    if let Some(line) = line {
        for one in outline.paths.iter().filter(|p| p.stroke) {
            steps.extend(line_step(line, one.path.clone(), around)?);
        }
    }
    Ok(steps)
}
