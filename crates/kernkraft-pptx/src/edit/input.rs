// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! What an application asks while the user types: the caret, what a point is
//! over, what a selection covers, composition, finding, and the look of the
//! selected text. Points are in the layer's space: slide points, before the
//! top level object is turned.

use kernkraft_drawing::{Colour, Link, Strike, Underline, UnderlinePattern};
use kernkraft_opc::Target;
use kernkraft_scene::Transform;
use kernkraft_typeset::bullet::BulletKind;
use kernkraft_typeset::paragraph::{Align, Caps, Spacing};
use kernkraft_typeset::tabs::{Tab, TabAlign};
use unicode_segmentation::UnicodeSegmentation;

use crate::deck::{Part, SlideId};
use crate::draw::{BodyText, Placed};
use crate::shapes::{self, ShapeKind};
use crate::xml;
use crate::PptxError;

use super::style::StrikeChoice;
use super::{
    body, body_at, locate, Affinity, Alignment, CapsChoice, Changed, ColourChoice, CopiedStyle,
    EditSession, LineSpacing, LinkTarget, Move, Op, RunStyle, TabAlignment, TabStop, TextPosition,
    TextRange, TextTarget,
};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct FindOptions {
    pub match_case: bool,
    pub whole_word: bool,
}

/// Whether a property holds for all the selected text, none or some.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum State {
    Off,
    On,
    Mixed,
}

fn tab_stop(tab: Tab) -> TabStop {
    TabStop {
        position: tab.position,
        align: match tab.align {
            TabAlign::Left => TabAlignment::Left,
            TabAlign::Center => TabAlignment::Center,
            TabAlign::Right => TabAlignment::Right,
            TabAlign::Decimal => TabAlignment::Decimal,
        },
    }
}

/// The look of the selected text. `None` where it differs within it.
#[derive(Debug, Clone, PartialEq)]
pub struct SelectionStyle {
    pub bold: State,
    pub italic: State,
    pub underline: State,
    pub strike: State,
    /// The underline's `ST_TextUnderlineType` and the kind of strikeout, where
    /// all of the text has the same.
    pub underline_style: Option<String>,
    pub strike_style: Option<StrikeChoice>,
    pub size: Option<f64>,
    pub typeface: Option<String>,
    pub align: Option<Alignment>,
    pub level: Option<u8>,
    /// Whether the paragraphs are bulleted, and numbered.
    pub bullet: State,
    pub numbered: State,
    /// How far above the baseline the text stands, as a percentage of its
    /// size, where all of it stands alike.
    pub baseline: Option<f64>,
    /// The tab stops, where every paragraph has the same ones.
    pub tabs: Option<Vec<TabStop>>,
    /// The highlight, the inner `None` for none. A colour that is neither a
    /// plain sRGB nor a plain theme colour is not told.
    pub highlight: Option<Option<ColourChoice>>,
    pub caps: Option<CapsChoice>,
    /// Between characters, in points.
    pub spacing: Option<f64>,
    pub rtl: State,
    /// Between lines, and before and after a paragraph.
    pub line: Option<LineSpacing>,
    pub before: Option<LineSpacing>,
    pub after: Option<LineSpacing>,
    /// Where the selection leads: the link all of it has, or at a caret the
    /// link the caret stands in or beside.
    pub link: Option<LinkTarget>,
}

/// The caret as a segment.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TextCaret {
    pub top: (f64, f64),
    pub bottom: (f64, f64),
}

/// A box of a selection.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TextQuad(pub [(f64, f64); 4]);

fn highlight(colour: Option<&Colour>) -> Option<Option<ColourChoice>> {
    let Some(colour) = colour else {
        return Some(None);
    };
    if let Some(name) = colour.theme_name() {
        return Some(Some(ColourChoice::Theme(name.to_owned())));
    }
    let [r, g, b] = colour.plain_rgb()?;
    Some(Some(ColourChoice::Rgb(u32::from_be_bytes([0, r, g, b]))))
}

fn line_spacing(spacing: Spacing) -> LineSpacing {
    match spacing {
        Spacing::Percent(percent) => LineSpacing::Percent(percent),
        Spacing::Points(points) => LineSpacing::Points(points),
    }
}

fn state(values: impl Iterator<Item = bool>) -> State {
    let mut seen = [false; 2];
    for value in values {
        seen[usize::from(value)] = true;
    }
    match seen {
        [_, false] => State::Off,
        [false, true] => State::On,
        [true, true] => State::Mixed,
    }
}

fn same<T: PartialEq>(mut values: impl Iterator<Item = T>) -> Option<T> {
    let first = values.next()?;
    values.all(|v| v == first).then_some(first)
}

fn apply(map: &Transform, (x, y): (f64, f64)) -> (f64, f64) {
    (
        map.xx * x + map.xy * y + map.x0,
        map.yx * x + map.yy * y + map.y0,
    )
}

/// The point [`apply`] takes to `point`, where the map has one.
fn undo(map: &Transform, (x, y): (f64, f64)) -> Option<(f64, f64)> {
    let determinant = map.xx * map.yy - map.xy * map.yx;
    if determinant == 0.0 {
        return None;
    }
    let (x, y) = (x - map.x0, y - map.y0);
    Some((
        (map.yy * x - map.xy * y) / determinant,
        (map.xx * y - map.yx * x) / determinant,
    ))
}

/// The places where `query` stands in `text`, as byte ranges.
fn matches(text: &str, query: &str, options: FindOptions) -> Vec<(usize, usize)> {
    let alike =
        |a: char, b: char| a == b || (!options.match_case && a.to_lowercase().eq(b.to_lowercase()));
    let bounds: Vec<usize> = text
        .split_word_bound_indices()
        .map(|(at, _)| at)
        .chain([text.len()])
        .collect();
    let mut found = Vec::new();
    let mut from = 0;
    for (start, _) in text.char_indices() {
        if start < from {
            continue;
        }
        let mut rest = text[start..].char_indices();
        let mut end = start;
        let matched = query.chars().all(|wanted| match rest.next() {
            Some((at, c)) if alike(c, wanted) => {
                end = start + at + c.len_utf8();
                true
            }
            _ => false,
        });
        let word = !options.whole_word
            || (bounds.binary_search(&start).is_ok() && bounds.binary_search(&end).is_ok());
        if matched && end > start && word {
            found.push((start, end));
            from = end;
        }
    }
    found
}

/// Every text body of the slide, in the order of its tree.
fn targets(part: &Part, slide: SlideId) -> Vec<TextTarget> {
    let doc = &part.doc;
    let mut out = Vec::new();
    let mut trees: Vec<_> = shapes::tree(doc).into_iter().collect();
    while let Some(tree) = trees.pop() {
        let mut groups = Vec::new();
        for shape in doc
            .children(tree)
            .filter_map(|node| shapes::read(doc, node))
        {
            let target = |cell| TextTarget {
                slide,
                shape: shape.id,
                cell,
            };
            match shape.kind {
                ShapeKind::Shape => out.push(target(None)),
                ShapeKind::Group => groups.push(shape.node),
                ShapeKind::Frame => {
                    let Some(table) = xml::a_child(doc, shape.node, "graphic")
                        .and_then(|g| xml::a_child(doc, g, "graphicData"))
                        .and_then(|d| xml::a_child(doc, d, "tbl"))
                    else {
                        continue;
                    };
                    let rows = doc.children(table).filter(|&c| body::is_a(doc, c, "tr"));
                    for (row, line) in rows.enumerate() {
                        let cells = doc.children(line).filter(|&c| body::is_a(doc, c, "tc"));
                        for (column, cell) in cells.enumerate() {
                            // A covered cell of a merge is not shown.
                            let covered = ["hMerge", "vMerge"]
                                .into_iter()
                                .any(|name| xml::flag(doc, cell, name) == Some(true));
                            if !covered {
                                out.push(target(Some((row, column))));
                            }
                        }
                    }
                }
                _ => {}
            }
        }
        trees.extend(groups.into_iter().rev());
    }
    out
}

/// A paragraph of a slide's text, and the language each part of it is in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LanguageText {
    pub target: TextTarget,
    pub paragraph: usize,
    /// The text, as places count it.
    pub text: String,
    /// The bytes of the text in order, each with the tag the deck gives
    /// them, if it gives one.
    pub languages: Vec<(Option<String>, std::ops::Range<usize>)>,
}

impl EditSession {
    /// Every paragraph of a slide's own shapes and tables that has text,
    /// with its languages.
    pub fn language_texts(&mut self, slide: SlideId) -> Result<Vec<LanguageText>, PptxError> {
        let part = self.deck.part(self.deck.slide_part(slide)?)?;
        let mut found = Vec::new();
        for target in targets(&part, slide) {
            let Some(set) = self.deck.body(target)? else {
                continue;
            };
            for (paragraph, one) in set.text.paragraphs.iter().enumerate() {
                let mut text = String::new();
                let mut languages: Vec<(Option<String>, std::ops::Range<usize>)> = Vec::new();
                for run in &one.runs {
                    let from = text.len();
                    text.push_str(&run.text);
                    match languages.last_mut() {
                        Some((language, range)) if *language == run.language => {
                            range.end = text.len();
                        }
                        _ => languages.push((run.language.clone(), from..text.len())),
                    }
                }
                if !text.is_empty() {
                    found.push(LanguageText {
                        target,
                        paragraph,
                        text,
                        languages,
                    });
                }
            }
        }
        Ok(found)
    }

    /// The text of each paragraph of a body, as places count it. A shape with
    /// no body has one empty paragraph.
    pub fn paragraphs(&self, target: TextTarget) -> Result<Vec<String>, PptxError> {
        let name = self.deck.slide_part(target.slide)?;
        let part = self.deck.part(name)?;
        let mut doc = part.doc.clone();
        let (node, _) = locate(&mut doc, target, true)?;
        let fields = self.deck.fields(target.slide)?;
        let body = body_at(&mut doc, node, &fields);
        Ok(body
            .paragraphs()
            .into_iter()
            .map(|p| body.text(p))
            .collect())
    }

    /// Every place `query` stands in the text of the slides' own shapes and
    /// tables, in the order of the slides.
    pub fn find(&self, query: &str, options: FindOptions) -> Result<Vec<TextRange>, PptxError> {
        let mut found = Vec::new();
        if query.is_empty() {
            return Ok(found);
        }
        let slides: Vec<SlideId> = self.deck.slides().map(|s| s.id).collect();
        for slide in slides {
            let part = self.deck.part(self.deck.slide_part(slide)?)?;
            let mut doc = part.doc.clone();
            let fields = self.deck.fields(slide)?;
            for target in targets(&part, slide) {
                let Ok((node, _)) = locate(&mut doc, target, false) else {
                    continue;
                };
                let body = body_at(&mut doc, node, &fields);
                for (paragraph, node) in body.paragraphs().into_iter().enumerate() {
                    let text = body.text(node);
                    let place = |offset| TextPosition { paragraph, offset };
                    found.extend(matches(&text, query, options).into_iter().map(|(a, b)| {
                        TextRange {
                            target,
                            from: place(a),
                            to: place(b),
                        }
                    }));
                }
            }
        }
        Ok(found)
    }

    /// See [`crate::Deck::text_colour_at`].
    pub fn text_colour(
        &mut self,
        target: TextTarget,
        at: TextPosition,
    ) -> Result<Option<crate::ColourDetails>, PptxError> {
        self.deck.text_colour_at(target, at)
    }

    /// Puts an input method's text over `range`, and gives the range it now
    /// composes. Composing on over the same range is one step of undo.
    pub fn compose(
        &mut self,
        range: TextRange,
        text: &str,
    ) -> Result<(TextRange, Changed), PptxError> {
        let range = range.ordered();
        let goes_on = self.composing == Some(range);
        if !goes_on {
            self.commit();
        }
        let op = Op::InsertText {
            range,
            text: text.to_owned(),
            style: RunStyle::default(),
        };
        let mark = goes_on.then(|| self.history.state());
        let changed = self.perform(op)?;
        if let Some(mark) = mark.filter(|&state| state != self.history.state()) {
            self.history.join_after(mark);
        }
        let to = changed.caret.map_or(range.from, |(_, at)| at);
        let composed = TextRange { to, ..range };
        self.composing = Some(composed);
        Ok((composed, changed))
    }

    /// Ends composing: what is composed stays, as a step of its own.
    pub fn commit(&mut self) {
        if self.composing.take().is_some() {
            self.history.seal();
        }
    }

    fn set(&mut self, target: TextTarget) -> Result<BodyText, PptxError> {
        self.deck
            .body(target)?
            .ok_or(PptxError::NoText(target.shape))
    }

    pub fn caret(
        &mut self,
        target: TextTarget,
        at: TextPosition,
        affinity: Affinity,
    ) -> Result<TextCaret, PptxError> {
        let set = self.set(target)?;
        let caret = set
            .layout
            .caret(at, affinity)
            .ok_or(PptxError::BadPosition)?;
        Ok(TextCaret {
            top: apply(&set.map, caret.top),
            bottom: apply(&set.map, caret.bottom),
        })
    }

    /// The place in a body's text nearest a point of its layer.
    pub fn hit(
        &mut self,
        target: TextTarget,
        x: f64,
        y: f64,
    ) -> Result<(TextPosition, Affinity), PptxError> {
        let set = self.set(target)?;
        let (x, y) = undo(&set.map, (x, y)).ok_or(PptxError::BadPosition)?;
        set.layout.hit(x, y).ok_or(PptxError::BadPosition)
    }

    /// The body and the place in it nearest a point, among all the bodies of
    /// a layer: the cells of a table, or the shapes of a group.
    pub fn hit_layer(
        &mut self,
        slide: SlideId,
        layer: u64,
        x: f64,
        y: f64,
    ) -> Result<(TextTarget, TextPosition, Affinity), PptxError> {
        let mut nearest: Option<(f64, Placed, (f64, f64))> = None;
        for found in self.deck.layer_texts(slide, layer)? {
            let Some((bx, by)) = undo(&found.body.map, (x, y)) else {
                continue;
            };
            let (width, height) = found.body.size;
            let away = (-bx)
                .max(bx - width)
                .max(0.0)
                .hypot((-by).max(by - height).max(0.0));
            if nearest.as_ref().is_none_or(|(least, ..)| away < *least) {
                nearest = Some((away, found, (bx, by)));
            }
        }
        let (_, found, (bx, by)) = nearest.ok_or(PptxError::BadPosition)?;
        let (at, affinity) = found
            .body
            .layout
            .hit(bx, by)
            .ok_or(PptxError::BadPosition)?;
        let target = TextTarget {
            slide,
            shape: found.shape,
            cell: found.cell,
        };
        Ok((target, at, affinity))
    }

    pub fn selection(&mut self, range: TextRange) -> Result<Vec<TextQuad>, PptxError> {
        let set = self.set(range.target)?;
        Ok(set
            .layout
            .selection(range.from, range.to)
            .into_iter()
            .map(|quad| TextQuad(quad.0.map(|corner| apply(&set.map, corner))))
            .collect())
    }

    /// Where the caret goes. Going up or down, `movement` carries the column
    /// that [`EditSession::column`] gave before the first such move.
    pub fn move_caret(
        &mut self,
        target: TextTarget,
        at: TextPosition,
        affinity: Affinity,
        movement: Move,
    ) -> Result<(TextPosition, Affinity), PptxError> {
        Ok(self.set(target)?.layout.next(at, affinity, movement))
    }

    pub fn column(
        &mut self,
        target: TextTarget,
        at: TextPosition,
        affinity: Affinity,
    ) -> Result<f64, PptxError> {
        self.set(target)?
            .layout
            .column(at, affinity)
            .ok_or(PptxError::BadPosition)
    }

    /// Whether each paragraph already hangs its first line for a bullet.
    pub(super) fn hanging(&mut self, target: TextTarget) -> Result<Vec<bool>, PptxError> {
        Ok(self.deck.body(target)?.map_or_else(Vec::new, |set| {
            set.text
                .paragraphs
                .iter()
                .map(|p| p.style.indent < 0.0)
                .collect()
        }))
    }

    /// The look of the selected text; at a caret, of the text before it,
    /// which is what typing there takes.
    pub fn selection_style(&mut self, range: TextRange) -> Result<SelectionStyle, PptxError> {
        let range = range.ordered();
        let set = self.set(range.target)?;
        let mut runs = Vec::new();
        let mut paragraphs = Vec::new();
        let mut after = None;
        for index in range.from.paragraph..=range.to.paragraph {
            let paragraph = set
                .text
                .paragraphs
                .get(index)
                .ok_or(PptxError::BadPosition)?;
            paragraphs.push(&paragraph.style);
            let from = if index == range.from.paragraph {
                range.from.offset
            } else {
                0
            };
            let to = if index == range.to.paragraph {
                range.to.offset
            } else {
                usize::MAX
            };
            let mut start = 0;
            let mut before = None;
            let mut any = false;
            for (run, look) in paragraph.runs.iter().zip(&set.text.looks[index]) {
                let end = start + run.text.len();
                if range.is_caret() {
                    if start < from || before.is_none() {
                        before = Some((run, look));
                    }
                    if start <= from && from < end {
                        after = look.link.clone();
                    }
                } else if start < to && end > from {
                    runs.push((run, look));
                    any = true;
                }
                start = end;
            }
            if let Some(found) = before.filter(|_| !any) {
                runs.push(found);
            }
        }
        let bullet = |numbered: bool| {
            state(paragraphs.iter().map(|p| {
                p.bullet
                    .as_ref()
                    .is_some_and(|b| matches!(b.kind, BulletKind::Number { .. }) == numbered)
            }))
        };
        let link = match range.is_caret() {
            true => runs.iter().find_map(|(_, l)| l.link.clone()).or(after),
            false => same(runs.iter().map(|(_, l)| l.link.clone())).flatten(),
        };
        let link = match link {
            Some(link) => self.link_target(range.target.slide, &link)?,
            None => None,
        };
        Ok(SelectionStyle {
            baseline: same(runs.iter().map(|(r, _)| r.baseline)),
            link,
            bold: state(runs.iter().map(|(r, _)| r.font.bold)),
            italic: state(runs.iter().map(|(r, _)| r.font.italic)),
            underline: state(runs.iter().map(|(_, l)| l.underline != Underline::None)),
            strike: state(runs.iter().map(|(_, l)| l.strike != Strike::None)),
            underline_style: same(runs.iter().map(|(_, l)| (l.underline, l.underline_pattern)))
                .and_then(underline_name),
            strike_style: same(runs.iter().map(|(_, l)| l.strike)).map(|strike| match strike {
                Strike::None => StrikeChoice::None,
                Strike::Single => StrikeChoice::Single,
                Strike::Double => StrikeChoice::Double,
            }),
            size: same(runs.iter().map(|(r, _)| r.size)),
            typeface: same(runs.iter().map(|(r, _)| r.font.family.as_str())).map(str::to_owned),
            align: same(paragraphs.iter().map(|p| p.align)).map(|align| match align {
                Align::Left => Alignment::Left,
                Align::Center => Alignment::Center,
                Align::Right => Alignment::Right,
                Align::Justify => Alignment::Justify,
                Align::Distributed => Alignment::Distributed,
            }),
            level: same(paragraphs.iter().map(|p| p.level)),
            bullet: bullet(false),
            numbered: bullet(true),
            tabs: same(paragraphs.iter().map(|p| &p.tabs))
                .map(|tabs| tabs.iter().copied().map(tab_stop).collect()),
            highlight: same(runs.iter().map(|(_, l)| highlight(l.highlight.as_ref()))).flatten(),
            caps: same(runs.iter().map(|(r, _)| r.caps)).map(|caps| match caps {
                Caps::None => CapsChoice::None,
                Caps::Small => CapsChoice::Small,
                Caps::All => CapsChoice::All,
            }),
            spacing: same(runs.iter().map(|(r, _)| r.spacing)),
            rtl: state(paragraphs.iter().map(|p| p.rtl)),
            line: same(paragraphs.iter().map(|p| p.line)).map(line_spacing),
            before: same(paragraphs.iter().map(|p| p.before)).map(line_spacing),
            after: same(paragraphs.iter().map(|p| p.after)).map(line_spacing),
        })
    }

    /// Where a run's link leads, or `None` for one Kern cannot follow: a
    /// program, a macro, or a relationship the slide does not have.
    fn link_target(&self, slide: SlideId, link: &Link) -> Result<Option<LinkTarget>, PptxError> {
        let jump = |to: &str| {
            link.action
                .as_deref()
                .and_then(|a| a.strip_prefix("ppaction://hlinkshowjump?jump="))
                == Some(to)
        };
        if jump("nextslide") {
            return Ok(Some(LinkTarget::NextSlide));
        }
        if jump("previousslide") {
            return Ok(Some(LinkTarget::PreviousSlide));
        }
        if jump("firstslide") {
            return Ok(Some(LinkTarget::FirstSlide));
        }
        if jump("lastslide") {
            return Ok(Some(LinkTarget::LastSlide));
        }
        let part = self.deck.part(self.deck.slide_part(slide)?)?;
        let to_slide = link.action.as_deref() == Some("ppaction://hlinksldjump");
        if link.action.is_some() && !to_slide {
            return Ok(None);
        }
        Ok(part
            .rels
            .iter()
            .find(|r| r.id == link.relationship)
            .and_then(|r| match &r.target {
                Target::External(url) if !to_slide => Some(LinkTarget::Url(url.clone())),
                Target::Part(name) if to_slide => self
                    .deck
                    .slides()
                    .find(|s| self.deck.slide_part(s.id).is_ok_and(|p| p == name))
                    .map(|s| LinkTarget::Slide(s.id)),
                _ => None,
            }))
    }

    /// The own formatting of the text at the start of `range`, and of its
    /// paragraph, for the format painter.
    pub fn copy_style(&self, range: TextRange) -> Result<CopiedStyle, PptxError> {
        let range = range.ordered();
        let target = range.target;
        let part = self.deck.part(self.deck.slide_part(target.slide)?)?;
        let mut doc = part.doc.clone();
        let (node, _) = locate(&mut doc, target, true)?;
        let fields = self.deck.fields(target.slide)?;
        let mut body = body_at(&mut doc, node, &fields);
        let paragraph = body.check(range.from)?;
        let items = body.items(paragraph);
        let offset = range.from.offset;
        let item = if range.is_caret() {
            items.iter().rfind(|i| i.start < offset).or(items.first())
        } else {
            items.iter().find(|i| i.end > offset)
        };
        let source = item
            .and_then(|i| body.properties_of(i.node))
            .or_else(|| body.drawing_child(paragraph, "endParaRPr"));
        let run = body.properties_like(source, "rPr", false)?;
        // A picture fill names a relationship of its own slide.
        if let Some(fill) = run.and_then(|r| body.drawing_child(r, "blipFill")) {
            body.doc.remove(fill)?;
        }
        let paragraph = body.drawing_child(paragraph, "pPr");
        let bullet = paragraph.and_then(|properties| {
            let blip = body.drawing_child(properties, "buBlip")?;
            let blip = body.drawing_child(blip, "blip")?;
            let id = xml::RELATIONSHIPS
                .iter()
                .find_map(|ns| body.doc.attr(blip, Some(ns), "embed"))?;
            let picture = part.rels.iter().find(|r| r.id == id)?;
            Some((blip, picture.clone()))
        });
        Ok(CopiedStyle {
            doc,
            run,
            paragraph,
            bullet,
        })
    }
}

/// The `ST_TextUnderlineType` name of a line and its pattern.
fn underline_name((line, pattern): (Underline, UnderlinePattern)) -> Option<String> {
    kernkraft_drawing::UNDERLINES
        .iter()
        .find(|(_, l, p)| (*l, *p) == (line, pattern))
        .map(|(name, ..)| (*name).to_owned())
}
