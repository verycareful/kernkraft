// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! One paragraph set in lines of one width: the shaping of each line and the
//! placing of its glyphs, its bullet and its tabs.

use std::collections::BTreeSet;
use std::ops::Range;

use unicode_bidi::{BidiInfo, Level};
use unicode_segmentation::UnicodeSegmentation;

use crate::bidi::visual_runs;
use crate::breaking::{fits, Breaks};
use crate::bullet::{self, BulletKind, BulletSize};
use crate::cjk::has_cjk;
use crate::fonts::FontSet;
use crate::frame::Upright;
use crate::items::{Shaped, Shown, Text};
use crate::line::{Cell, Glyph, Line, PictureBullet, PlacedObject, Rect, TextLayout};
use crate::line_break::{HARD_BREAKS, SOFT_HYPHEN};
use crate::paragraph::{
    Align, Caps, FontSpec, Paragraph, ParagraphStyle, Run, Spacing, SINGLE, SINGLE_LINE,
};
use crate::script::is_cursive;
use crate::tabs::Stops;
use crate::TypesetError;

/// How far above the baseline the middle of an em box is, as a part of the
/// size: the ideographic em box runs from 0.12 below to 0.88 above (OpenType
/// 1.9, `BASE`, `ideo` and `idtp`).
const EM_MIDDLE: f64 = 0.38;
/// Where the baseline stands in a line of any other spacing, from its top,
/// as a part of its height, as PowerPoint's PDF export places it.
const SPACED_BASELINE: f64 = 0.75;

/// A shaped glyph placed with its pen at `x` on `baseline`.
pub(crate) fn placed(
    glyph: &Shaped,
    x: f64,
    baseline: f64,
    cluster: usize,
    run: usize,
    bullet: bool,
) -> Glyph {
    let turn_about = glyph.upright.then_some((
        x + glyph.advance / 2.0,
        baseline - glyph.rise - EM_MIDDLE * glyph.size,
    ));
    Glyph {
        face: glyph.face,
        id: glyph.glyph,
        x: x + glyph.x_offset,
        y: baseline - glyph.rise,
        size: glyph.size,
        cluster,
        run,
        bullet,
        turn_about,
    }
}

/// The glyphs of a bullet or an ellipsis, set as `from` is but in `font` at
/// `size`.
pub(crate) fn shape_label(
    text: String,
    from: &Run,
    font: FontSpec,
    size: f64,
    base: Level,
    fonts: &FontSet,
    upright: Upright,
) -> Result<Vec<Shaped>, TypesetError> {
    let run = [Run {
        text,
        font,
        size,
        spacing: 0.0,
        baseline: 0.0,
        caps: Caps::None,
        language: from.language.clone(),
        kern: from.kern,
        inline: None,
    }];
    let shown = Shown::new(&run);
    let directions = BidiInfo::new(&shown.text, Some(base));
    let text = Text::new(&shown, &run, &directions, fonts, upright)?;
    shape_line(&text, &(0..shown.text.len()))
}

/// What a line is set in: the room from `left` that is `width` wide.
struct Room {
    left: f64,
    width: f64,
    /// How far the line starts from the edge its tab stops are measured from.
    lead: f64,
}

/// A paragraph's bullet or number, shaped.
pub(crate) struct Marker {
    glyphs: Vec<Shaped>,
    picture: Option<(f64, f64)>,
    width: f64,
}

impl Marker {
    pub(crate) fn new(
        paragraph: &Paragraph,
        number: Option<u32>,
        base: Level,
        fonts: &FontSet,
        upright: Upright,
    ) -> Result<Option<Marker>, TypesetError> {
        let Some(bullet) = &paragraph.style.bullet else {
            return Ok(None);
        };
        let Some(first) = paragraph.runs.first() else {
            return Ok(None);
        };
        if bullet::is_empty(paragraph) {
            return Ok(None);
        }
        let size = match bullet.size {
            BulletSize::Text => first.size,
            BulletSize::Percent(percent) => first.size * percent / SINGLE,
            BulletSize::Points(points) => points,
        };
        let text = match &bullet.kind {
            BulletKind::Character(text) => text.clone(),
            BulletKind::Number { scheme, .. } => scheme.label(number.unwrap_or(1)),
            BulletKind::Picture { aspect } => {
                return Ok(Some(Marker {
                    glyphs: Vec::new(),
                    picture: Some((size * aspect, size)),
                    width: size * aspect,
                }))
            }
        };
        let font = bullet.font.clone().unwrap_or_else(|| first.font.clone());
        let glyphs = shape_label(text, first, font, size, base, fonts, upright)?;
        let width = glyphs.iter().map(|glyph| glyph.advance).sum();
        Ok(Some(Marker {
            glyphs,
            picture: None,
            width,
        }))
    }
}

/// One paragraph being set.
pub(crate) struct Setting<'a> {
    pub(crate) text: &'a Text<'a>,
    /// The paragraph's text as its runs give it.
    pub(crate) original: &'a str,
    pub(crate) style: &'a ParagraphStyle,
    pub(crate) width: f64,
    pub(crate) paragraph: usize,
    pub(crate) stops: &'a Stops,
    pub(crate) marker: Option<Marker>,
}

impl Setting<'_> {
    /// The paragraph's lines, added below what `set` holds.
    pub(crate) fn set_in(
        &self,
        set: &mut TextLayout,
        first: bool,
        last: bool,
    ) -> Result<(), TypesetError> {
        let style = self.style;
        let breaks = Breaks::new(
            self.text,
            style.latin_break,
            style.hanging_punctuation,
            self.stops,
        )?;
        let length = self.text.as_str().len();
        let mut start = 0;
        loop {
            let room = self.room(start == 0);
            let mut ends = breaks.ends(start, room.width, room.lead);
            // A line shaped on its own can be wider than the sum of its
            // parts in the paragraph; it then ends sooner.
            let (end, shaped) = loop {
                let end = ends.pop().unwrap_or(length);
                let shaped = self.shaped(&breaks, &(start..end), &room)?;
                if ends.is_empty()
                    || fits(
                        self.width(&breaks, &(start..end), &room, &shaped),
                        room.width,
                    )
                {
                    break (end, shaped);
                }
            };
            let line = start..end;
            let hard = self.text.as_str()[line.clone()].ends_with(HARD_BREAKS);
            let (size, ascent) = self.measure(&line);
            let (over, under) = self.boxed(&line);
            if start == 0 && !first {
                set.height += style.before.points(size);
            }
            let height = style.line.points(size);
            let below = match style.line {
                Spacing::Percent(percent) if (percent - SINGLE).abs() < f64::EPSILON => ascent,
                _ => SPACED_BASELINE * height,
            };
            // A box taller than the line of its text makes room for itself.
            let raised = (over - below).max(0.0);
            let baseline = set.height + below + raised;
            let height = height + raised + (under - (height - below)).max(0.0);
            let spread = match style.align {
                Align::Distributed => true,
                Align::Justify => end < length && !hard,
                _ => false,
            };
            self.place(
                set,
                &breaks,
                &line,
                shaped,
                &room,
                (baseline, height),
                spread,
            );
            set.height += height;
            start = end;
            // A break at the very end leaves an empty line after it.
            if start >= length && !(hard && !line.is_empty()) {
                if !last {
                    set.height += style.after.points(size);
                }
                return Ok(());
            }
        }
    }

    /// How far the first line's text starts from its bullet's leading edge,
    /// and how far that start is from the frame's edge.
    fn first_start(&self) -> Option<(f64, f64)> {
        let style = self.style;
        let marker = self.marker.as_ref()?;
        let margin = if style.rtl {
            style.margin_right
        } else {
            style.margin_left
        };
        let bullet = margin + style.indent;
        let end = bullet + marker.width;
        let text = if style.indent < 0.0 {
            end.max(margin)
        } else {
            end
        };
        Some((text - bullet, text))
    }

    fn room(&self, first_line: bool) -> Room {
        let style = self.style;
        let indent = if first_line { style.indent } else { 0.0 };
        let (margin, far) = if style.rtl {
            (style.margin_right, style.margin_left)
        } else {
            (style.margin_left, style.margin_right)
        };
        let lead = match self.first_start() {
            Some((_, text)) if first_line => text,
            _ => margin + indent,
        };
        Room {
            left: if style.rtl { far } else { lead },
            width: self.width - lead - far,
            lead,
        }
    }

    /// The glyphs of the line `line`, from the left, with its tabs at their
    /// stops.
    fn shaped(
        &self,
        breaks: &Breaks<'_>,
        line: &Range<usize>,
        room: &Room,
    ) -> Result<Vec<Shaped>, TypesetError> {
        let mut glyphs = shape_line(self.text, line)?;
        let (content, _) = breaks.content(line, room.width, room.lead);
        let (_, advances) = self.stops.lay(
            self.text.as_str(),
            &(line.start..content),
            room.lead,
            |part| {
                glyphs
                    .iter()
                    .filter(|glyph| part.contains(&glyph.cluster))
                    .map(|glyph| glyph.advance)
                    .sum()
            },
        );
        for (at, advance) in advances {
            for glyph in glyphs.iter_mut().filter(|glyph| glyph.cluster == at) {
                glyph.advance = advance;
            }
        }
        Ok(glyphs)
    }

    /// The width the shaped line takes up.
    fn width(
        &self,
        breaks: &Breaks<'_>,
        line: &Range<usize>,
        room: &Room,
        shaped: &[Shaped],
    ) -> f64 {
        let (content, _) = breaks.content(line, room.width, room.lead);
        shaped
            .iter()
            .filter(|glyph| glyph.cluster < content)
            .map(|glyph| glyph.advance)
            .sum()
    }

    /// The largest size on the line, and how far the baseline of a single
    /// spaced line stands below its top.
    fn measure(&self, line: &Range<usize>) -> (f64, f64) {
        let spans = &self.text.shown.spans;
        let length = self.text.as_str().len();
        let mut held: Vec<usize> = (0..spans.len())
            .filter(|&i| spans[i].start < line.end && spans[i].end > line.start)
            .collect();
        if held.is_empty() {
            // An empty line takes the size of the run at its place: the last
            // for one after the text, the first for a paragraph with none.
            held.push(if length == 0 {
                0
            } else {
                spans.len().saturating_sub(1)
            });
        }
        held.iter().fold((0.0, 0.0), |(size, ascent), &i| {
            let run = &self.text.runs[i];
            let face = &self.text.primary[i];
            let height = face.ascent() + face.descent();
            // A font may give no height at all.
            let share = if height > 0.0 {
                face.ascent() / height
            } else {
                1.0
            };
            (
                f64::max(size, run.size),
                f64::max(ascent, SINGLE_LINE * run.size * share),
            )
        })
    }

    /// How far the boxes on the line reach above and below its baseline.
    fn boxed(&self, line: &Range<usize>) -> (f64, f64) {
        let shown = self.text.shown;
        shown
            .objects
            .iter()
            .filter(|(at, _)| line.contains(at))
            .fold((0.0, 0.0), |(over, under), &(at, part)| {
                let Some(run) = shown
                    .spans
                    .iter()
                    .position(|span| span.contains(&at))
                    .map(|index| &self.text.runs[index])
                else {
                    return (over, under);
                };
                let Some(inline) = &run.inline else {
                    return (over, under);
                };
                let scale = run.size / inline.size;
                inline.parts.get(part).map_or((over, under), |p| {
                    (
                        f64::max(over, p.ascent * scale),
                        f64::max(under, p.descent * scale),
                    )
                })
            })
    }

    /// Adds the line to `set`, aligned in its room.
    #[allow(clippy::too_many_arguments)]
    fn place(
        &self,
        set: &mut TextLayout,
        breaks: &Breaks<'_>,
        line: &Range<usize>,
        mut shaped: Vec<Shaped>,
        room: &Room,
        (baseline, height): (f64, f64),
        spread: bool,
    ) {
        let (content, _) = breaks.content(line, room.width, room.lead);
        let mut width = self.width(breaks, line, room, &shaped);
        if spread {
            width += self.spread(&mut shaped, content, room.width - width);
        }
        let extra = room.width - width;
        let offset = match self.style.align {
            Align::Left => 0.0,
            Align::Center => extra / 2.0,
            Align::Right => extra,
            // A line that is not spread starts where its direction does.
            Align::Justify | Align::Distributed if self.style.rtl => extra,
            Align::Justify | Align::Distributed => 0.0,
        };
        let x = room.left + offset;
        // In a right-to-left paragraph what hangs stands left of the text.
        let hanging: f64 = if self.style.rtl {
            shaped
                .iter()
                .take_while(|glyph| glyph.cluster >= content)
                .map(|glyph| glyph.advance)
                .sum()
        } else {
            0.0
        };
        let mut pen = x - hanging;
        let first = set.glyphs.len();
        if line.start == 0 {
            self.place_marker(set, (x, width), baseline);
        }
        // Where the glyphs of each shaped cluster start and end.
        let mut spans: Vec<(usize, f64, f64)> = Vec::new();
        let mut at = pen;
        for glyph in &shaped {
            spans.push((glyph.cluster, at, at + glyph.advance));
            at += glyph.advance;
        }
        let cells = self.cells(line, spans);
        for glyph in shaped {
            if self.text.as_str()[glyph.cluster..].starts_with('\t') {
                pen += glyph.advance;
                continue;
            }
            if let Some(part) = glyph.object {
                let inline = self.text.runs[glyph.run].inline.as_ref();
                set.objects.push(PlacedObject {
                    paragraph: self.paragraph,
                    run: glyph.run,
                    part,
                    line: set.lines.len(),
                    x: pen,
                    y: baseline,
                    scale: inline.map_or(1.0, |i| glyph.size / i.size),
                });
                pen += glyph.advance;
                continue;
            }
            let cluster = self.text.shown.origin(glyph.cluster);
            set.glyphs
                .push(placed(&glyph, pen, baseline, cluster, glyph.run, false));
            pen += glyph.advance;
        }
        set.lines.push(Line {
            paragraph: self.paragraph,
            rect: Rect {
                x,
                y: set.height,
                width,
                height,
            },
            baseline,
            range: self.text.shown.origin(line.start)..self.text.shown.origin(line.end),
            glyphs: first..set.glyphs.len(),
            column: 0.0..self.width,
            cells,
        });
    }

    /// The clusters of the line `line`, a range of the shown text, whose
    /// glyphs take the `spans`. A cluster the shaper joins to others, as a
    /// required ligature does, gets an equal part of their room; what is not
    /// drawn gets none.
    fn cells(&self, line: &Range<usize>, spans: Vec<(usize, f64, f64)>) -> Vec<Cell> {
        let shown = &self.text.shown;
        let (from, to) = (shown.origin(line.start), shown.origin(line.end));
        let characters: Vec<Range<usize>> = self.original[from..to]
            .grapheme_indices(true)
            .map(|(at, c)| from + at..from + at + c.len())
            .collect();
        // Each shaped cluster's start in the runs' own text, its room and
        // whether it is read from the right.
        let spans: Vec<(usize, f64, f64, bool)> = spans
            .into_iter()
            .map(|(cluster, x0, x1)| {
                let rtl = self
                    .text
                    .items
                    .iter()
                    .any(|item| item.range.contains(&cluster) && item.level.is_rtl());
                (shown.origin(cluster), x0, x1, rtl)
            })
            .collect();
        let starts: BTreeSet<usize> = spans.iter().map(|span| span.0).collect();
        // By start, so that a group finds its own without reading them all.
        let mut spans = spans;
        spans.sort_by_key(|span| span.0);
        // Characters that no shaped cluster starts inside of belong together.
        let mut groups: Vec<Vec<Range<usize>>> = Vec::new();
        for character in characters {
            match groups.last_mut() {
                Some(group) if !starts.contains(&character.start) && !self.unseen(&character) => {
                    group.push(character);
                }
                _ => groups.push(vec![character]),
            }
        }
        let mut cells = Vec::new();
        let mut end_of_last = None;
        for group in groups {
            let (Some(first), Some(last)) = (group.first(), group.last()) else {
                continue;
            };
            let held = first.start..last.end;
            let from = spans.partition_point(|span| span.0 < held.start);
            let to = spans.partition_point(|span| span.0 < held.end);
            let mine = || spans[from..to.max(from)].iter();
            let left = mine().map(|s| s.1).reduce(f64::min);
            let right = mine().map(|s| s.2).reduce(f64::max);
            let rtl = mine().next().is_some_and(|s| s.3);
            let unseen = group.iter().all(|c| self.unseen(c));
            let (left, right) = match (left, right) {
                (Some(left), Some(right)) if !unseen => (left, right),
                _ => {
                    let at = end_of_last.unwrap_or(0.0);
                    (at, at)
                }
            };
            let part = (right - left) / group.len() as f64;
            for (index, character) in group.iter().enumerate() {
                let place = if rtl { group.len() - 1 - index } else { index };
                let x0 = left + part * place as f64;
                cells.push(Cell {
                    start: character.start,
                    end: character.end,
                    x0,
                    x1: x0 + part,
                    rtl,
                });
            }
            end_of_last = Some(if rtl { left } else { right });
        }
        cells
    }

    /// Whether the character is one that is never drawn.
    fn unseen(&self, character: &Range<usize>) -> bool {
        self.original[character.clone()]
            .chars()
            .all(|c| c != '\t' && (c.is_control() || HARD_BREAKS.contains(&c) || c == SOFT_HYPHEN))
    }

    /// Adds the bullet of a first line whose text starts at `x` and is
    /// `width` wide.
    fn place_marker(&self, set: &mut TextLayout, (x, width): (f64, f64), baseline: f64) {
        let (Some(marker), Some((gap, _))) = (&self.marker, self.first_start()) else {
            return;
        };
        let left = if self.style.rtl {
            x + width + gap - marker.width
        } else {
            x - gap
        };
        if let Some((w, height)) = marker.picture {
            set.pictures.push(PictureBullet {
                paragraph: self.paragraph,
                line: set.lines.len(),
                rect: Rect {
                    x: left,
                    y: baseline - height,
                    width: w,
                    height,
                },
            });
        }
        let mut pen = left;
        for glyph in &marker.glyphs {
            set.glyphs.push(placed(glyph, pen, baseline, 0, 0, true));
            pen += glyph.advance;
        }
    }

    /// Whether the character at byte `at` of the shown text is of a script
    /// whose letters join.
    fn joins(&self, at: usize) -> bool {
        self.text
            .items
            .iter()
            .any(|item| item.range.contains(&at) && is_cursive(item.script))
    }

    /// Widens the spaces between words, and the places between Chinese and
    /// Japanese characters, before `content` by `extra` in all, and returns
    /// what was added.
    fn spread(&self, shaped: &mut [Shaped], content: usize, extra: f64) -> f64 {
        if extra <= 0.0 {
            return 0.0;
        }
        let text = self.text.as_str();
        let last = shaped
            .iter()
            .map(|glyph| glyph.cluster)
            .filter(|&at| at < content)
            .max();
        // What a tab has put at its stop stays there.
        let tab = text[..content].rfind('\t');
        let opens = |glyph: &Shaped| {
            glyph.cluster < content
                && tab.is_none_or(|tab| glyph.cluster > tab)
                && Some(glyph.cluster) != last
                && text[glyph.cluster..]
                    .chars()
                    .next()
                    .is_some_and(|c| c == ' ' || has_cjk(c.encode_utf8(&mut [0; 4])))
        };
        let mut gaps: Vec<usize> = (0..shaped.len()).filter(|&at| opens(&shaped[at])).collect();
        // A distributed line with nothing between words is spread between
        // its characters, unless their letters join.
        if gaps.is_empty() && self.style.align == Align::Distributed {
            let drawn: Vec<usize> = (0..shaped.len())
                .filter(|&at| shaped[at].cluster < content)
                .collect();
            gaps = drawn
                .windows(2)
                .filter(|pair| shaped[pair[0]].cluster != shaped[pair[1]].cluster)
                .map(|pair| pair[0])
                .filter(|&at| !self.joins(shaped[at].cluster))
                .collect();
        }
        if gaps.is_empty() {
            return 0.0;
        }
        let each = extra / gaps.len() as f64;
        for at in gaps {
            shaped[at].advance += each;
        }
        extra
    }
}

/// The glyphs of the bytes `line` of `text`, from the left.
fn shape_line(text: &Text<'_>, line: &Range<usize>) -> Result<Vec<Shaped>, TypesetError> {
    let soft = text.as_str()[line.clone()]
        .ends_with(SOFT_HYPHEN)
        .then(|| line.end - SOFT_HYPHEN.len_utf8());
    let mut glyphs = Vec::new();
    for (run, level) in visual_runs(text.directions, line) {
        let mut items: Vec<_> = text
            .items
            .iter()
            .filter(|item| item.range.start < run.end && item.range.end > run.start)
            .collect();
        if level.is_rtl() {
            items.reverse();
        }
        for item in items {
            let range = item.range.start.max(run.start)..item.range.end.min(run.end);
            let mut piece = text.shape(item, &range, level.is_rtl())?;
            if let Some(at) = soft.filter(|at| range.contains(at)) {
                let hyphen = text.hyphen(item, at)?;
                if level.is_rtl() {
                    piece.splice(0..0, hyphen);
                } else {
                    piece.extend(hyphen);
                }
            }
            glyphs.append(&mut piece);
        }
    }
    Ok(glyphs)
}
