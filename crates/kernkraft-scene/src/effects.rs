// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! A group's soft effects (ECMA-376 Part 1, 20.1.8) as Skia's filters. A
//! radius is how far a blur reaches, which a Gaussian does at three times its
//! sigma.

use skia_safe::{
    color_filters, gradient, image_filters, BlendMode, Color, Color4f, ColorFilter, ImageFilter,
    Paint as SkiaPaint, Point as SkiaPoint, TileMode,
};

use crate::error::SceneError;
use crate::geometry::{self, Rect, Transform};
use crate::key::Key;
use crate::paint::Rgba;
use crate::painter::MOST_PIXELS;
use crate::prepare::{cast_map, Node};
use crate::reuse::Cast;
use crate::scene::{Effect, Fade};
use crate::walk::Walk;

/// How many sigmas a blur's reach is.
const SIGMAS: f32 = 3.0;

/// A glow is twice the blurred cover: full at the edge, where the blur holds
/// half.
const GLOW_GAIN: f32 = 2.0;

/// More than 255, so that any cover at all counts as all of it.
const ANY_COVER: f32 = 256.0;

/// How far, in pixels, two ways of working out one edge may land apart.
const ROUNDING: f64 = 1e-6;

/// What a group's effects are copies of, and the effects.
pub(crate) struct Object<'a> {
    pub nodes: &'a [Node],
    pub clip: Option<&'a skia_safe::Path>,
    pub effects: &'a [Effect],
    /// The box of what is copied.
    pub extent: Rect,
    /// What the copies are made from, for those that are kept.
    pub content: Option<&'a Key>,
    /// Only what is cast behind the object is drawn.
    pub bare: bool,
}

/// The pixels a radius in layer units reaches when placed by `map`.
fn reach(radius: f64, map: &Transform) -> Result<u32, SceneError> {
    let scale = map.xx.hypot(map.yx);
    let reach = (radius.max(0.0) * scale).floor();
    if reach * reach > MOST_PIXELS as f64 {
        return Err(SceneError::TooLarge);
    }
    Ok(reach as u32)
}

fn made(filter: Option<ImageFilter>) -> Result<ImageFilter, SceneError> {
    filter.ok_or(SceneError::Skia("an effect"))
}

/// `input`, or what is drawn where there is none, blurred to reach `reach`
/// pixels.
fn blurred(reach: u32, input: Option<ImageFilter>) -> Result<Option<ImageFilter>, SceneError> {
    if reach == 0 {
        return Ok(input);
    }
    let sigma = reach as f32 / SIGMAS;
    made(image_filters::blur(
        (sigma, sigma),
        TileMode::Decal,
        input,
        image_filters::CropRect::default(),
    ))
    .map(Some)
}

fn filtered(
    filter: ColorFilter,
    input: Option<ImageFilter>,
) -> Result<Option<ImageFilter>, SceneError> {
    made(image_filters::color_filter(
        filter,
        input,
        image_filters::CropRect::default(),
    ))
    .map(Some)
}

/// Cover times `gain` plus `shift`, held between none and all.
fn cover(gain: f32, shift: f32) -> ColorFilter {
    let mut matrix = [0.0f32; 20];
    for channel in 0..3 {
        matrix[channel * 6] = 1.0;
    }
    matrix[18] = gain;
    matrix[19] = shift;
    color_filters::matrix_row_major(&matrix, None)
}

/// Turns a picture into its cover in one colour.
fn tint(colour: Rgba, input: Option<ImageFilter>) -> Result<Option<ImageFilter>, SceneError> {
    let colour = Color::from_argb(colour.a, colour.r, colour.g, colour.b);
    let flat = color_filters::blend(colour, BlendMode::SrcIn)
        .ok_or(SceneError::Skia("a shadow's colour"))?;
    filtered(flat, input)
}

/// Fades `input` in from its edge over `reach` pixels: none of it is left
/// where the blurred cover is a half or less, and all of it that far inside.
fn softened(reach: u32, input: Option<ImageFilter>) -> Result<Option<ImageFilter>, SceneError> {
    if reach == 0 {
        return Ok(input);
    }
    let shape = filtered(cover(ANY_COVER, 0.0), input.clone())?;
    let kept = filtered(cover(2.0, -1.0), blurred(reach, shape)?)?;
    made(image_filters::blend(
        BlendMode::DstIn,
        input,
        kept,
        image_filters::CropRect::default(),
    ))
    .map(Some)
}

fn through(filter: Option<ImageFilter>) -> SkiaPaint {
    let mut paint = SkiaPaint::default();
    paint.set_image_filter(filter);
    paint
}

fn mode(blend: BlendMode) -> SkiaPaint {
    let mut paint = SkiaPaint::default();
    paint.set_blend_mode(blend);
    paint
}

impl Object<'_> {
    /// Paints the effects behind the object, the object, then its inner
    /// shadows.
    pub fn paint(&self, walk: &Walk<'_>, map: &Transform) -> Result<(), SceneError> {
        let own = self.own(map)?;
        // Where a copy of the object goes: moved in layer space, then placed.
        let placed = |transform: &Transform, distance, direction| {
            geometry::then(&cast_map(transform, distance, direction), map)
        };
        for &effect in self.effects {
            walk.check_cancelled()?;
            match effect {
                Effect::OuterShadow {
                    blur,
                    distance,
                    direction,
                    colour,
                    transform,
                } => {
                    let cast = placed(&transform, distance, direction);
                    let spread = reach(blur, map)?;
                    let shadow = through(tint(colour, blurred(spread, None)?)?);
                    self.keep(walk, effect, map, &cast, spread, |walk, _, cast| {
                        walk.apart(&shadow, || self.draw(walk, &own, cast))
                    })?;
                }
                Effect::Glow { radius, colour } => {
                    let soft = blurred(reach(radius, map)?, None)?;
                    let full = filtered(cover(GLOW_GAIN, 0.0), soft)?;
                    let glow = through(tint(colour, full)?);
                    walk.apart(&glow, || self.draw(walk, &own, map))?;
                }
                Effect::Reflection {
                    blur,
                    distance,
                    direction,
                    transform,
                    fade,
                } => {
                    let cast = placed(&transform, distance, direction);
                    let spread = reach(blur, map)?;
                    let soft = through(blurred(spread, None)?);
                    self.keep(walk, effect, map, &cast, spread, |walk, map, cast| {
                        walk.apart(&soft, || {
                            walk.apart(&SkiaPaint::default(), || {
                                self.draw(walk, &own, cast)?;
                                faded(walk, map, &fade)
                            })
                        })
                    })?;
                }
                Effect::InnerShadow { .. } | Effect::SoftEdge { .. } | Effect::Blur { .. } => {}
            }
        }
        if self.bare {
            return Ok(());
        }
        self.draw(walk, &own, map)?;
        for effect in self.effects {
            if let Effect::InnerShadow {
                blur,
                distance,
                direction,
                colour,
            } = *effect
            {
                walk.check_cancelled()?;
                let cast = placed(&Transform::default(), distance, direction);
                let soft = through(blurred(reach(blur, map)?, None)?);
                let shade = Color::from_argb(colour.a, colour.r, colour.g, colour.b);
                // Only on the object, which keeps its own opacity.
                walk.apart(&mode(BlendMode::SrcATop), || {
                    walk.apart(&soft, || {
                        walk.canvas.draw_color(shade, BlendMode::Src);
                        walk.apart(&mode(BlendMode::DstOut), || self.draw(walk, &own, &cast))
                    })?;
                    walk.apart(&mode(BlendMode::DstIn), || self.draw(walk, &own, map))
                })?;
            }
        }
        Ok(())
    }

    /// Draws the copy of the object that `effect` casts, from the store where
    /// it can. `spread` is how far the copy's own blur reaches, in pixels.
    fn keep(
        &self,
        walk: &Walk<'_>,
        effect: Effect,
        map: &Transform,
        cast: &Transform,
        spread: u32,
        draw: impl Fn(&Walk<'_>, &Transform, &Transform) -> Result<(), SceneError>,
    ) -> Result<(), SceneError> {
        let Some(content) = self.content else {
            return draw(walk, map, cast);
        };
        let mut reaching = f64::from(spread);
        for effect in self.effects {
            if let Effect::Blur { radius } = *effect {
                reaching += f64::from(reach(radius, map)?);
            }
        }
        // The layer's picture ends where the copies do, so no margin is taken:
        // a region beyond it would never be shown whole.
        let copied = geometry::grown(geometry::mapped(self.extent, cast), reaching);
        let within = geometry::grown(copied, -ROUNDING);
        let mut key = content.clone();
        key.effect(&effect);
        let cast = Cast {
            map: *map,
            copy: *cast,
            within,
        };
        walk.kept(key, &cast, draw)
    }

    /// The object's own blur and soft edge, which its copies carry too.
    fn own(&self, map: &Transform) -> Result<Option<ImageFilter>, SceneError> {
        let mut filter = None;
        for effect in self.effects {
            if let Effect::Blur { radius } = *effect {
                filter = blurred(reach(radius, map)?, filter)?;
            }
        }
        for effect in self.effects {
            if let Effect::SoftEdge { radius } = *effect {
                filter = softened(reach(radius, map)?, filter)?;
            }
        }
        Ok(filter)
    }

    /// The object itself, placed by `map`.
    fn draw(
        &self,
        walk: &Walk<'_>,
        own: &Option<ImageFilter>,
        map: &Transform,
    ) -> Result<(), SceneError> {
        match own {
            None => walk.clipped(self.nodes, self.clip, map),
            Some(own) => walk.apart(&through(Some(own.clone())), || {
                walk.clipped(self.nodes, self.clip, map)
            }),
        }
    }
}

/// Fades what is drawn so far along the reflection's line, which is in layer
/// space.
fn faded(walk: &Walk<'_>, map: &Transform, fade: &Fade) -> Result<(), SceneError> {
    let ahead = (fade.to.0 - fade.from.0, fade.to.1 - fade.from.1);
    let alpha = |a: f64| Color4f::new(0.0, 0.0, 0.0, a.clamp(0.0, 1.0) as f32);
    let mut paint = mode(BlendMode::DstIn);
    if ahead.0 == 0.0 && ahead.1 == 0.0 {
        // A line of no length: every point is at its start.
        let share = if fade.start <= 0.0 {
            fade.end_alpha
        } else {
            fade.start_alpha
        };
        paint.set_color4f(alpha(share), None);
    } else {
        // The gradient runs from the lower to the higher of the line's ends
        // and the stops, so that a stop beyond the line stays where it is.
        let end = fade.end.max(fade.start);
        let (low, high) = (fade.start.min(0.0), end.max(1.0));
        let at = |share: f64| {
            SkiaPoint::new(
                (fade.from.0 + ahead.0 * share) as f32,
                (fade.from.1 + ahead.1 * share) as f32,
            )
        };
        let places = [fade.start, end].map(|s| ((s - low) / (high - low)) as f32);
        let colours = [alpha(fade.start_alpha), alpha(fade.end_alpha)];
        let colours = gradient::Colors::new(&colours, Some(&places), TileMode::Clamp, None);
        let ramp = gradient::Gradient::new(colours, gradient::Interpolation::default());
        let shader = gradient::shaders::linear_gradient((at(low), at(high)), &ramp, None)
            .ok_or(SceneError::BadGeometry)?;
        paint.set_shader(shader);
    }
    walk.placed(map, || {
        walk.canvas.draw_paint(&paint);
    });
    Ok(())
}
