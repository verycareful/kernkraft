// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Drawing steps as PDF content.

use std::collections::HashMap;

use kernkraft_fs::Progress;
use kernkraft_pdf::doc::ObjectBuilder;
use kernkraft_pdf::syntax::ObjectId;
use skia_safe::PathVerb;

use crate::geometry::{self, Point, Rect, Transform};
use crate::paint::{Paint, Rgba};
use crate::painter::Painter;
use crate::path::{FillRule, Path, Segment};
use crate::scene::{BlendMode, Effect, Step};
use crate::stroke::{self, Cap, Compound, Join, Stroke};
use crate::{prepare, SceneError};

use super::content::{decimal, Content};
use super::picture::PictureKey;
use super::reference;
use super::text::Font;

/// How far a group's box reaches past what it draws, for the anti-aliasing.
const MARGIN: f64 = 2.0;
/// The straight pieces a conic of a stroke's outline is written as.
const CONIC_PIECES: u32 = 16;

pub(super) struct Writer<'a> {
    pub builder: ObjectBuilder,
    pub painter: &'a mut Painter,
    pub progress: &'a dyn Progress,
    /// The resource dictionary every page and form names.
    pub resources: ObjectId,
    /// Graphics states by their dictionaries, each named by its place.
    pub states: Vec<String>,
    pub xobjects: Vec<ObjectId>,
    pub shadings: Vec<ObjectId>,
    pub fonts: Vec<Font>,
    pub pictures: HashMap<PictureKey, String>,
}

impl<'a> Writer<'a> {
    pub fn new(
        builder: ObjectBuilder,
        painter: &'a mut Painter,
        progress: &'a dyn Progress,
        resources: ObjectId,
    ) -> Writer<'a> {
        Writer {
            resources,
            builder,
            painter,
            progress,
            states: Vec::new(),
            xobjects: Vec::new(),
            shadings: Vec::new(),
            fonts: Vec::new(),
            pictures: HashMap::new(),
        }
    }

    /// The name of a graphics state (8.4.5) with these entries.
    pub fn state(&mut self, entries: String) -> String {
        let place = match self.states.iter().position(|s| *s == entries) {
            Some(place) => place,
            None => {
                self.states.push(entries);
                self.states.len() - 1
            }
        };
        format!("G{place}")
    }

    /// The name `do` draws the XObject `id` by.
    pub fn xobject(&mut self, id: ObjectId) -> String {
        self.xobjects.push(id);
        format!("X{}", self.xobjects.len() - 1)
    }

    pub fn shading(&mut self, id: ObjectId) -> String {
        self.shadings.push(id);
        format!("S{}", self.shadings.len() - 1)
    }

    /// Writes the fonts, then the resource dictionary.
    pub fn finish_resources(&mut self) -> Result<(), SceneError> {
        let states: String = (0..)
            .zip(&self.states)
            .map(|(n, entries)| format!("/G{n} << {entries} >> "))
            .collect();
        let named = |letter: char, ids: &[ObjectId]| -> String {
            (0..)
                .zip(ids)
                .map(|(n, &id): (usize, _)| format!("/{letter}{n} {}", reference(id)))
                .collect()
        };
        let (xobjects, shadings) = (named('X', &self.xobjects), named('S', &self.shadings));
        let mut fonts = String::new();
        for (n, font) in self.fonts.iter().enumerate() {
            if let Some(embedder) = &font.embedder {
                let written = embedder.write(&mut self.builder)?;
                fonts.push_str(&format!("/F{n} {}", reference(written)));
            }
        }
        self.set(
            self.resources,
            &format!(
                "<< /ExtGState << {states}>> /XObject << {xobjects}>> /Shading << {shadings}>> \
                 /Font << {fonts}>> >>"
            ),
        )
    }

    /// Writes `steps`, whose space `place` takes to the page.
    pub fn steps(
        &mut self,
        out: &mut Content,
        steps: &[Step],
        place: &Transform,
    ) -> Result<(), SceneError> {
        for step in steps {
            match step {
                Step::Fill { path, paint, rule } => {
                    if !path.is_finite() {
                        return Err(SceneError::BadGeometry);
                    }
                    self.fill(out, path, paint, *rule, place)?;
                }
                Step::Stroke {
                    path,
                    paint,
                    stroke,
                } => {
                    if !path.is_finite() || !stroke.width.is_finite() {
                        return Err(SceneError::BadGeometry);
                    }
                    self.stroke(out, path, paint, stroke, place)?;
                }
                Step::Glyphs {
                    face,
                    glyphs,
                    text,
                    paint,
                    transform,
                } => self.glyphs(out, step, face, glyphs, text, paint, transform, place)?,
                Step::Image {
                    image,
                    placement,
                    crop,
                    adjust,
                } => self.image(out, image, placement, *crop, *adjust)?,
                Step::Group {
                    steps,
                    opacity,
                    blend,
                    clip,
                    effects,
                } => {
                    let behind = effects.iter().all(|e| {
                        matches!(
                            e,
                            Effect::OuterShadow { .. }
                                | Effect::Glow { .. }
                                | Effect::Reflection { .. }
                        )
                    });
                    let faded = faded(*opacity, *blend);
                    if effects.is_empty() && faded.is_none() {
                        out.save()?;
                        if let Some(clip) = clip {
                            out.clip(clip, FillRule::NonZero)?;
                        }
                        self.steps(out, steps, place)?;
                        out.restore()?;
                    } else if behind {
                        let bounds =
                            geometry::grown(prepare::bounds(std::slice::from_ref(step))?, MARGIN);
                        let mut inside = Content::new();
                        if !effects.is_empty() {
                            self.cast(&mut inside, step, place)?;
                        }
                        inside.save()?;
                        if let Some(clip) = clip {
                            inside.clip(clip, FillRule::NonZero)?;
                        }
                        self.steps(&mut inside, steps, place)?;
                        inside.restore()?;
                        match faded {
                            None => {
                                let form = self.form(bounds, "", inside)?;
                                out.named(&form, "Do")?;
                            }
                            Some(entries) => {
                                let form = self.form(bounds, "", inside)?;
                                let state = self.state(entries);
                                out.save()?;
                                out.named(&state, "gs")?;
                                out.named(&form, "Do")?;
                                out.restore()?;
                            }
                        }
                    } else {
                        // A blur or an inner shadow changes the group itself:
                        // it is drawn as a picture, with its letters written
                        // unseen so that they can still be found.
                        out.save()?;
                        if let Some(entries) = faded {
                            let state = self.state(entries);
                            out.named(&state, "gs")?;
                        }
                        self.whole(out, step, place)?;
                        out.restore()?;
                        self.unseen(out, steps)?;
                    }
                }
            }
        }
        Ok(())
    }

    /// A form XObject (8.10) that draws `inside` as one transparency group.
    pub fn form(
        &mut self,
        bounds: Rect,
        space: &str,
        inside: Content,
    ) -> Result<String, SceneError> {
        let space = if space.is_empty() { "DeviceRGB" } else { space };
        let id = self.form_object(bounds, space, inside)?;
        Ok(self.xobject(id))
    }

    pub fn form_object(
        &mut self,
        bounds: Rect,
        space: &str,
        inside: Content,
    ) -> Result<ObjectId, SceneError> {
        let resources = self.resources;
        let dictionary = format!(
            "<< /Type /XObject /Subtype /Form /BBox [{} {} {} {}] /Resources {} \
             /Group << /S /Transparency /CS /{space} /I true >> >>",
            decimal(bounds.x),
            decimal(bounds.y),
            decimal(bounds.x + bounds.width),
            decimal(bounds.y + bounds.height),
            reference(resources),
        );
        self.stream(&dictionary, inside.finish())
    }

    /// Fills the current clip, whose box is `bounds`, or `path` itself.
    pub fn fill(
        &mut self,
        out: &mut Content,
        path: &Path,
        paint: &Paint,
        rule: FillRule,
        place: &Transform,
    ) -> Result<(), SceneError> {
        let Some(bounds) = box_of(path) else {
            return Ok(());
        };
        out.save()?;
        match paint {
            Paint::Solid(colour) => {
                self.colour(out, *colour, false)?;
                out.fill(path, rule)?;
            }
            _ => {
                out.clip(path, rule)?;
                self.paint_over(out, paint, bounds, place)?;
            }
        }
        out.restore()
    }

    /// Sets the fill or stroke colour, with its opacity.
    pub fn colour(
        &mut self,
        out: &mut Content,
        colour: Rgba,
        stroking: bool,
    ) -> Result<(), SceneError> {
        if colour.a < u8::MAX {
            let alpha = decimal(f64::from(colour.a) / 255.0);
            let state = self.state(format!("/ca {alpha} /CA {alpha}"));
            out.named(&state, "gs")?;
        }
        let part = |v: u8| f64::from(v) / 255.0;
        out.op(
            &[part(colour.r), part(colour.g), part(colour.b)],
            if stroking { "RG" } else { "rg" },
        )
    }

    fn stroke(
        &mut self,
        out: &mut Content,
        path: &Path,
        paint: &Paint,
        stroke: &Stroke,
        place: &Transform,
    ) -> Result<(), SceneError> {
        if stroke.width <= 0.0 {
            return Ok(());
        }
        let plain =
            stroke.compound == Compound::Single && stroke.head.is_none() && stroke.tail.is_none();
        if let (true, Paint::Solid(colour)) = (plain, paint) {
            out.save()?;
            self.colour(out, *colour, true)?;
            out.op(&[stroke.width], "w")?;
            let cap = match stroke.cap {
                Cap::Flat => 0.0,
                Cap::Round => 1.0,
                Cap::Square => 2.0,
            };
            out.op(&[cap], "J")?;
            match stroke.join {
                Join::Miter { limit } => {
                    out.op(&[0.0], "j")?;
                    out.op(&[limit.max(1.0)], "M")?;
                }
                Join::Round => out.op(&[1.0], "j")?,
                Join::Bevel => out.op(&[2.0], "j")?,
            }
            let dashes = stroke.dash.lengths(stroke.width);
            // A pattern of nothing but zeros is not allowed (8.4.3.6).
            if dashes.iter().any(|&length| length > 0.0) {
                out.dash(&dashes)?;
            }
            out.path(path)?;
            out.op(&[], "S")?;
            return out.restore();
        }
        // Arrow heads and doubled lines are the areas the painter fills.
        let areas: Vec<Path> = stroke::outlines(path, stroke)
            .iter()
            .map(from_outline)
            .collect();
        let all = Path {
            segments: areas.iter().flat_map(|a| a.segments.clone()).collect(),
        };
        match paint {
            // Areas lie over one another: filled one by one, the line's own
            // opacity would show twice there, so they are faded together.
            Paint::Solid(colour) => {
                let Some(bounds) = box_of(&all) else {
                    return Ok(());
                };
                let mut inside = Content::new();
                let opaque = Rgba {
                    a: u8::MAX,
                    ..*colour
                };
                self.colour(&mut inside, opaque, false)?;
                for area in &areas {
                    inside.fill(area, FillRule::NonZero)?;
                }
                let form = self.form(geometry::grown(bounds, MARGIN), "", inside)?;
                out.save()?;
                if colour.a < u8::MAX {
                    let alpha = decimal(f64::from(colour.a) / 255.0);
                    let state = self.state(format!("/ca {alpha} /CA {alpha}"));
                    out.named(&state, "gs")?;
                }
                out.named(&form, "Do")?;
                out.restore()
            }
            _ => self.fill(out, &all, paint, FillRule::NonZero, place),
        }
    }
}

/// The graphics state entries a group's opacity and blend need, if any.
fn faded(opacity: f64, blend: BlendMode) -> Option<String> {
    let mode = match blend {
        BlendMode::Normal if opacity >= 1.0 => return None,
        BlendMode::Normal => "Normal",
        BlendMode::Multiply => "Multiply",
        BlendMode::Screen => "Screen",
        BlendMode::Darken => "Darken",
        BlendMode::Lighten => "Lighten",
        BlendMode::Overlay => "Overlay",
    };
    let alpha = decimal(opacity.clamp(0.0, 1.0));
    Some(format!("/ca {alpha} /CA {alpha} /BM /{mode}"))
}

/// The box of the path's points and control points.
pub(super) fn box_of(path: &Path) -> Option<Rect> {
    let points: Vec<Point> = path
        .segments
        .iter()
        .flat_map(|s| match *s {
            Segment::MoveTo(a) | Segment::LineTo(a) => vec![a],
            Segment::QuadTo(a, b) => vec![a, b],
            Segment::CubicTo(a, b, c) => vec![a, b, c],
            Segment::Close => Vec::new(),
        })
        .collect();
    let first = *points.first()?;
    let (low, high) = points.iter().fold((first, first), |(low, high), p| {
        (
            (low.0.min(p.0), low.1.min(p.1)),
            (high.0.max(p.0), high.1.max(p.1)),
        )
    });
    Some(Rect {
        x: low.0,
        y: low.1,
        width: high.0 - low.0,
        height: high.1 - low.1,
    })
}

/// A path of Skia's as one of ours, its conics as straight pieces.
pub(super) fn from_outline(path: &skia_safe::Path) -> Path {
    let mut out = Path::new();
    for record in path.iter() {
        let p: Vec<Point> = record
            .points()
            .iter()
            .map(|p| (f64::from(p.x), f64::from(p.y)))
            .collect();
        match (record.verb(), p.as_slice()) {
            (PathVerb::Move, [a, ..]) => out.move_to(*a),
            (PathVerb::Line, [_, a]) => out.line_to(*a),
            (PathVerb::Quad, [_, c, a]) => out.quad_to(*c, *a),
            (PathVerb::Cubic, [_, c, d, a]) => out.cubic_to(*c, *d, *a),
            (PathVerb::Conic, [a, c, b]) => {
                let w = f64::from(record.conic_weight());
                for piece in 1..=CONIC_PIECES {
                    let t = f64::from(piece) / f64::from(CONIC_PIECES);
                    let (from, pull, to) = ((1.0 - t) * (1.0 - t), 2.0 * w * t * (1.0 - t), t * t);
                    let below = from + pull + to;
                    out.line_to((
                        (from * a.0 + pull * c.0 + to * b.0) / below,
                        (from * a.1 + pull * c.1 + to * b.1) / below,
                    ));
                }
            }
            (PathVerb::Close, _) => out.close(),
            _ => {}
        }
    }
    out
}
