// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Set text turned into drawing steps: highlights, then the letters, then
//! the lines under and through them.

use std::ops::Range;
use std::sync::Arc;

use kernkraft_font::{Program, Segment as GlyphSegment};
use kernkraft_math::MathGlyph;
use kernkraft_scene::{
    Adjust, BlendMode, Crop, Face, FillRule, Glyph, Paint, Path, Rect, Step, TextSpan, Transform,
};
use kernkraft_typeset::fonts::{FaceId, FontSet};
use kernkraft_typeset::frame::{Anchor, Autofit, Columns, Direction};
use kernkraft_typeset::line::{Glyph as SetGlyph, Line as SetLine, PlacedObject, TextLayout};
use skrifa::instance::{LocationRef, Size};
use skrifa::{FontRef, MetadataProvider};

use crate::colour::Colour;
use crate::effect::{shape_effects, with_effects};
use crate::fill::{fill_step, paint, Fill};
use crate::frame::{Frame, Surroundings};
use crate::group::composed;
use crate::line::line_step;
use crate::line::Line;
use crate::text::warp::warped;
use crate::text::{Look, SetEquation, Strike, Text, Underline, UnderlinePattern};
use crate::DrawingError;

/// How far a highlight reaches above and below the baseline, in ems: the
/// single line height PowerPoint sets lines with.
const MARK_ABOVE: f64 = 0.95;
const MARK_BELOW: f64 = 0.25;
/// The share of a heavy underline's thickness over a single one's.
const HEAVY: f64 = 2.0;

/// Where text stands in its layer.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TextPlace {
    /// The text rectangle of the shape, in the layer.
    pub rect: Rect,
    /// From the rectangle's own space, whose origin is its top left corner,
    /// to the layer's.
    pub transform: Transform,
}

impl TextPlace {
    /// Text in `rect`, standing upright.
    pub fn upright(rect: Rect) -> TextPlace {
        TextPlace {
            rect,
            transform: Transform {
                x0: rect.x,
                y0: rect.y,
                ..Transform::default()
            },
        }
    }
}

impl TextPlace {
    /// Text in `rect`, mirrored: for a shape whose picture is mirrored as a
    /// whole, so that its text reads the right way round.
    pub fn mirrored(rect: Rect) -> TextPlace {
        TextPlace {
            rect,
            transform: Transform {
                xx: -1.0,
                x0: rect.x + rect.width,
                y0: rect.y,
                ..Transform::default()
            },
        }
    }
}

/// The text set in a rectangle of this size.
pub fn set_text(text: &Text, rect: Rect, fonts: &FontSet) -> Result<TextLayout, DrawingError> {
    let mut frame = text.body.frame(rect.width, rect.height);
    // Warped text is stretched to its box: its lines end where they are
    // broken, and nothing shrinks or moves them.
    if text.body.warp.is_some() {
        frame.wrap = false;
        frame.autofit = Autofit::None;
        frame.anchor = Anchor::Top;
        frame.columns = Columns::default();
        frame.direction = Direction::Horizontal;
    }
    Ok(kernkraft_typeset::paragraph::layout(
        &text.paragraphs,
        &frame,
        fonts,
    )?)
}

/// From line space to the layer.
fn line_space(layout: &TextLayout, place: &TextPlace) -> Transform {
    let a = layout.to_box;
    let line = Transform {
        xx: a.xx,
        xy: a.xy,
        x0: a.x0,
        yx: a.yx,
        yy: a.yy,
        y0: a.y0,
    };
    composed(&line, &place.transform)
}

/// A rectangle of line space, in the layer.
fn band(map: &Transform, x0: f64, x1: f64, y0: f64, y1: f64) -> Path {
    let mut path = Path::new();
    path.move_to(map.apply((x0, y0)));
    path.line_to(map.apply((x1, y0)));
    path.line_to(map.apply((x1, y1)));
    path.line_to(map.apply((x0, y1)));
    path.close();
    path
}

fn solid(colour: &Colour, around: &Surroundings<'_>) -> Result<Paint, DrawingError> {
    Ok(Paint::Solid(colour.resolve(&around.palette)?.to_rgba()))
}

/// Offset down from the baseline and thickness of a line, in points.
#[derive(Debug, Clone, Copy)]
struct Stroked {
    down: f64,
    thickness: f64,
}

/// The underline and strikeout a face asks for (`post` and `OS/2`,
/// OpenType 1.9) at `size`.
fn lines_of(face: &Face, size: f64) -> (Stroked, Stroked) {
    let (data, index) = face.program();
    let metrics = FontRef::from_index(data, index)
        .ok()
        .map(|font| font.metrics(Size::unscaled(), LocationRef::default()));
    // The shares PostScript fonts carry where a face has neither table.
    let fallback = (
        Stroked {
            down: 0.1 * size,
            thickness: 0.05 * size,
        },
        Stroked {
            down: -0.25 * size,
            thickness: 0.05 * size,
        },
    );
    let Some(metrics) = metrics else {
        return fallback;
    };
    let scale = size / f64::from(metrics.units_per_em);
    let stroked = |d: Option<skrifa::metrics::Decoration>, otherwise: Stroked| {
        d.map_or(otherwise, |d| Stroked {
            down: -f64::from(d.offset) * scale,
            thickness: f64::from(d.thickness) * scale,
        })
    };
    (
        stroked(metrics.underline, fallback.0),
        stroked(metrics.strikeout, fallback.1),
    )
}

/// The stretches of a line that one run covers, along the line.
fn spans(line: &SetLine, runs: &[Range<usize>]) -> Vec<(usize, f64, f64)> {
    let mut cells: Vec<_> = line.cells.iter().collect();
    cells.sort_by(|a, b| a.x0.total_cmp(&b.x0));
    let mut spans: Vec<(usize, f64, f64)> = Vec::new();
    for cell in cells {
        let Some(run) = runs.iter().position(|r| r.contains(&cell.start)) else {
            continue;
        };
        match spans.last_mut() {
            Some(last) if last.0 == run => last.2 = cell.x1,
            _ => spans.push((run, cell.x0, cell.x1)),
        }
    }
    spans
}

/// The outlines of glyphs as one path in the layer.
pub(crate) fn outlines(
    face: &Face,
    glyphs: &[Glyph],
    map: &Transform,
) -> Result<Path, DrawingError> {
    let (data, index) = face.program();
    let program = Program::parse(data, index)?.with_variations(face.variations())?;
    let [a, b, c, d, e, f] = program.font_matrix().map(f64::from);
    let mut path = Path::new();
    for glyph in glyphs {
        let place = |p: kernkraft_font::Point| {
            let (u, v) = (f64::from(p.x), f64::from(p.y));
            let em = (a * u + c * v + e, b * u + d * v + f);
            let mut at = (glyph.x + glyph.size * em.0, glyph.y - glyph.size * em.1);
            if let Some((x, y)) = glyph.turn_about {
                at = (x + (at.1 - y), y - (at.0 - x));
            }
            map.apply(at)
        };
        for segment in program.outline(glyph.id)?.segments {
            match segment {
                GlyphSegment::MoveTo(p) => path.move_to(place(p)),
                GlyphSegment::LineTo(p) => path.line_to(place(p)),
                GlyphSegment::QuadTo(c, p) => path.quad_to(place(c), place(p)),
                GlyphSegment::CubicTo(g, h, p) => path.cubic_to(place(g), place(h), place(p)),
                GlyphSegment::Close => path.close(),
            }
        }
    }
    Ok(path)
}

/// Glyphs drawn alike.
struct Batch {
    face: FaceId,
    /// The paragraph and run whose look they take.
    look: (usize, usize),
    bullet: bool,
    /// The paragraph's text.
    text: Arc<str>,
    glyphs: Vec<Glyph>,
}

/// The bytes of its paragraph the cluster of `glyph` takes; none for a
/// bullet, which is no part of the text.
fn span(line: &SetLine, glyph: &SetGlyph) -> TextSpan {
    line.cells
        .iter()
        .find(|c| !glyph.bullet && (c.start..c.end).contains(&glyph.cluster))
        .and_then(|c| Some((c.start.try_into().ok()?, c.end.try_into().ok()?)))
        .map_or(TextSpan::default(), |(start, end)| TextSpan { start, end })
}

/// The steps that draw set text.
pub fn text_steps(
    text: &Text,
    layout: &TextLayout,
    fonts: &FontSet,
    place: &TextPlace,
    around: &Surroundings<'_>,
) -> Result<Vec<Step>, DrawingError> {
    text_steps_of(text, layout, fonts, place, around, 0..layout.shown)
}

/// The steps that draw the lines `lines` of set text, each where the whole
/// text has it. Warped text is stretched to its box as a whole, so it is all
/// drawn.
pub fn text_steps_of(
    text: &Text,
    layout: &TextLayout,
    fonts: &FontSet,
    place: &TextPlace,
    around: &Surroundings<'_>,
    lines: Range<usize>,
) -> Result<Vec<Step>, DrawingError> {
    let lines = lines.start..lines.end.min(layout.shown);
    if let Some(warp) = &text.body.warp {
        let around = Surroundings {
            frame: Frame {
                rect: place.rect,
                ..around.frame
            },
            ..*around
        };
        return warped(text, layout, fonts, place, &around, warp);
    }
    let map = line_space(layout, place);
    let around = Surroundings {
        frame: Frame {
            rect: place.rect,
            ..around.frame
        },
        ..*around
    };
    let whole = Path::rect(place.rect);
    let ranges: Vec<Vec<Range<usize>>> = text
        .paragraphs
        .iter()
        .map(|p| {
            let mut at = 0;
            p.runs
                .iter()
                .map(|r| {
                    let start = at;
                    at += r.text.len();
                    start..at
                })
                .collect()
        })
        .collect();
    let mut marks = Vec::new();
    let written: Vec<Arc<str>> = text
        .paragraphs
        .iter()
        .map(|p| {
            p.runs
                .iter()
                .map(|r| r.text.as_str())
                .collect::<String>()
                .into()
        })
        .collect();
    let mut letters: Vec<Batch> = Vec::new();
    let mut under = Vec::new();
    for line in layout.lines.iter().take(lines.end).skip(lines.start) {
        let paragraph = line.paragraph;
        let (Some(runs), Some(looks), Some(set)) = (
            ranges.get(paragraph),
            text.looks.get(paragraph),
            text.paragraphs.get(paragraph),
        ) else {
            continue;
        };
        for (run, x0, x1) in spans(line, runs) {
            let (Some(look), Some(written)) = (looks.get(run), set.runs.get(run)) else {
                continue;
            };
            if let Some(colour) = &look.highlight {
                marks.push(Step::Fill {
                    path: band(
                        &map,
                        x0,
                        x1,
                        line.baseline - MARK_ABOVE * written.size,
                        line.baseline + MARK_BELOW * written.size,
                    ),
                    paint: solid(colour, &around)?,
                    rule: FillRule::NonZero,
                });
            }
            for mark in decorate(layout, line, look, run, written.size, (x0, x1), fonts)? {
                let fill = match &look.underline_fill {
                    Some(own) if mark.pattern.is_some() => own,
                    _ => &look.fill,
                };
                for path in mark.paths(&map, (x0, x1)) {
                    under.extend(fill_step(fill, path, FillRule::NonZero, &around)?);
                }
            }
        }
    }
    for line in layout.lines.iter().take(lines.end).skip(lines.start) {
        for glyph in layout.glyphs.get(line.glyphs.clone()).unwrap_or_default() {
            let look = (line.paragraph, if glyph.bullet { 0 } else { glyph.run });
            let drawn = Glyph {
                id: glyph.id,
                x: glyph.x,
                y: glyph.y,
                size: glyph.size,
                turn_about: glyph.turn_about,
                text: span(line, glyph),
            };
            match letters.last_mut() {
                Some(b) if b.face == glyph.face && b.look == look && b.bullet == glyph.bullet => {
                    b.glyphs.push(drawn);
                }
                _ => letters.push(Batch {
                    face: glyph.face,
                    look,
                    bullet: glyph.bullet,
                    text: match written.get(line.paragraph) {
                        Some(paragraph) => Arc::clone(paragraph),
                        None => Arc::default(),
                    },
                    glyphs: vec![drawn],
                }),
            }
        }
    }
    let mut steps = marks;
    for batch in letters {
        let (paragraph, run) = batch.look;
        let effects = text
            .looks
            .get(paragraph)
            .and_then(|l| l.get(run))
            .filter(|_| !batch.bullet)
            .map_or(&[][..], |look| &look.effects);
        let mut drawn = Vec::new();
        letters_of(text, &batch, fonts, &map, &whole, &around, &mut drawn)?;
        let effects = shape_effects(effects, place.rect, &around.palette)?;
        steps.extend(with_effects(drawn, effects));
    }
    for object in &layout.objects {
        let equation = text
            .looks
            .get(object.paragraph)
            .and_then(|l| l.get(object.run))
            .and_then(|l| l.equation.as_deref());
        if let (true, Some(equation)) = (lines.contains(&object.line), equation) {
            equation_of(equation, object, fonts, &map, &whole, &around, &mut steps)?;
        }
    }
    // A picture bullet stands on its paragraph's first line.
    let first_line = |paragraph| layout.lines.iter().position(|l| l.paragraph == paragraph);
    for picture in layout
        .pictures
        .iter()
        .filter(|p| first_line(p.paragraph).is_some_and(|at| lines.contains(&at)))
    {
        let Some(bitmap) = text
            .bullets
            .get(picture.paragraph)
            .and_then(|b| b.picture.as_deref())
            .and_then(|id| (around.pictures)(id))
        else {
            continue;
        };
        let r = picture.rect;
        let origin = map.apply((r.x, r.y));
        let right = map.apply((r.x + r.width, r.y));
        let down = map.apply((r.x, r.y + r.height));
        steps.push(Step::Image {
            image: Arc::clone(&bitmap.image),
            placement: Transform {
                xx: right.0 - origin.0,
                xy: down.0 - origin.0,
                x0: origin.0,
                yx: right.1 - origin.1,
                yy: down.1 - origin.1,
                y0: origin.1,
            },
            crop: Crop::default(),
            adjust: Adjust::default(),
        });
    }
    steps.extend(under);
    let Some(clip) = layout.clip else {
        return Ok(steps);
    };
    // The clip is in the box's space, before the box's turn.
    let corners = place.transform;
    Ok(vec![Step::Group {
        steps,
        opacity: 1.0,
        blend: BlendMode::Normal,
        clip: Some(band(
            &corners,
            clip.x,
            clip.x + clip.width,
            clip.y,
            clip.y + clip.height,
        )),
        effects: Vec::new(),
    }])
}

/// One line under or through a stretch of a run.
struct Mark {
    middle: f64,
    thickness: f64,
    /// An underline's pattern; `None` is a strikeout.
    pattern: Option<UnderlinePattern>,
}

impl Mark {
    /// The shapes that make the line from `x0` to `x1`.
    fn paths(&self, map: &Transform, (x0, x1): (f64, f64)) -> Vec<Path> {
        let (top, bottom) = (
            self.middle - self.thickness / 2.0,
            self.middle + self.thickness / 2.0,
        );
        // Lengths drawn and left out in turn, in thicknesses.
        let dashes: &[f64] = match self.pattern {
            Some(UnderlinePattern::Wavy) => return vec![wave(map, x0, x1, top, self.thickness)],
            Some(UnderlinePattern::Dotted) => &[1.0, 1.0],
            Some(UnderlinePattern::Dash) => &[3.0, 2.0],
            Some(UnderlinePattern::LongDash) => &[6.0, 2.0],
            Some(UnderlinePattern::DotDash) => &[3.0, 2.0, 1.0, 2.0],
            Some(UnderlinePattern::DotDotDash) => &[3.0, 2.0, 1.0, 2.0, 1.0, 2.0],
            Some(UnderlinePattern::Solid | UnderlinePattern::Words) | None => {
                return vec![band(map, x0, x1, top, bottom)]
            }
        };
        let mut paths = Vec::new();
        let mut at = x0;
        let unit = pattern_unit(self.thickness, x1 - x0);
        for (index, length) in dashes.iter().cycle().enumerate() {
            let end = (at + length * unit).min(x1);
            if index % 2 == 0 {
                paths.push(band(map, at, end, top, bottom));
            }
            // A step too small to move `at` would never reach the end.
            if end >= x1 || end <= at {
                break;
            }
            at = end;
        }
        paths
    }
}

/// The most dashes or waves one line is drawn with. A longer line has them
/// coarser, which bounds the memory a file can ask for: 20 000 dashes are a
/// few megabytes of path.
const MOST_MARKS: f64 = 20_000.0;

/// The length one unit of a line's pattern has: its thickness, or more on a
/// line too long for [`MOST_MARKS`].
fn pattern_unit(thickness: f64, length: f64) -> f64 {
    thickness.max(length / MOST_MARKS)
}

/// A zigzag from `x0` to `x1` as thick as the line, rising and falling by its
/// thickness.
fn wave(map: &Transform, x0: f64, x1: f64, top: f64, thickness: f64) -> Path {
    let step = 2.0 * pattern_unit(thickness, x1 - x0);
    let mut points = vec![(x0, top)];
    let mut x = x0;
    let mut low = true;
    while x < x1 && step > 0.0 && x + step > x {
        x = (x + step).min(x1);
        points.push((x, if low { top + thickness } else { top }));
        low = !low;
    }
    let mut path = Path::new();
    path.move_to(map.apply(points[0]));
    for &point in &points[1..] {
        path.line_to(map.apply(point));
    }
    for &(x, y) in points.iter().rev() {
        path.line_to(map.apply((x, y + thickness)));
    }
    path.close();
    path
}

/// The lines under and through a stretch of a run.
fn decorate(
    layout: &TextLayout,
    line: &SetLine,
    look: &Look,
    run: usize,
    size: f64,
    (x0, x1): (f64, f64),
    fonts: &FontSet,
) -> Result<Vec<Mark>, DrawingError> {
    if look.underline == Underline::None && look.strike == Strike::None || x1 <= x0 {
        return Ok(Vec::new());
    }
    let Some(glyph) = layout
        .glyphs
        .get(line.glyphs.clone())
        .unwrap_or_default()
        .iter()
        .find(|g| !g.bullet && g.run == run)
    else {
        return Ok(Vec::new());
    };
    let face = fonts.face(glyph.face)?;
    let (underline, strike) = lines_of(&face, size);
    let mut marks = Vec::new();
    let mut mark = |middle: f64, thickness: f64, pattern: Option<UnderlinePattern>| {
        marks.push(Mark {
            middle,
            thickness,
            pattern,
        });
    };
    let under = line.baseline + underline.down;
    let pattern = Some(look.underline_pattern);
    match look.underline {
        Underline::None => {}
        Underline::Single => mark(under, underline.thickness, pattern),
        Underline::Heavy => mark(under, underline.thickness * HEAVY, pattern),
        Underline::Double => {
            mark(under, underline.thickness, pattern);
            let lower = under + 2.0 * underline.thickness;
            mark(lower, underline.thickness, pattern);
        }
    }
    let through = line.baseline + strike.down;
    match look.strike {
        Strike::None => {}
        Strike::Single => mark(through, strike.thickness, None),
        Strike::Double => {
            mark(through - strike.thickness, strike.thickness, None);
            mark(through + strike.thickness, strike.thickness, None);
        }
    }
    Ok(marks)
}

fn letters_of(
    text: &Text,
    batch: &Batch,
    fonts: &FontSet,
    map: &Transform,
    whole: &Path,
    around: &Surroundings<'_>,
    steps: &mut Vec<Step>,
) -> Result<(), DrawingError> {
    let (paragraph, run) = batch.look;
    let Some(look) = text.looks.get(paragraph).and_then(|l| l.get(run)) else {
        return Ok(());
    };
    let coloured;
    let fill = match text.bullets.get(paragraph).and_then(|b| b.colour.as_ref()) {
        Some(colour) if batch.bullet => {
            coloured = Fill::Solid(colour.clone());
            &coloured
        }
        _ => &look.fill,
    };
    let line = look
        .line
        .as_ref()
        .filter(|l| l.fill.is_some() && !batch.bullet);
    let drawn = Drawn {
        face: fonts.face(batch.face)?,
        glyphs: batch.glyphs.clone(),
        text: Arc::clone(&batch.text),
        fill,
        line,
    };
    drawn.steps(map, whole, around, steps)
}

/// Glyphs of one face with what they are painted and outlined with.
struct Drawn<'a> {
    face: Arc<Face>,
    glyphs: Vec<Glyph>,
    text: Arc<str>,
    fill: &'a Fill,
    line: Option<&'a Line>,
}

impl Drawn<'_> {
    fn steps(
        self,
        map: &Transform,
        whole: &Path,
        around: &Surroundings<'_>,
        steps: &mut Vec<Step>,
    ) -> Result<(), DrawingError> {
        if let Some(line) = self.line {
            let path = outlines(&self.face, &self.glyphs, map)?;
            steps.extend(fill_step(
                self.fill,
                path.clone(),
                FillRule::NonZero,
                around,
            )?);
            steps.extend(line_step(line, path, around)?);
        } else if let Fill::Picture(_) = self.fill {
            let path = outlines(&self.face, &self.glyphs, map)?;
            steps.extend(fill_step(self.fill, path, FillRule::NonZero, around)?);
        } else if let Some(paint) = paint(self.fill, whole, around)? {
            steps.push(Step::Glyphs {
                face: self.face,
                glyphs: self.glyphs,
                text: self.text,
                paint,
                transform: *map,
            });
        }
        Ok(())
    }
}

/// One part of an equation where the line holds it: its glyphs, then its
/// bars and strokes.
fn equation_of(
    equation: &SetEquation,
    object: &PlacedObject,
    fonts: &FontSet,
    map: &Transform,
    whole: &Path,
    around: &Surroundings<'_>,
    steps: &mut Vec<Step>,
) -> Result<(), DrawingError> {
    let Some(part) = equation.parts.get(object.part) else {
        return Ok(());
    };
    let scale = object.scale;
    let at = |x: f64, y: f64| (object.x + x * scale, object.y + y * scale);
    let alike = |a: &MathGlyph, b: &MathGlyph| a.face == b.face && a.properties == b.properties;
    for batch in part.glyphs.chunk_by(alike) {
        let Some(first) = batch.first() else {
            continue;
        };
        let Some(look) = equation.looks.get(first.properties) else {
            continue;
        };
        let glyphs = batch
            .iter()
            .map(|g| {
                let (x, y) = at(g.x, g.y);
                Glyph {
                    id: g.id,
                    x,
                    y,
                    size: g.size * scale,
                    turn_about: None,
                    text: TextSpan::default(),
                }
            })
            .collect();
        let drawn = Drawn {
            face: fonts.face(first.face)?,
            glyphs,
            text: Arc::default(),
            fill: &look.fill,
            line: look.line.as_ref().filter(|l| l.fill.is_some()),
        };
        drawn.steps(map, whole, around, steps)?;
    }
    for rule in &part.rules {
        let Some(look) = equation.looks.get(rule.properties) else {
            continue;
        };
        let (from, to) = (at(rule.from.0, rule.from.1), at(rule.to.0, rule.to.1));
        let (dx, dy) = (to.0 - from.0, to.1 - from.1);
        let length = dx.hypot(dy);
        if length <= 0.0 {
            continue;
        }
        // Half the thickness to each side of the line.
        let half = rule.thickness * scale / 2.0;
        let (nx, ny) = (-dy / length * half, dx / length * half);
        let mut path = Path::new();
        path.move_to(map.apply((from.0 + nx, from.1 + ny)));
        path.line_to(map.apply((to.0 + nx, to.1 + ny)));
        path.line_to(map.apply((to.0 - nx, to.1 - ny)));
        path.line_to(map.apply((from.0 - nx, from.1 - ny)));
        path.close();
        steps.extend(fill_step(&look.fill, path, FillRule::NonZero, around)?);
    }
    Ok(())
}
