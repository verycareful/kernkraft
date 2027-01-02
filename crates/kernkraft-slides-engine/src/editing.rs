// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Editing requests. Places in text are a paragraph and an offset in UTF-16
//! code units, as JavaScript and Java count them; points are slide points
//! before the object is turned.

use std::collections::HashMap;
use std::path::PathBuf;

use kernkraft_pdf_engine::{Fields, WireError};
use kernkraft_pptx::{
    Affinity, Alignment, CapsChoice, Changed, ChartOp, ColourChoice, CommentOp, CopiedStyle,
    CustomShowOp, Deck, DesignOp, DiagramOp, EditSession, FindOptions, LineSpacing, LinkTarget,
    List, Look, Move, NewEffects, ObjectOp, Op, ParagraphChange, PptxError, RunStyle, SlideId,
    SlideOp, State, StrikeChoice, TabStop, TextOutline, TextPosition, TextRange, TextTarget,
    TimingOp,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::deck::{file_bytes, Clipboard};
use crate::{object, wire, Engine, Session};

#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Target {
    pub slide: u32,
    pub shape: u32,
    /// The row and column of a table's cell.
    pub cell: Option<[usize; 2]>,
}

#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Position {
    pub paragraph: usize,
    pub offset: usize,
}

#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Range {
    pub target: Target,
    pub from: Position,
    pub to: Position,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Colour {
    /// `RRGGBB`.
    Rgb(String),
    Theme(String),
    /// No highlight.
    None,
}

#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Caps {
    None,
    Small,
    All,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase", default)]
pub struct Style {
    pub bold: Option<bool>,
    pub italic: Option<bool>,
    pub underline: Option<bool>,
    pub strike: Option<bool>,
    pub size: Option<f64>,
    pub baseline: Option<f64>,
    pub caps: Option<Caps>,
    pub spacing: Option<f64>,
    pub colour: Option<Colour>,
    pub highlight: Option<Colour>,
    pub typeface: Option<String>,
    pub language: Option<String>,
    /// An `ST_TextUnderlineType`, in place of `underline`.
    pub underline_style: Option<String>,
    /// `none` follows the text's colour.
    pub underline_colour: Option<Colour>,
    /// In place of `strike`.
    pub strike_style: Option<StrikeChoice>,
    /// A line around each letter; the colour `none` takes it away.
    pub outline: Option<Outline>,
    pub effects: Option<NewEffects>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Outline {
    pub colour: Colour,
    /// In points.
    pub width: f64,
}

#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Align {
    Left,
    Center,
    Right,
    Justify,
    Distributed,
}

#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Spacing {
    Percent(f64),
    Points(f64),
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase", default)]
pub struct Paragraph {
    pub align: Option<Align>,
    pub level: Option<u8>,
    pub rtl: Option<bool>,
    pub margin_left: Option<f64>,
    pub indent: Option<f64>,
    pub line: Option<Spacing>,
    pub before: Option<Spacing>,
    pub after: Option<Spacing>,
    /// Tab stops in place of the paragraph's: `position` in points, `align`
    /// left, center, right or decimal.
    pub tabs: Option<Vec<TabStop>>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ListKind {
    None,
    Bullet(char),
    Numbered { scheme: String, start: u16 },
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Link {
    Url(String),
    Slide(u32),
    NextSlide,
    PreviousSlide,
    FirstSlide,
    LastSlide,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum Edit {
    InsertText {
        range: Range,
        text: String,
        #[serde(default)]
        style: Style,
    },
    DeleteText {
        range: Range,
    },
    SplitParagraph {
        target: Target,
        at: Position,
    },
    JoinParagraph {
        target: Target,
        paragraph: usize,
    },
    SetRunStyle {
        range: Range,
        style: Style,
    },
    SetParagraphStyle {
        range: Range,
        change: Paragraph,
    },
    SetList {
        range: Range,
        list: ListKind,
    },
    SetLink {
        range: Range,
        link: Option<Link>,
    },
    InsertField {
        target: Target,
        at: Position,
        field: String,
    },
    /// An equation typed in UnicodeMath, put at `at`.
    InsertEquation {
        target: Target,
        at: Position,
        linear: String,
        #[serde(default)]
        display: bool,
    },
    /// The equation that starts at `at`, typed again.
    SetEquation {
        target: Target,
        at: Position,
        linear: String,
        #[serde(default)]
        display: bool,
    },
    #[serde(rename_all = "camelCase")]
    ReplaceAll {
        query: String,
        #[serde(default)]
        match_case: bool,
        #[serde(default)]
        whole_word: bool,
        with: String,
    },
    /// Gives the range the style last copied.
    ApplyStyle {
        range: Range,
    },
    /// Changes the objects of a slide.
    Object {
        slide: u32,
        op: ObjectOp,
    },
    /// Changes the chart the frame `shape` shows: its data, kind, style or
    /// parts.
    Chart {
        slide: u32,
        shape: u32,
        op: ChartOp,
    },
    /// Changes the SmartArt the frame `shape` shows, or turns the shape into
    /// SmartArt.
    Diagram {
        slide: u32,
        shape: u32,
        op: DiagramOp,
    },
    /// Adds, answers, rewrites, resolves or takes away a slide's comments.
    Comment {
        slide: u32,
        op: CommentOp,
    },
    /// Changes a slide's animations or transition.
    Timing {
        slide: u32,
        op: TimingOp,
    },
    /// Adds, removes or changes a custom show.
    CustomShow {
        op: CustomShowOp,
    },
    /// Keeps the times of a rehearsal, `[slide, milliseconds]`.
    Rehearsed {
        timings: Vec<(u32, f64)>,
    },
    /// Changes a master, a layout or a theme.
    Design {
        op: DesignOp,
    },
    /// Changes the list of slides, or slides as a whole.
    Slides {
        op: SlideOp,
    },
    /// Puts the objects last copied on a slide, `by` points from where they
    /// were copied, or stepped aside from what stands there.
    Paste {
        slide: u32,
        #[serde(default)]
        by: Option<(f64, f64)>,
    },
    /// Puts the slides last copied at place `at`.
    PasteSlides {
        at: usize,
        look: Look,
    },
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EditRequest {
    pub handle: i64,
    pub edits: Vec<Edit>,
    /// Names the step, where the edits are one step of undo.
    pub name: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ComposeRequest {
    pub handle: i64,
    pub range: Range,
    pub text: String,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RangeRequest {
    pub handle: i64,
    pub range: Range,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PictureBulletRequest {
    pub handle: i64,
    pub range: Range,
    pub path: PathBuf,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TargetRequest {
    pub handle: i64,
    pub target: Target,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CaretRequest {
    pub handle: i64,
    pub target: Target,
    pub at: Position,
    /// Keeps to the text before the place, where the two sides stand apart.
    #[serde(default)]
    pub upstream: bool,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HitRequest {
    pub handle: i64,
    pub target: Target,
    pub x: f64,
    pub y: f64,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HitLayerRequest {
    pub handle: i64,
    pub slide: u32,
    pub layer: u64,
    pub x: f64,
    pub y: f64,
}

#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Movement {
    ClusterBack,
    ClusterForward,
    WordBack,
    WordForward,
    LineStart,
    LineEnd,
    /// Keeping to the column `caret` gave.
    LineUp(f64),
    LineDown(f64),
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MoveRequest {
    pub handle: i64,
    pub target: Target,
    pub at: Position,
    #[serde(default)]
    pub upstream: bool,
    pub movement: Movement,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct FindRequest {
    pub handle: i64,
    pub query: String,
    #[serde(default)]
    pub match_case: bool,
    #[serde(default)]
    pub whole_word: bool,
}

/// The paragraphs of the bodies a request names, read once each.
#[derive(Default)]
struct Texts(HashMap<Key, Vec<String>>);

/// A slide, a shape and a cell.
type Key = (u32, u32, Option<(usize, usize)>);

fn target(target: Target) -> TextTarget {
    TextTarget {
        slide: SlideId(target.slide),
        shape: target.shape,
        cell: target.cell.map(|[row, column]| (row, column)),
    }
}

impl Texts {
    fn paragraph(
        &mut self,
        edit: &EditSession,
        target: TextTarget,
        paragraph: usize,
    ) -> Result<&str, WireError> {
        let key = (target.slide.0, target.shape, target.cell);
        if let std::collections::hash_map::Entry::Vacant(entry) = self.0.entry(key) {
            entry.insert(edit.paragraphs(target).map_err(|e| wire(&e))?);
        }
        self.0
            .get(&key)
            .and_then(|all| all.get(paragraph))
            .map(String::as_str)
            .ok_or_else(|| WireError::new("BadPosition", "there is no such paragraph"))
    }

    /// A wire position as the engine counts it.
    fn at(
        &mut self,
        edit: &EditSession,
        target: TextTarget,
        position: Position,
    ) -> Result<TextPosition, WireError> {
        let text = self.paragraph(edit, target, position.paragraph)?;
        let mut units = 0;
        let offset = text
            .char_indices()
            .map(Some)
            .chain([None])
            .find_map(|next| {
                let (at, c) = next.map_or((text.len(), None), |(at, c)| (at, Some(c)));
                if units == position.offset {
                    return Some(at);
                }
                units += c.map_or(0, char::len_utf16);
                None
            })
            .ok_or_else(|| WireError::new("BadPosition", "there is no such place"))?;
        Ok(TextPosition {
            paragraph: position.paragraph,
            offset,
        })
    }

    fn range(&mut self, edit: &EditSession, range: Range) -> Result<TextRange, WireError> {
        let target = target(range.target);
        Ok(TextRange {
            target,
            from: self.at(edit, target, range.from)?,
            to: self.at(edit, target, range.to)?,
        })
    }

    /// A place as the application counts it.
    fn position(
        &mut self,
        edit: &EditSession,
        target: TextTarget,
        position: TextPosition,
    ) -> Result<Value, WireError> {
        let text = self.paragraph(edit, target, position.paragraph)?;
        let before = text
            .get(..position.offset)
            .ok_or_else(|| WireError::new("BadPosition", "there is no such place"))?;
        Ok(json!({
            "paragraph": position.paragraph,
            "offset": before.encode_utf16().count(),
        }))
    }
}

pub(crate) fn target_fields(target: TextTarget) -> Value {
    json!({
        "slide": target.slide.0,
        "shape": target.shape,
        "cell": target.cell.map(|(row, column)| [row, column]),
    })
}

fn colour(colour: &Colour) -> Result<Option<ColourChoice>, WireError> {
    Ok(match colour {
        Colour::Rgb(text) => Some(ColourChoice::Rgb(
            u32::from_str_radix(text, 16)
                .ok()
                .filter(|_| text.len() == 6)
                .ok_or_else(|| WireError::bad_request("a colour is six hex digits"))?,
        )),
        Colour::Theme(name) => Some(ColourChoice::Theme(name.clone())),
        Colour::None => None,
    })
}

fn style(style: &Style) -> Result<RunStyle, WireError> {
    Ok(RunStyle {
        bold: style.bold,
        italic: style.italic,
        underline: style.underline,
        strike: style.strike,
        size: style.size,
        baseline: style.baseline,
        caps: style.caps.map(|caps| match caps {
            Caps::None => CapsChoice::None,
            Caps::Small => CapsChoice::Small,
            Caps::All => CapsChoice::All,
        }),
        spacing: style.spacing,
        colour: style
            .colour
            .as_ref()
            .map(|given| {
                // Text always has a colour: "none" would change nothing.
                colour(given)?.ok_or_else(|| WireError::bad_request("text cannot have no colour"))
            })
            .transpose()?,
        highlight: style.highlight.as_ref().map(colour).transpose()?,
        typeface: style.typeface.clone(),
        language: style.language.clone(),
        underline_style: style.underline_style.clone(),
        underline_colour: style.underline_colour.as_ref().map(colour).transpose()?,
        strike_style: style.strike_style,
        outline: style
            .outline
            .as_ref()
            .map(|outline| {
                Ok::<_, WireError>(colour(&outline.colour)?.map(|colour| TextOutline {
                    colour,
                    width: outline.width,
                }))
            })
            .transpose()?,
        effects: style.effects.clone(),
    })
}

fn paragraph(change: &Paragraph) -> ParagraphChange {
    let spacing = |spacing: Spacing| match spacing {
        Spacing::Percent(value) => LineSpacing::Percent(value),
        Spacing::Points(value) => LineSpacing::Points(value),
    };
    ParagraphChange {
        align: change.align.map(|align| match align {
            Align::Left => Alignment::Left,
            Align::Center => Alignment::Center,
            Align::Right => Alignment::Right,
            Align::Justify => Alignment::Justify,
            Align::Distributed => Alignment::Distributed,
        }),
        level: change.level,
        rtl: change.rtl,
        margin_left: change.margin_left,
        indent: change.indent,
        line: change.line.map(spacing),
        before: change.before.map(spacing),
        after: change.after.map(spacing),
        tabs: change.tabs.clone(),
    }
}

fn op(
    deck: &EditSession,
    copied: Option<&CopiedStyle>,
    clipboard: &Clipboard,
    edit: &Edit,
) -> Result<Op, WireError> {
    // Read afresh for each edit: the ones before may have moved the places.
    let mut texts = Texts::default();
    Ok(match edit {
        Edit::InsertText {
            range,
            text,
            style: asked,
        } => Op::InsertText {
            range: texts.range(deck, *range)?,
            text: text.clone(),
            style: style(asked)?,
        },
        Edit::DeleteText { range } => Op::DeleteText {
            range: texts.range(deck, *range)?,
        },
        Edit::SplitParagraph { target: to, at } => Op::SplitParagraph {
            target: target(*to),
            at: texts.at(deck, target(*to), *at)?,
        },
        Edit::JoinParagraph {
            target: to,
            paragraph,
        } => Op::JoinParagraph {
            target: target(*to),
            paragraph: *paragraph,
        },
        Edit::SetRunStyle {
            range,
            style: asked,
        } => Op::SetRunStyle {
            range: texts.range(deck, *range)?,
            style: style(asked)?,
        },
        Edit::SetParagraphStyle { range, change } => Op::SetParagraphStyle {
            range: texts.range(deck, *range)?,
            change: paragraph(change),
        },
        Edit::SetList { range, list } => Op::SetList {
            range: texts.range(deck, *range)?,
            list: match list {
                ListKind::None => List::None,
                ListKind::Bullet(character) => List::Bullet(*character),
                ListKind::Numbered { scheme, start } => List::Numbered {
                    scheme: scheme.clone(),
                    start: *start,
                },
            },
        },
        Edit::SetLink { range, link } => Op::SetLink {
            range: texts.range(deck, *range)?,
            link: link.as_ref().map(|link| match link {
                Link::Url(url) => LinkTarget::Url(url.clone()),
                Link::Slide(id) => LinkTarget::Slide(SlideId(*id)),
                Link::NextSlide => LinkTarget::NextSlide,
                Link::PreviousSlide => LinkTarget::PreviousSlide,
                Link::FirstSlide => LinkTarget::FirstSlide,
                Link::LastSlide => LinkTarget::LastSlide,
            }),
        },
        Edit::InsertEquation {
            target: to,
            at,
            linear,
            display,
        } => Op::InsertEquation {
            target: target(*to),
            at: texts.at(deck, target(*to), *at)?,
            linear: linear.clone(),
            display: *display,
        },
        Edit::SetEquation {
            target: to,
            at,
            linear,
            display,
        } => Op::SetEquation {
            target: target(*to),
            at: texts.at(deck, target(*to), *at)?,
            linear: linear.clone(),
            display: *display,
        },
        Edit::InsertField {
            target: to,
            at,
            field,
        } => Op::InsertField {
            target: target(*to),
            at: texts.at(deck, target(*to), *at)?,
            field: field.clone(),
        },
        Edit::ReplaceAll {
            query,
            match_case,
            whole_word,
            with,
        } => Op::ReplaceAll {
            query: query.clone(),
            options: FindOptions {
                match_case: *match_case,
                whole_word: *whole_word,
            },
            with: with.clone(),
        },
        Edit::ApplyStyle { range } => Op::ApplyStyle {
            range: texts.range(deck, *range)?,
            style: copied
                .cloned()
                .ok_or_else(|| WireError::bad_request("no style has been copied"))?,
        },
        Edit::Object { slide, op } => Op::Object {
            slide: SlideId(*slide),
            op: op.clone(),
        },
        Edit::Chart { slide, shape, op } => Op::Chart {
            slide: SlideId(*slide),
            shape: *shape,
            op: op.clone(),
        },
        Edit::Diagram { slide, shape, op } => Op::Diagram {
            slide: SlideId(*slide),
            shape: *shape,
            op: op.clone(),
        },
        Edit::Comment { slide, op } => Op::Comment {
            slide: SlideId(*slide),
            op: op.clone(),
        },
        Edit::Timing { slide, op } => Op::Timing {
            slide: SlideId(*slide),
            op: op.clone(),
        },
        Edit::CustomShow { op } => Op::CustomShow(op.clone()),
        Edit::Rehearsed { timings } => Op::Rehearsed {
            timings: timings.iter().map(|&(s, ms)| (SlideId(s), ms)).collect(),
        },
        Edit::Design { op } => Op::Design { op: op.clone() },
        Edit::Slides { op } => Op::Slides(op.clone()),
        Edit::Paste { slide, by } => Op::Object {
            slide: SlideId(*slide),
            op: ObjectOp::Paste {
                data: clipboard
                    .objects
                    .clone()
                    .ok_or_else(|| WireError::bad_request("no objects have been copied"))?,
                by: *by,
            },
        },
        Edit::PasteSlides { at, look } => Op::Slides(SlideOp::Paste {
            at: *at,
            data: clipboard
                .slides
                .clone()
                .ok_or_else(|| WireError::bad_request("no slides have been copied"))?,
            look: *look,
        }),
    })
}

fn spacing_wire(spacing: LineSpacing) -> Value {
    match spacing {
        LineSpacing::Percent(percent) => json!({ "percent": percent }),
        LineSpacing::Points(points) => json!({ "points": points }),
    }
}

/// The deck's sections, each with its slides.
pub(crate) fn sections(deck: &Deck) -> Vec<Value> {
    deck.sections()
        .iter()
        .map(|s| {
            let slides: Vec<u32> = s.slides.iter().map(|id| id.0).collect();
            json!({ "name": s.name, "slides": slides })
        })
        .collect()
}

/// What a change answers: the layers to render again with their new
/// revisions, and where the deck and the caret stand.
pub(crate) fn changed(session: &mut Session, changed: &Changed) -> Result<Fields, WireError> {
    // A slide with no layer named is drawn again as a whole.
    let whole: Vec<u32> = changed
        .slides
        .iter()
        .filter(|s| !changed.layers.iter().any(|(slide, _)| slide == *s))
        .map(|s| s.0)
        .collect();
    if !changed.layers.is_empty() || !whole.is_empty() {
        session.revision += 1;
    }
    let revision = session.revision;
    for &slide in &whole {
        session.changed.retain(|&(of, _), _| of != slide);
        session.redrawn.insert(slide, revision);
    }
    let mut layers = Vec::new();
    for &(slide, layer) in &changed.layers {
        session.changed.insert((slide.0, layer), revision);
        layers.push(json!({ "slide": slide.0, "layer": layer, "revision": revision }));
    }
    let caret = match changed.caret {
        Some((target, at)) => {
            let mut at = Texts::default().position(&session.edit, target, at)?;
            at["target"] = target_fields(target);
            Some(at)
        }
        None => None,
    };
    let slides = changed.structure.then(|| {
        session
            .edit
            .deck()
            .slides()
            .map(|s| json!({ "id": s.id.0, "name": s.name, "hidden": s.hidden }))
            .collect::<Vec<_>>()
    });
    let deck = session.edit.deck();
    let (width, height) = deck.size();
    let mut fields = object(json!({
        "redrawn": whole,
        "design": changed.design,
        "comments": changed.comments.iter().map(|s| s.0).collect::<Vec<_>>(),
        "width": width,
        "height": height,
        "sections": sections(deck),
        "shapes": changed.shapes,
        "layers": layers,
        "slides": slides,
        "caret": caret,
        "modified": session.edit.is_modified(),
        "undo": session.edit.undo_name(),
        "redo": session.edit.redo_name(),
    }));
    if changed.skipped_fields > 0 {
        fields.insert("skippedFields".to_owned(), json!(changed.skipped_fields));
    }
    Ok(fields)
}

fn affinity(upstream: bool) -> Affinity {
    if upstream {
        Affinity::Upstream
    } else {
        Affinity::Downstream
    }
}

/// A link as `setLink` takes it, so that what is read can be given back.
fn link_wire(link: LinkTarget) -> Link {
    match link {
        LinkTarget::Url(url) => Link::Url(url),
        LinkTarget::Slide(id) => Link::Slide(id.0),
        LinkTarget::NextSlide => Link::NextSlide,
        LinkTarget::PreviousSlide => Link::PreviousSlide,
        LinkTarget::FirstSlide => Link::FirstSlide,
        LinkTarget::LastSlide => Link::LastSlide,
    }
}

fn state(state: State) -> &'static str {
    match state {
        State::Off => "off",
        State::On => "on",
        State::Mixed => "mixed",
    }
}

impl Engine {
    /// Applies the edits in order. With a name, or more than one, they are
    /// one step of undo, and all or none are made.
    pub fn edit(&self, request: EditRequest) -> Result<Fields, WireError> {
        self.idle(request.handle)?;
        // Read before the deck is taken: a paste needs what was copied.
        let clipboard = self.clipboard().clone();
        self.sessions.with(request.handle, |session| {
            let copied = session.copied.clone();
            let copied = copied.as_ref();
            let made = match (request.edits.as_slice(), &request.name) {
                ([one], None) => {
                    let op = op(&session.edit, copied, &clipboard, one)?;
                    session.edit.apply(op).map_err(|e| wire(&e))?
                }
                (edits, name) => {
                    let mut refused = None;
                    let outcome = session
                        .edit
                        .group(name.as_deref().unwrap_or("edit"), |deck| {
                            for one in edits {
                                match op(deck, copied, &clipboard, one) {
                                    Ok(next) => deck.apply(next)?,
                                    Err(error) => {
                                        refused = Some(error);
                                        return Err(PptxError::Cancelled);
                                    }
                                };
                            }
                            Ok(())
                        });
                    match (outcome, refused) {
                        (_, Some(error)) => return Err(error),
                        (outcome, None) => outcome.map_err(|e| wire(&e))?.1,
                    }
                }
            };
            changed(session, &made)
        })
    }

    pub fn undo(&self, request: crate::HandleRequest) -> Result<Fields, WireError> {
        self.idle(request.handle)?;
        self.sessions.with(request.handle, |session| {
            let made = session.edit.undo().unwrap_or_default();
            changed(session, &made)
        })
    }

    pub fn redo(&self, request: crate::HandleRequest) -> Result<Fields, WireError> {
        self.idle(request.handle)?;
        self.sessions.with(request.handle, |session| {
            let made = session.edit.redo().unwrap_or_default();
            changed(session, &made)
        })
    }

    /// An input method's text over `range`; the answer's `composing` is what
    /// it now composes.
    pub fn compose(&self, request: ComposeRequest) -> Result<Fields, WireError> {
        self.idle(request.handle)?;
        self.sessions.with(request.handle, |session| {
            let range = Texts::default().range(&session.edit, request.range)?;
            let (composing, made) = session
                .edit
                .compose(range, &request.text)
                .map_err(|e| wire(&e))?;
            let mut fields = changed(session, &made)?;
            let mut texts = Texts::default();
            let target = composing.target;
            fields.insert(
                "composing".to_owned(),
                json!({
                    "target": target_fields(target),
                    "from": texts.position(&session.edit, target, composing.from)?,
                    "to": texts.position(&session.edit, target, composing.to)?,
                }),
            );
            Ok(fields)
        })
    }

    pub fn commit(&self, request: crate::HandleRequest) -> Result<Fields, WireError> {
        self.sessions.with(request.handle, |session| {
            session.edit.commit();
            Ok(Fields::new())
        })
    }

    /// The caret's `top` and `bottom`, and its `column` for moving up and
    /// down.
    pub fn caret(&self, request: CaretRequest) -> Result<Fields, WireError> {
        self.sessions.with(request.handle, |session| {
            let to = target(request.target);
            let at = Texts::default().at(&session.edit, to, request.at)?;
            let affinity = affinity(request.upstream);
            let caret = session.edit.caret(to, at, affinity).map_err(|e| wire(&e))?;
            let column = session
                .edit
                .column(to, at, affinity)
                .map_err(|e| wire(&e))?;
            let layer = session
                .edit
                .deck()
                .layer_holding(to)
                .map_err(|e| wire(&e))?;
            Ok(object(json!({
                "layer": layer,
                "top": [caret.top.0, caret.top.1],
                "bottom": [caret.bottom.0, caret.bottom.1],
                "column": column,
            })))
        })
    }

    pub fn hit(&self, request: HitRequest) -> Result<Fields, WireError> {
        self.sessions.with(request.handle, |session| {
            let to = target(request.target);
            let (at, affinity) = session
                .edit
                .hit(to, request.x, request.y)
                .map_err(|e| wire(&e))?;
            let at = Texts::default().position(&session.edit, to, at)?;
            Ok(object(
                json!({ "at": at, "upstream": affinity == Affinity::Upstream }),
            ))
        })
    }

    /// The body of a layer, and the place in it, nearest a point: what a
    /// click on a table or a group lands in.
    pub fn hit_layer(&self, request: HitLayerRequest) -> Result<Fields, WireError> {
        self.sessions.with(request.handle, |session| {
            let (to, at, affinity) = session
                .edit
                .hit_layer(SlideId(request.slide), request.layer, request.x, request.y)
                .map_err(|e| wire(&e))?;
            let at = Texts::default().position(&session.edit, to, at)?;
            Ok(object(json!({
                "target": target_fields(to),
                "at": at,
                "upstream": affinity == Affinity::Upstream,
            })))
        })
    }

    pub fn selection(&self, request: RangeRequest) -> Result<Fields, WireError> {
        self.sessions.with(request.handle, |session| {
            let range = Texts::default().range(&session.edit, request.range)?;
            let quads: Vec<Value> = session
                .edit
                .selection(range)
                .map_err(|e| wire(&e))?
                .into_iter()
                .map(|quad| json!(quad.0.map(|(x, y)| [x, y])))
                .collect();
            Ok(object(json!({ "quads": quads })))
        })
    }

    pub fn move_caret(&self, request: MoveRequest) -> Result<Fields, WireError> {
        self.sessions.with(request.handle, |session| {
            let to = target(request.target);
            let at = Texts::default().at(&session.edit, to, request.at)?;
            let movement = match request.movement {
                Movement::ClusterBack => Move::ClusterBack,
                Movement::ClusterForward => Move::ClusterForward,
                Movement::WordBack => Move::WordBack,
                Movement::WordForward => Move::WordForward,
                Movement::LineStart => Move::LineStart,
                Movement::LineEnd => Move::LineEnd,
                Movement::LineUp(x) => Move::LineUp { x },
                Movement::LineDown(x) => Move::LineDown { x },
            };
            let (next, affinity) = session
                .edit
                .move_caret(to, at, affinity(request.upstream), movement)
                .map_err(|e| wire(&e))?;
            let at = Texts::default().position(&session.edit, to, next)?;
            Ok(object(
                json!({ "at": at, "upstream": affinity == Affinity::Upstream }),
            ))
        })
    }

    /// The paragraphs of a body, as places count them.
    pub fn paragraphs(&self, request: TargetRequest) -> Result<Fields, WireError> {
        self.sessions.with(request.handle, |session| {
            let to = target(request.target);
            let paragraphs = session.edit.paragraphs(to).map_err(|e| wire(&e))?;
            let mut equations = Vec::new();
            for (paragraph, text) in paragraphs.iter().enumerate() {
                for (offset, _) in text.match_indices('\u{fffc}') {
                    let at = TextPosition { paragraph, offset };
                    let found = session.edit.equation(to, at).map_err(|e| wire(&e))?;
                    if let Some((linear, display)) = found {
                        let offset = text.get(..offset).map_or(0, |t| t.encode_utf16().count());
                        equations.push(json!({
                            "paragraph": paragraph,
                            "offset": offset,
                            "linear": linear,
                            "display": display,
                        }));
                    }
                }
            }
            Ok(object(json!({
                "paragraphs": paragraphs,
                "equations": equations,
            })))
        })
    }

    /// The look of the selected text, for the toolbar.
    /// Gives each paragraph of the range a bullet drawn from a picture file.
    pub fn picture_bullet(&self, request: PictureBulletRequest) -> Result<Fields, WireError> {
        let data = file_bytes(&request.path, "a picture")?;
        self.idle(request.handle)?;
        self.sessions.with(request.handle, |session| {
            let range = Texts::default().range(&session.edit, request.range)?;
            let op = Op::SetList {
                range,
                list: List::Picture(data),
            };
            let made = session.edit.apply(op).map_err(|e| wire(&e))?;
            changed(session, &made)
        })
    }

    pub fn selection_style(&self, request: RangeRequest) -> Result<Fields, WireError> {
        self.sessions.with(request.handle, |session| {
            let range = Texts::default().range(&session.edit, request.range)?;
            let style = session.edit.selection_style(range).map_err(|e| wire(&e))?;
            let align = style.align.map(|align| match align {
                Alignment::Left => "left",
                Alignment::Center => "center",
                Alignment::Right => "right",
                Alignment::Justify => "justify",
                Alignment::Distributed => "distributed",
            });
            Ok(object(json!({
                "bold": state(style.bold),
                "italic": state(style.italic),
                "underline": state(style.underline),
                "strike": state(style.strike),
                "underlineStyle": style.underline_style,
                "strikeStyle": style.strike_style,
                "size": style.size,
                "typeface": style.typeface,
                "align": align,
                "level": style.level,
                "bullet": state(style.bullet),
                "numbered": state(style.numbered),
                "baseline": style.baseline,
                "tabs": style.tabs,
                "highlight": style.highlight.map(|colour| match colour {
                    None => json!("none"),
                    Some(ColourChoice::Rgb(rgb)) => json!({ "rgb": format!("{rgb:06X}") }),
                    Some(ColourChoice::Theme(name)) => json!({ "theme": name }),
                }),
                "caps": style.caps.map(|caps| match caps {
                    CapsChoice::None => "none",
                    CapsChoice::Small => "small",
                    CapsChoice::All => "all",
                }),
                "spacing": style.spacing,
                "rtl": state(style.rtl),
                "line": style.line.map(spacing_wire),
                "before": style.before.map(spacing_wire),
                "after": style.after.map(spacing_wire),
                "link": style.link.map(link_wire),
            })))
        })
    }

    /// Copies the range's style, for `applyStyle`.
    pub fn copy_style(&self, request: RangeRequest) -> Result<Fields, WireError> {
        self.sessions.with(request.handle, |session| {
            let range = Texts::default().range(&session.edit, request.range)?;
            session.copied = Some(session.edit.copy_style(range).map_err(|e| wire(&e))?);
            Ok(Fields::new())
        })
    }

    /// Every place `query` stands in the slides' own text, as ranges.
    pub fn find(&self, request: FindRequest) -> Result<Fields, WireError> {
        self.sessions.with(request.handle, |session| {
            let options = FindOptions {
                match_case: request.match_case,
                whole_word: request.whole_word,
            };
            let mut texts = Texts::default();
            let mut matches = Vec::new();
            let found = session
                .edit
                .find(&request.query, options)
                .map_err(|e| wire(&e))?;
            for range in found {
                let layer = session
                    .edit
                    .deck()
                    .layer_holding(range.target)
                    .map_err(|e| wire(&e))?;
                matches.push(json!({
                    "layer": layer,
                    "target": target_fields(range.target),
                    "from": texts.position(&session.edit, range.target, range.from)?,
                    "to": texts.position(&session.edit, range.target, range.to)?,
                }));
            }
            Ok(object(json!({ "matches": matches })))
        })
    }
}
