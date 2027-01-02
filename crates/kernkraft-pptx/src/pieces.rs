// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! A shape drawn in the parts its animations move on their own: its
//! background and stretches of its text. Characters are counted through the
//! whole text with one for each line break and paragraph end, as the timing
//! tree counts them (ECMA-376 Part 1, 19.5.77).

use std::cell::RefCell;

use kernkraft_scene::{Rect, Transform};
use kernkraft_typeset::line::TextLayout;

use crate::draw::{BodyText, Canvas, Member};
use crate::{Deck, Emphasis, Origin, PptxError, SlideId, TargetPart, TextTarget};

/// One part of a shape, drawn by [`Deck::layer_part`].
#[derive(Debug, Clone, PartialEq)]
pub struct AnimationPiece {
    /// What to draw.
    pub draw: TargetPart,
    /// The animated target whose frame moves it, or none where it stands
    /// still.
    pub follows: Option<TargetPart>,
    /// Where it stands, in slide points before the shape is turned.
    pub bounds: Rect,
}

/// The characters of each paragraph, with the number of its first.
struct Text {
    paragraphs: Vec<(u32, u32)>,
}

impl Text {
    fn read(layout: &TextLayout) -> Text {
        let mut first = 0;
        let paragraphs = layout
            .texts
            .iter()
            .map(|text| {
                let length = text.chars().count() as u32;
                let found = (first, length);
                first += length + 1;
                found
            })
            .collect();
        Text { paragraphs }
    }

    /// Characters in the whole text, paragraph ends included.
    fn length(&self) -> u32 {
        self.paragraphs
            .last()
            .map_or(0, |&(first, n)| first + n + 1)
    }

    /// The number of the character at `byte` of paragraph `paragraph`.
    fn number(&self, layout: &TextLayout, paragraph: usize, byte: usize) -> Option<u32> {
        let text = layout.texts.get(paragraph)?;
        let before = text
            .get(..byte)
            .map_or_else(|| text.chars().count(), |start| start.chars().count());
        self.paragraphs
            .get(paragraph)
            .map(|&(first, _)| first + before as u32)
    }
}

/// Whether `part` takes the character `number` of paragraph `paragraph`.
fn takes(part: TargetPart, paragraph: u32, number: u32) -> bool {
    match part {
        TargetPart::Shape | TargetPart::Member(_) => true,
        TargetPart::Background => false,
        TargetPart::Paragraphs(first, last) => (first..=last).contains(&paragraph),
        TargetPart::Characters(first, last) => (first..=last).contains(&number),
    }
}

/// The byte each run of each paragraph starts at.
pub(crate) fn run_starts(text: &kernkraft_drawing::Text) -> Vec<Vec<usize>> {
    text.paragraphs
        .iter()
        .map(|p| {
            let mut at = 0;
            p.runs
                .iter()
                .map(|r| {
                    let start = at;
                    at += r.text.len();
                    start
                })
                .collect()
        })
        .collect()
}

/// `layout` with only the letters, bullets and equations `part` takes.
pub(crate) fn reveal(layout: &TextLayout, runs: &[Vec<usize>], part: TargetPart) -> TextLayout {
    if matches!(part, TargetPart::Shape | TargetPart::Member(_)) {
        return layout.clone();
    }
    let text = Text::read(layout);
    let keep = |paragraph: usize, byte: usize| {
        text.number(layout, paragraph, byte)
            .is_some_and(|number| takes(part, paragraph as u32, number))
    };
    let mut shown = layout.clone();
    shown.glyphs.clear();
    shown.lines.truncate(layout.shown);
    shown.shown = shown.lines.len();
    for line in &mut shown.lines {
        let from = shown.glyphs.len();
        let paragraph = line.paragraph;
        shown.glyphs.extend(
            layout.glyphs[line.glyphs.clone()]
                .iter()
                // A bullet belongs with the first character of its paragraph.
                .filter(|g| keep(paragraph, if g.bullet { 0 } else { g.cluster }))
                .cloned(),
        );
        line.glyphs = from..shown.glyphs.len();
        line.cells.retain(|c| keep(paragraph, c.start));
    }
    shown.pictures.retain(|p| keep(p.paragraph, 0));
    shown.objects.retain(|o| {
        let byte = runs.get(o.paragraph).and_then(|r| r.get(o.run));
        byte.is_some_and(|&b| keep(o.paragraph, b))
    });
    shown.ellipsis = 0..0;
    shown
}

/// The box round the lines `part` takes of a text, in slide points before the
/// shape is turned.
fn bounds(body: &BodyText, part: TargetPart) -> Option<Rect> {
    let layout = &body.layout;
    let text = Text::read(layout);
    let a = layout.to_box;
    let line_to_box = Transform {
        xx: a.xx,
        xy: a.xy,
        x0: a.x0,
        yx: a.yx,
        yy: a.yy,
        y0: a.y0,
    };
    let place = |x: f64, y: f64| body.map.apply(line_to_box.apply((x, y)));
    let mut found: Option<[f64; 4]> = None;
    for line in layout.lines.iter().take(layout.shown) {
        let paragraph = line.paragraph as u32;
        for cell in &line.cells {
            let taken = text
                .number(layout, line.paragraph, cell.start)
                .is_some_and(|n| takes(part, paragraph, n));
            if !taken {
                continue;
            }
            let r = line.rect;
            for (x, y) in [
                (cell.x0, r.y),
                (cell.x1, r.y),
                (cell.x0, r.y + r.height),
                (cell.x1, r.y + r.height),
            ] {
                let (x, y) = place(x, y);
                let b = found.get_or_insert([x, y, x, y]);
                *b = [b[0].min(x), b[1].min(y), b[2].max(x), b[3].max(y)];
            }
        }
    }
    found.map(|[x0, y0, x1, y1]| {
        // Letters reach past their advance: italics, accents and swashes.
        let margin = (y1 - y0).min(x1 - x0) * OVERHANG;
        Rect {
            x: x0 - margin,
            y: y0 - margin,
            width: x1 - x0 + 2.0 * margin,
            height: y1 - y0 + 2.0 * margin,
        }
    })
}

/// How far, as a share of the shorter side of its box, a piece of text is
/// given room past the advances of its letters.
const OVERHANG: f64 = 0.25;

/// The stretches `[0, length)` falls into when cut at both ends of each range.
fn cut(length: u32, ranges: &[(u32, u32)]) -> Vec<(u32, u32)> {
    let mut edges: Vec<u32> = ranges
        .iter()
        .flat_map(|&(first, last)| [first, last.saturating_add(1)])
        .filter(|&e| e < length)
        .chain([0, length])
        .collect();
    edges.sort_unstable();
    edges.dedup();
    edges.windows(2).map(|w| (w[0], w[1] - 1)).collect()
}

/// How the text of a shape is cut for the parts that animate, each stretch
/// with the narrowest target that takes it.
fn text_pieces(text: &Text, animated: &[TargetPart]) -> Vec<(TargetPart, Option<TargetPart>)> {
    let paragraphs = text.paragraphs.len() as u32;
    let by_letter = animated
        .iter()
        .any(|p| matches!(p, TargetPart::Characters(..)));
    let length = if by_letter { text.length() } else { paragraphs };
    if length == 0 {
        return Vec::new();
    }
    let span = |part: TargetPart| match part {
        TargetPart::Characters(first, last) => Some((first, last)),
        TargetPart::Paragraphs(first, last) if by_letter => {
            let from = text.paragraphs.get(first as usize)?.0;
            let to = text.paragraphs.get(last.min(paragraphs - 1) as usize)?;
            Some((from, to.0 + to.1))
        }
        TargetPart::Paragraphs(first, last) => Some((first, last)),
        _ => None,
    };
    let spans: Vec<(u32, u32, TargetPart)> = animated
        .iter()
        .filter_map(|&p| span(p).map(|(a, b)| (a, b, p)))
        .collect();
    let ranges: Vec<(u32, u32)> = spans.iter().map(|&(a, b, _)| (a, b)).collect();
    cut(length, &ranges)
        .into_iter()
        .map(|(first, last)| {
            let follows = spans
                .iter()
                .filter(|&&(a, b, _)| a <= first && last <= b)
                .min_by_key(|&&(a, b, _)| b - a)
                .map(|&(_, _, p)| p);
            let draw = if by_letter {
                TargetPart::Characters(first, last)
            } else {
                TargetPart::Paragraphs(first, last)
            };
            (draw, follows)
        })
        .collect()
}

impl Deck {
    /// The slide's top level shape `shape` drawing only `part` of itself.
    pub fn layer_part(
        &mut self,
        id: SlideId,
        shape: u32,
        part: TargetPart,
    ) -> Result<kernkraft_scene::Layer, PptxError> {
        if matches!(part, TargetPart::Shape) {
            let drawing = self.layers(id)?;
            return drawing
                .layers
                .iter()
                .find(|l| l.origin == Origin::Slide && l.shape == shape)
                .map(|l| l.scene.clone())
                .ok_or(PptxError::NoShape(shape));
        }
        // What cannot be drawn is told when the slide is drawn.
        let problems = RefCell::new(Vec::new());
        self.with_canvas(id, &problems, |canvas, slide| {
            canvas.part_layer(slide, shape, part)
        })?
        .ok_or(PptxError::NoShape(shape))
    }

    /// As [`Deck::layer_part`], with the colours and styles an emphasis
    /// effect gives it. A picture or a group takes the colours of its shapes'
    /// fills and lines.
    pub fn emphasised_layer(
        &mut self,
        id: SlideId,
        shape: u32,
        part: TargetPart,
        emphasis: &Emphasis,
    ) -> Result<kernkraft_scene::Layer, PptxError> {
        // What cannot be drawn is told when the slide is drawn.
        let problems = RefCell::new(Vec::new());
        self.with_canvas(id, &problems, |canvas, slide| {
            let canvas = Canvas {
                emphasis: Some(emphasis),
                ..*canvas
            };
            canvas.part_layer(slide, shape, part)
        })?
        .ok_or(PptxError::NoShape(shape))
    }

    /// Every shape inside the slide's groups.
    pub(crate) fn members(&mut self, id: SlideId) -> Result<Vec<Member>, PptxError> {
        // What cannot be drawn is told when the slide is drawn.
        let problems = RefCell::new(Vec::new());
        self.with_canvas(id, &problems, |canvas, slide| canvas.members(slide))
    }

    /// The parts `shape` is drawn in so that those `animated` move on their
    /// own, back to front. Empty where the shape animates only whole, and is
    /// drawn as the slide draws it.
    pub fn animation_pieces(
        &mut self,
        id: SlideId,
        shape: u32,
        animated: &[TargetPart],
    ) -> Result<Vec<AnimationPiece>, PptxError> {
        if animated.iter().all(|&p| matches!(p, TargetPart::Shape)) {
            return Ok(Vec::new());
        }
        let drawing = self.layers(id)?;
        let whole = drawing
            .layers
            .iter()
            .find(|l| l.origin == Origin::Slide && l.shape == shape)
            .map(|l| l.rect)
            .ok_or(PptxError::NoShape(shape))?;
        let body = self.body(TextTarget {
            slide: id,
            shape,
            cell: None,
        })?;
        let mut pieces = vec![AnimationPiece {
            draw: TargetPart::Background,
            follows: animated
                .contains(&TargetPart::Background)
                .then_some(TargetPart::Background),
            bounds: whole,
        }];
        if let Some(body) = body {
            let text = Text::read(&body.layout);
            for (draw, follows) in text_pieces(&text, animated) {
                // A stretch with no letters, such as a paragraph end, draws
                // nothing.
                if let Some(bounds) = bounds(&body, draw) {
                    pieces.push(AnimationPiece {
                        draw,
                        follows,
                        bounds,
                    });
                }
            }
        }
        Ok(pieces)
    }
}
