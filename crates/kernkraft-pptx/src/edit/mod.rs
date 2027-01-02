// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Editing an open deck. Each operation changes only what it names in the
//! slide's XML, is one step of undo, and says which layers to ask for again.

mod body;
pub(crate) mod chart;
pub(crate) mod comments;
mod controls;
pub(crate) mod design;
pub(crate) mod diagram;
mod diagram_shapes;
pub(crate) mod equation;
pub(crate) mod furniture;
mod history;
mod ink;
mod input;
mod media_edit;
mod model3d;
mod objects;
mod save;
pub(crate) mod slides;
mod style;
pub(crate) mod timing;
pub(crate) mod timing_types;
mod wrapped;

use std::collections::BTreeMap;
use std::hash::{BuildHasher, Hasher, RandomState};
use std::sync::Arc;
use std::time::{Duration, Instant};
use timing_types::{CustomShowOp, TimingOp};

use kernkraft_opc::{Name, NodeId, PartName, Relationship, Target, XmlDoc};
use kernkraft_typeset::fit::fit;
use kernkraft_typeset::frame::Autofit;

use crate::deck::{Part, SlideId};
use crate::shapes::{self, ShapeKind};
use crate::xml::{self, EMU_PER_POINT};
use crate::Deck;
use crate::PptxError;
use design::DesignOp;

use body::{Body, ItemKind, BREAK};
use history::{Change, History, Typing};

pub use comments::CommentOp;
pub use diagram::DiagramOp;
pub use input::{FindOptions, LanguageText, SelectionStyle, State, TextCaret, TextQuad};
pub use kernkraft_typeset::caret::{Affinity, Move, Position as TextPosition};
pub(crate) use objects::Inherited as InheritedThreeD;
pub use objects::{
    BevelChange, CameraChange, Cells, Depth, DepthColour, Edge, End, Guide, MergeKind, NewEffects,
    NewFill, NewGeometry, NewLine, ObjectOp, PictureChange, Shadow, Sides, StyleOptions, TableOp,
    TextAnchor, TextBoxChange, TextDirection, TextFit, ThreeDChange, Tone,
};
pub use save::{DeckKind, Question, Saved};
pub use slides::{Look, SlideOp};
pub use style::{
    Alignment, CapsChoice, ColourChoice, LineSpacing, List, ParagraphChange, RunStyle,
    StrikeChoice, TabAlignment, TabStop, TextOutline,
};

/// The action of a jump within the show (MS-OE376, `ppaction`).
macro_rules! jump {
    ($to:literal) => {
        concat!("ppaction://hlinkshowjump?jump=", $to)
    };
}

/// Letters and deletions no further apart than this are one step of undo.
const TYPING_PAUSE: Duration = Duration::from_secs(1);
/// The relationship types of links, transitional and strict (ECMA-376 Part 1,
/// 15.3).
const RELATIONSHIPS: [&str; 2] = [
    "http://schemas.openxmlformats.org/officeDocument/2006/relationships",
    "http://purl.oclc.org/ooxml/officeDocument/relationships",
];
const DRAWING: [&str; 2] = [
    "http://schemas.openxmlformats.org/drawingml/2006/main",
    "http://purl.oclc.org/ooxml/drawingml/main",
];

/// The text of a shape, or of one cell of a table, on a slide. Shapes of the
/// layout and master are not edited here.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TextTarget {
    pub slide: SlideId,
    pub shape: u32,
    pub cell: Option<(usize, usize)>,
}

/// A stretch of one body's text; the two places are alike for a caret.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TextRange {
    pub target: TextTarget,
    pub from: TextPosition,
    pub to: TextPosition,
}

impl TextRange {
    pub fn caret(target: TextTarget, at: TextPosition) -> TextRange {
        TextRange {
            target,
            from: at,
            to: at,
        }
    }

    pub fn is_caret(&self) -> bool {
        self.from == self.to
    }

    fn ordered(self) -> TextRange {
        TextRange {
            from: self.from.min(self.to),
            to: self.from.max(self.to),
            ..self
        }
    }
}

/// Where a link leads.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LinkTarget {
    Url(String),
    Slide(SlideId),
    NextSlide,
    PreviousSlide,
    FirstSlide,
    LastSlide,
}

/// The look of some text, kept to be given to other text.
#[derive(Debug, Clone)]
pub struct CopiedStyle {
    doc: XmlDoc,
    run: Option<NodeId>,
    paragraph: Option<NodeId>,
    /// The `a:blip` of a picture bullet and what its slide relates it to.
    bullet: Option<(NodeId, Relationship)>,
}

#[derive(Debug, Clone)]
pub enum Op {
    /// Changes a slide's animations or transition.
    Timing {
        slide: SlideId,
        op: TimingOp,
    },
    CustomShow(CustomShowOp),
    /// Keeps the times of a rehearsal: each slide moves on after its own.
    Rehearsed {
        timings: Vec<(SlideId, f64)>,
    },
    /// Changes a master, a layout or a theme.
    Design {
        op: DesignOp,
    },
    /// Types `text` over `range`; `"\n"` ends a paragraph and `U+000B` breaks
    /// a line. `style` is what was asked for before typing.
    InsertText {
        range: TextRange,
        text: String,
        style: RunStyle,
    },
    DeleteText {
        range: TextRange,
    },
    SplitParagraph {
        target: TextTarget,
        at: TextPosition,
    },
    /// Joins the paragraph after `paragraph` to it.
    JoinParagraph {
        target: TextTarget,
        paragraph: usize,
    },
    SetRunStyle {
        range: TextRange,
        style: RunStyle,
    },
    SetParagraphStyle {
        range: TextRange,
        change: ParagraphChange,
    },
    SetList {
        range: TextRange,
        list: List,
    },
    /// Links the text, or takes its link away.
    SetLink {
        range: TextRange,
        link: Option<LinkTarget>,
    },
    /// A slide number (`slidenum`) or a date (`datetime1` to `datetime13`).
    InsertField {
        target: TextTarget,
        at: TextPosition,
        field: String,
    },
    /// Puts the equation typed as `linear` (UnicodeMath) at `at`.
    InsertEquation {
        target: TextTarget,
        at: TextPosition,
        linear: String,
        display: bool,
    },
    /// Changes the equation that starts at `at` to what `linear` says. What
    /// of it was not edited keeps its look.
    SetEquation {
        target: TextTarget,
        at: TextPosition,
        linear: String,
        display: bool,
    },
    /// Replaces every match on every slide.
    ReplaceAll {
        query: String,
        options: FindOptions,
        with: String,
    },
    ApplyStyle {
        range: TextRange,
        style: CopiedStyle,
    },
    /// Changes the objects of a slide.
    Object {
        slide: SlideId,
        op: ObjectOp,
    },
    /// Changes the chart the frame `shape` shows.
    Chart {
        slide: SlideId,
        shape: u32,
        op: kernkraft_chart::ChartOp,
    },
    /// Changes the SmartArt the frame `shape` shows.
    Diagram {
        slide: SlideId,
        shape: u32,
        op: DiagramOp,
    },
    /// Changes the comments of a slide.
    Comment {
        slide: SlideId,
        op: CommentOp,
    },
    /// Changes the list of slides, or a slide as a whole.
    Slides(SlideOp),
}

impl Op {
    fn name(&self) -> &'static str {
        match self {
            Op::Chart { .. } => "chart",
            Op::Timing { op, .. } => op.name(),
            Op::CustomShow(op) => op.name(),
            Op::Rehearsed { .. } => "rehearse",
            Op::Design { op } => op.name(),
            Op::Diagram { op, .. } => op.name(),
            Op::InsertText { .. } => "typing",
            Op::DeleteText { .. } => "delete",
            Op::SplitParagraph { .. } => "newParagraph",
            Op::JoinParagraph { .. } => "joinParagraphs",
            Op::SetRunStyle { .. } => "textStyle",
            Op::SetParagraphStyle { .. } => "paragraphStyle",
            Op::SetList { .. } => "list",
            Op::SetLink { .. } => "link",
            Op::InsertField { .. } => "field",
            Op::InsertEquation { .. } | Op::SetEquation { .. } => "equation",
            Op::ReplaceAll { .. } => "replaceAll",
            Op::ApplyStyle { .. } => "formatPainter",
            Op::Object { op, .. } => op.name(),
            Op::Comment { op, .. } => op.name(),
            Op::Slides(op) => op.name(),
        }
    }
}

/// What an operation, an undo or a redo changed.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Changed {
    pub slides: Vec<SlideId>,
    /// The layers to draw again, each with its slide.
    pub layers: Vec<(SlideId, u64)>,
    /// Whether the list of slides reads differently.
    pub structure: bool,
    /// The slides whose comments read differently.
    pub comments: Vec<SlideId>,
    /// Whether the masters, layouts or themes read differently.
    pub design: bool,
    /// The matches a Replace all left as they were, for they are in fields.
    pub skipped_fields: usize,
    /// Where the caret goes.
    pub caret: Option<(TextTarget, TextPosition)>,
    /// The ids of objects the operation made or freed, to be selected.
    pub shapes: Vec<u32>,
}

impl Changed {
    fn layer(&mut self, slide: SlideId, layer: u64) {
        if !self.slides.contains(&slide) {
            self.slides.push(slide);
        }
        if !self.layers.contains(&(slide, layer)) {
            self.layers.push((slide, layer));
        }
    }

    /// Adds what a later change made differ.
    pub fn merge(&mut self, later: Changed) {
        for (slide, layer) in later.layers {
            self.layer(slide, layer);
        }
        self.structure |= later.structure;
        self.design |= later.design;
        for slide in later.slides {
            if !self.slides.contains(&slide) {
                self.slides.push(slide);
            }
        }
        for slide in later.comments {
            if !self.comments.contains(&slide) {
                self.comments.push(slide);
            }
        }
        self.caret = later.caret;
        self.shapes = later.shapes;
    }
}

/// Parts an operation is changing, each as it was and as it will be.
#[derive(Default)]
struct Drafts {
    parts: BTreeMap<PartName, (Arc<Part>, Part)>,
    /// The bodies whose text changed, with their top level shape.
    touched: Vec<(TextTarget, u32)>,
}

/// Where a held step began.
#[derive(Debug)]
pub struct StepMark(u64);

/// A deck being edited.
pub struct EditSession {
    deck: Deck,
    history: History,
    /// The range an input method is composing.
    composing: Option<TextRange>,
    saved: save::SavedState,
    /// Tells what was copied from this open deck from what was not.
    token: u64,
}

impl EditSession {
    pub fn new(deck: Deck) -> EditSession {
        EditSession {
            history: History::new(deck.history_budget()),
            composing: None,
            saved: save::SavedState {
                state: 0,
                password: deck.package.protection().cloned(),
                file: deck.file.clone(),
                agreed: Default::default(),
            },
            token: RandomState::new().build_hasher().finish(),
            deck,
        }
    }

    pub fn deck(&self) -> &Deck {
        &self.deck
    }

    pub fn deck_mut(&mut self) -> &mut Deck {
        &mut self.deck
    }

    /// Sets or removes the password the deck is saved with. It is no step of
    /// undo: it says how the file is written, not what the deck holds.
    pub fn set_password(&mut self, password: Option<crate::Password>) {
        self.deck.package.set_protection(password);
    }

    /// Whether the deck differs from the file it was opened from or last
    /// saved as.
    pub fn is_modified(&self) -> bool {
        self.history.state() != self.saved.state
            || self.deck.package.protection() != self.saved.password.as_ref()
    }

    pub fn undo_name(&self) -> Option<&str> {
        self.history.undo_name()
    }

    pub fn redo_name(&self) -> Option<&str> {
        self.history.redo_name()
    }

    /// The parts that have been edited, with the bytes they would be saved
    /// as.
    pub fn changed_parts(&self) -> impl Iterator<Item = (&PartName, Vec<u8>)> {
        self.deck
            .edited()
            .map(|part| (&part.name, part.doc.to_bytes()))
    }

    pub fn apply(&mut self, op: Op) -> Result<Changed, PptxError> {
        self.commit();
        self.perform(op)
    }

    /// Runs `body`, and makes one step of all it does. Where it fails,
    /// nothing of it stays.
    pub fn group<T>(
        &mut self,
        name: &str,
        body: impl FnOnce(&mut EditSession) -> Result<T, PptxError>,
    ) -> Result<(T, Changed), PptxError> {
        let mark = self.begin_step();
        match body(self) {
            Ok(value) => Ok((value, self.end_step(mark, name))),
            Err(error) => {
                self.cancel_step(mark);
                Err(error)
            }
        }
    }

    /// Holds a step open: all applied until [`EditSession::end_step`] is one
    /// step of undo, for a caller that cannot wrap its changes in
    /// [`EditSession::group`].
    pub fn begin_step(&mut self) -> StepMark {
        self.commit();
        StepMark(self.history.open_group())
    }

    /// Makes one step, named `name`, of all applied since `mark`, and gives
    /// what it changed.
    pub fn end_step(&mut self, mark: StepMark, name: &str) -> Changed {
        self.composing = None;
        self.history.close_group(mark.0, name);
        self.history
            .last_changed()
            .filter(|_| self.history.changed_since(mark.0))
            .cloned()
            .unwrap_or_default()
    }

    /// Takes back all applied since `mark`, and gives what is to be drawn
    /// again.
    pub fn cancel_step(&mut self, mark: StepMark) -> Changed {
        self.composing = None;
        let (parts, mut changed) = self.history.abandon_group(mark.0);
        for part in parts {
            changed.structure |= self.deck.put_part(part);
        }
        changed.caret = None;
        changed.shapes.clear();
        changed
    }

    pub fn undo(&mut self) -> Option<Changed> {
        self.commit();
        let step = self.history.undo()?;
        let mut changed = step.changed.clone();
        changed.caret = None;
        changed.shapes.clear();
        for (before, _) in &step.parts {
            changed.structure |= self.deck.put_part(before.clone());
        }
        Some(changed)
    }

    pub fn redo(&mut self) -> Option<Changed> {
        self.commit();
        let step = self.history.redo()?;
        let mut changed = step.changed.clone();
        for (_, after) in &step.parts {
            changed.structure |= self.deck.put_part(after.clone());
        }
        Some(changed)
    }

    /// Whether this operation goes on the last step of typing or deleting.
    fn joins(&self, op: &Op) -> bool {
        let Some(last) = self.history.typing() else {
            return false;
        };
        if last.when.elapsed() > TYPING_PAUSE {
            return false;
        }
        match op {
            Op::InsertText { range, text, .. } => {
                !last.deleting
                    && range.is_caret()
                    && range.target == last.target
                    && range.from == last.at
                    && !text.contains('\n')
            }
            Op::DeleteText { range } => {
                let range = range.ordered();
                last.deleting
                    && range.target == last.target
                    && range.from.paragraph == range.to.paragraph
                    && (range.to == last.at || range.from == last.at)
            }
            _ => false,
        }
    }

    fn typing_after(op: &Op, changed: &Changed) -> Option<Typing> {
        let (target, at, deleting) = match op {
            Op::InsertText { text, .. } if !text.contains('\n') => {
                let (target, at) = changed.caret?;
                (target, at, false)
            }
            Op::DeleteText { range } => {
                let range = range.ordered();
                if range.from.paragraph != range.to.paragraph {
                    return None;
                }
                (range.target, range.from, true)
            }
            _ => return None,
        };
        Some(Typing {
            target,
            at,
            deleting,
            when: Instant::now(),
        })
    }

    pub(super) fn perform(&mut self, op: Op) -> Result<Changed, PptxError> {
        let join = self.joins(&op);
        let mut drafts = Drafts::default();
        let mut changed = Changed::default();
        self.draft(&op, &mut drafts, &mut changed)?;
        let typing = Self::typing_after(&op, &changed);
        self.finish(op.name(), drafts, changed, typing, join)
    }

    /// Puts the drafts that differ into the deck, fits the boxes of the text
    /// that changed, and records the step.
    fn finish(
        &mut self,
        name: &str,
        drafts: Drafts,
        mut changed: Changed,
        typing: Option<Typing>,
        join: bool,
    ) -> Result<Changed, PptxError> {
        let mut parts: Vec<Change> = Vec::new();
        for (_, (before, mut draft)) in drafts.parts {
            draft.doc.sweep();
            if draft.doc.to_bytes() == before.doc.to_bytes() && draft.rels == before.rels {
                continue;
            }
            parts.push((before, Arc::new(draft)));
        }
        if parts.is_empty() {
            return Ok(Changed {
                caret: changed.caret,
                skipped_fields: changed.skipped_fields,
                ..Changed::default()
            });
        }
        for (_, after) in &parts {
            changed.structure |= self.deck.put_part(after.clone());
        }
        // What a master, a layout or a theme says shows on every page over
        // it.
        let names = parts
            .iter()
            .map(|(before, _)| before.name.clone())
            .collect();
        for page in self.deck.pages_over(&names) {
            if !changed.slides.contains(&page) {
                changed.slides.push(page);
            }
        }
        // A change with no step could not be undone, and the next save would
        // write it.
        if let Err(error) = self.fit_touched(&drafts.touched, &mut parts, &mut changed) {
            for (before, _) in &parts {
                self.deck.put_part(before.clone());
            }
            return Err(error);
        }
        self.history
            .record(name, parts, changed.clone(), typing, join);
        Ok(changed)
    }

    /// Fits what each touched text belongs to, and notes its layer.
    fn fit_touched(
        &mut self,
        touched: &[(TextTarget, u32)],
        parts: &mut [Change],
        changed: &mut Changed,
    ) -> Result<(), PptxError> {
        for &(target, top) in touched {
            let name = self.deck.slide_part(target.slide)?.clone();
            let Some(change) = parts.iter_mut().find(|(b, _)| b.name == name) else {
                continue;
            };
            if let Some(fitted) = self.fitted(target, &change.1)? {
                let mut fitted = fitted;
                fitted.doc.sweep();
                change.1 = Arc::new(fitted);
                self.deck.put_part(change.1.clone());
            }
            changed.layer(target.slide, Deck::layer_of(top));
        }
        Ok(())
    }

    /// The part with the box or the text of `target` fitted to the other,
    /// where that changes it.
    fn fitted(&mut self, target: TextTarget, part: &Part) -> Result<Option<Part>, PptxError> {
        let Some(set) = self.deck.body(target)? else {
            return Ok(None);
        };
        if set.text.body.warp.is_some() {
            return Ok(None);
        }
        match set.text.body.autofit {
            Autofit::None => Ok(None),
            old @ Autofit::Shrink { .. } => {
                let frame = set.text.body.frame(set.size.0, set.size.1);
                let new = fit(&set.text.paragraphs, &frame, self.deck.fonts())
                    .map_err(kernkraft_drawing::DrawingError::from)?;
                if new == old {
                    return Ok(None);
                }
                let mut part = part.clone();
                write_shrink(&mut part.doc, target, new)?;
                Ok(Some(part))
            }
            Autofit::Grow => {
                let grown = (
                    set.layout.size.0 - set.size.0,
                    set.layout.size.1 - set.size.1,
                );
                // Less than an EMU is rounding.
                let least = 1.0 / EMU_PER_POINT;
                if target.cell.is_some() || (grown.0.abs() < least && grown.1.abs() < least) {
                    return Ok(None);
                }
                let Some(frame) = self.deck.top_frame(target)? else {
                    return Ok(None);
                };
                let mut part = part.clone();
                grow(&mut part.doc, target.shape, frame, grown)?;
                Ok(Some(part))
            }
        }
    }

    /// The draft of a slide's part, made from the deck's where there is none.
    fn drafted<'a>(
        &self,
        drafts: &'a mut Drafts,
        slide: SlideId,
    ) -> Result<&'a mut Part, PptxError> {
        let name = self.deck.slide_part(slide)?.clone();
        if !drafts.parts.contains_key(&name) {
            let before = self.deck.part(&name)?;
            let draft = Part::clone(&before);
            drafts.parts.insert(name.clone(), (before, draft));
        }
        match drafts.parts.get_mut(&name) {
            Some((_, draft)) => Ok(draft),
            None => Err(PptxError::NoSlide(slide.0)),
        }
    }

    /// Runs `edit` on the body of `target` in its draft.
    fn on_body<R>(
        &self,
        drafts: &mut Drafts,
        target: TextTarget,
        edit: impl FnOnce(&mut Body<'_>) -> Result<R, PptxError>,
    ) -> Result<R, PptxError> {
        let fields = self.deck.fields(target.slide)?;
        let part = self.drafted(drafts, target.slide)?;
        let (node, top) = locate(&mut part.doc, target, true)?;
        let mut body = body_at(&mut part.doc, node, &fields);
        let out = edit(&mut body)?;
        if !drafts.touched.iter().any(|(t, _)| *t == target) {
            drafts.touched.push((target, top));
        }
        Ok(out)
    }

    fn draft(
        &mut self,
        op: &Op,
        drafts: &mut Drafts,
        changed: &mut Changed,
    ) -> Result<(), PptxError> {
        match op {
            Op::Timing { slide, op } => self.draft_timing(*slide, op, drafts, changed)?,
            Op::CustomShow(op) => self.draft_custom_show(op, drafts, changed)?,
            Op::Rehearsed { timings } => self.draft_rehearsed(timings, drafts, changed)?,
            Op::Slides(op) => self.draft_slides(op, drafts, changed)?,
            Op::Comment { slide, op } => self.draft_comment(drafts, changed, *slide, op)?,
            Op::Design { op } => self.draft_design(op, drafts, changed)?,
            Op::InsertText { range, text, style } => {
                let range = range.ordered();
                let text = typed(text)?;
                let end = self.on_body(drafts, range.target, |b| insert(b, range, &text, style))?;
                changed.caret = Some((range.target, end));
            }
            Op::DeleteText { range } => {
                let range = range.ordered();
                if !range.is_caret() {
                    self.on_body(drafts, range.target, |b| b.delete(range.from, range.to))?;
                }
                changed.caret = Some((range.target, range.from));
            }
            Op::SplitParagraph { target, at } => {
                self.on_body(drafts, *target, |b| {
                    b.split_paragraph(at.paragraph, at.offset)
                })?;
                let next = TextPosition {
                    paragraph: at.paragraph + 1,
                    offset: 0,
                };
                changed.caret = Some((*target, next));
            }
            Op::JoinParagraph { target, paragraph } => {
                let at = self.on_body(drafts, *target, |b| {
                    let first = b.paragraph(*paragraph)?;
                    let offset = b.text(first).len();
                    b.join(*paragraph)?;
                    Ok(TextPosition {
                        paragraph: *paragraph,
                        offset,
                    })
                })?;
                changed.caret = Some((*target, at));
            }
            Op::SetRunStyle { range, style } => {
                if !style.is_empty() {
                    let range = range.ordered();
                    self.on_body(drafts, range.target, |b| {
                        each_stretch(b, range, |b, node, end| {
                            let properties = b.run_properties(node, end)?;
                            b.write_run(properties, style)
                        })
                    })?;
                }
            }
            Op::SetParagraphStyle { range, change } => {
                let range = range.ordered();
                self.on_body(drafts, range.target, |b| {
                    for index in range.from.paragraph..=range.to.paragraph {
                        let paragraph = b.paragraph(index)?;
                        b.write_paragraph(paragraph, change)?;
                    }
                    Ok(())
                })?;
            }
            Op::SetList { range, list } => {
                let range = range.ordered();
                let hanging = self.hanging(range.target)?;
                let picture = match list {
                    List::Picture(data) => Some(self.picture(drafts, range.target.slide, data)?),
                    _ => None,
                };
                self.on_body(drafts, range.target, |b| {
                    for index in range.from.paragraph..=range.to.paragraph {
                        let paragraph = b.paragraph(index)?;
                        let hangs = hanging.get(index) == Some(&true);
                        b.write_list(paragraph, list, hangs, picture.as_deref())?;
                    }
                    Ok(())
                })?;
            }
            Op::SetLink { range, link } => self.draft_link(range.ordered(), link, drafts)?,
            Op::InsertField { target, at, field } => {
                let fields = self.deck.fields(target.slide)?;
                let value = fields(field)
                    .ok_or_else(|| PptxError::BadValue(format!("field type {field}")))?;
                let end = self.on_body(drafts, *target, |b| insert_field(b, *at, field, &value))?;
                changed.caret = Some((*target, end));
            }
            Op::InsertEquation {
                target,
                at,
                linear,
                display,
            }
            | Op::SetEquation {
                target,
                at,
                linear,
                display,
            } => {
                let replace = matches!(op, Op::SetEquation { .. });
                let end = self.on_body(drafts, *target, |b| {
                    let paragraph = b.check(*at)?;
                    b.set_equation(paragraph, at.offset, linear, *display, replace)
                })?;
                let after = TextPosition {
                    paragraph: at.paragraph,
                    offset: end,
                };
                changed.caret = Some((*target, after));
            }
            Op::ReplaceAll {
                query,
                options,
                with,
            } => {
                let with = typed(with)?;
                // From the last match back, so that the places before stay.
                let mut skipped = 0;
                for found in self.find(query, *options)?.into_iter().rev() {
                    self.on_body(drafts, found.target, |b| {
                        // A field's words are worked out anew, so replacing
                        // them would leave them fixed where they stood.
                        let paragraph = b.paragraph(found.from.paragraph)?;
                        let in_field = b.items(paragraph).iter().any(|item| {
                            item.kind == ItemKind::Field
                                && item.start < found.to.offset
                                && item.end > found.from.offset
                        });
                        if in_field {
                            skipped += 1;
                            return Ok(());
                        }
                        insert(b, found, &with, &RunStyle::default()).map(drop)
                    })?;
                }
                changed.skipped_fields = skipped;
            }
            Op::ApplyStyle { range, style } => {
                let range = range.ordered();
                // A bullet's picture is named by a relationship of the slide
                // it was copied from.
                let mut style_doc = style.doc.clone();
                if let Some((node, picture)) = &style.bullet {
                    let name = self.deck.slide_part(range.target.slide)?.clone();
                    let part = self.draft_part(drafts, &name)?;
                    let id = relate(part, picture.kind.clone(), picture.target.clone());
                    for namespace in xml::RELATIONSHIPS {
                        if style_doc.attr(*node, Some(namespace), "embed").is_some() {
                            let embed = Name {
                                namespace: Some(namespace),
                                prefix: "r",
                                local: "embed",
                            };
                            style_doc.set_attr(*node, embed, &id)?;
                        }
                    }
                }
                self.on_body(drafts, range.target, |b| {
                    apply_style(b, range, style, &style_doc)
                })?;
            }
            Op::Object { slide, op } => self.draft_object(*slide, op, drafts, changed)?,
            Op::Chart { slide, shape, op } => {
                self.draft_chart(*slide, *shape, op, drafts, changed)?;
            }
            Op::Diagram { slide, shape, op } => {
                self.draft_diagram(*slide, *shape, op, drafts, changed)?;
            }
        }
        Ok(())
    }

    fn draft_link(
        &self,
        range: TextRange,
        link: &Option<LinkTarget>,
        drafts: &mut Drafts,
    ) -> Result<(), PptxError> {
        if range.is_caret() {
            return Ok(());
        }
        let to = match link {
            Some(LinkTarget::Slide(slide)) if slide.is_design() => {
                return Err(PptxError::NoSlide(slide.0));
            }
            Some(LinkTarget::Slide(slide)) => Some(self.deck.slide_part(*slide)?.clone()),
            _ => None,
        };
        let part = self.drafted(drafts, range.target.slide)?;
        let strict = xml::is_strict(&part.doc);
        let base = RELATIONSHIPS[usize::from(strict)];
        let (relationship, action) = match link {
            None => (None, None),
            Some(LinkTarget::Url(url)) => {
                if url.is_empty() || url.chars().any(char::is_control) {
                    return Err(PptxError::BadValue("link address".to_owned()));
                }
                let kind = format!("{base}/hyperlink");
                let target = Target::External(url.clone());
                (Some(relate(part, kind, target)), None)
            }
            Some(LinkTarget::Slide(_)) => {
                let kind = format!("{base}/slide");
                let target = Target::Part(to.ok_or(PptxError::BadPosition)?);
                (
                    Some(relate(part, kind, target)),
                    Some("ppaction://hlinksldjump"),
                )
            }
            Some(LinkTarget::NextSlide) => (None, Some(jump!("nextslide"))),
            Some(LinkTarget::PreviousSlide) => (None, Some(jump!("previousslide"))),
            Some(LinkTarget::FirstSlide) => (None, Some(jump!("firstslide"))),
            Some(LinkTarget::LastSlide) => (None, Some(jump!("lastslide"))),
        };
        let linked = link.is_some();
        self.on_body(drafts, range.target, |b| {
            each_stretch(b, range, |b, node, end| {
                if end {
                    return Ok(());
                }
                let properties = b.run_properties(node, end)?;
                let order = body::run_order();
                let click = if linked {
                    let click = b.create("hlinkClick")?;
                    let id = Name {
                        namespace: Some(base),
                        prefix: "r",
                        local: "id",
                    };
                    b.doc
                        .set_attr(click, id, relationship.as_deref().unwrap_or_default())?;
                    if let Some(action) = action {
                        b.set(click, "action", action)?;
                    }
                    Some(click)
                } else {
                    None
                };
                b.place(properties, &order, "hlinkClick", click)
            })
        })
    }
}

/// Adds a relationship to the part's draft and gives its id.
fn relate(part: &mut Part, kind: String, target: Target) -> String {
    if let Some(found) = part
        .rels
        .iter()
        .find(|r| r.kind == kind && r.target == target)
    {
        return found.id.clone();
    }
    let highest = part
        .rels
        .iter()
        .filter_map(|r| r.id.strip_prefix("rId")?.parse::<u64>().ok())
        .max()
        .unwrap_or(0);
    // A file may name the highest number there is; a lower one is then free.
    let number = highest.checked_add(1).unwrap_or_else(|| {
        (1..)
            .find(|n| !part.rels.iter().any(|r| r.id == format!("rId{n}")))
            .unwrap_or(highest)
    });
    let id = format!("rId{number}");
    part.rels.push(Relationship {
        id: id.clone(),
        kind,
        target,
    });
    id
}

/// Typed or pasted text with one kind of line end, and no control character a
/// slide cannot hold.
fn typed(text: &str) -> Result<String, PptxError> {
    let text = text.replace("\r\n", "\n").replace('\r', "\n");
    // The character an equation shows as cannot be typed for one.
    let text = text.replace(kernkraft_typeset::paragraph::OBJECT, "");
    let held = |c: char| !c.is_control() || matches!(c, '\t' | '\n') || c == BREAK;
    if text.chars().all(held) {
        Ok(text)
    } else {
        Err(PptxError::BadValue("a control character".to_owned()))
    }
}

fn body_at<'a>(
    doc: &'a mut XmlDoc,
    node: NodeId,
    fields: &'a dyn Fn(&str) -> Option<String>,
) -> Body<'a> {
    let strict = xml::is_strict(doc);
    let like = xml::a_child(doc, node, "bodyPr").or_else(|| xml::a_child(doc, node, "p"));
    let (drawing, prefix) = like
        .map(|n| {
            let name = doc.name(n);
            (
                name.namespace.unwrap_or_default().to_owned(),
                name.prefix.to_owned(),
            )
        })
        .unwrap_or_else(|| (DRAWING[usize::from(strict)].to_owned(), "a".to_owned()));
    Body {
        doc,
        node,
        drawing,
        prefix,
        fields,
    }
}

/// The text body of `target` and the id of the top level shape that holds it.
/// A shape or cell without one is given one where `create` says so.
fn locate(doc: &mut XmlDoc, target: TextTarget, create: bool) -> Result<(NodeId, u32), PptxError> {
    let tree = shapes::tree(doc).ok_or(PptxError::NoShape(target.shape))?;
    let Some((shape, top)) = shapes::find(doc, tree, target.shape) else {
        return Err(if shapes::wrapped(doc, tree, target.shape) {
            PptxError::Unsupported("text of a shape that is stored twice".to_owned())
        } else {
            PptxError::NoShape(target.shape)
        });
    };
    let (holder, before, drawing) = match (target.cell, shape.kind) {
        (None, ShapeKind::Shape) => (shape.node, "extLst", false),
        (Some((row, column)), ShapeKind::Frame) => {
            let table = xml::a_child(doc, shape.node, "graphic")
                .and_then(|g| xml::a_child(doc, g, "graphicData"))
                .and_then(|d| xml::a_child(doc, d, "tbl"))
                .ok_or(PptxError::NoText(target.shape))?;
            let nth = |node: NodeId, name: &str, index: usize| {
                doc.children(node)
                    .filter(|&c| body::is_a(doc, c, name))
                    .nth(index)
            };
            let cell = nth(table, "tr", row)
                .and_then(|r| nth(r, "tc", column))
                .ok_or(PptxError::NoText(target.shape))?;
            (cell, "tcPr", true)
        }
        _ => return Err(PptxError::NoText(target.shape)),
    };
    let existing = if drawing {
        xml::a_child(doc, holder, "txBody")
    } else {
        xml::child(doc, holder, "txBody")
    };
    if let Some(body) = existing {
        return Ok((body, top));
    }
    if !create {
        return Err(PptxError::NoText(target.shape));
    }
    let strict = xml::is_strict(doc);
    let a = DRAWING[usize::from(strict)];
    let name = doc.name(holder);
    let (namespace, prefix) = (
        name.namespace.unwrap_or_default().to_owned(),
        name.prefix.to_owned(),
    );
    let body = doc.create_element(Name {
        namespace: Some(&namespace),
        prefix: &prefix,
        local: "txBody",
    })?;
    let place = doc
        .children(holder)
        .take_while(|&c| xml::local(doc, c) != before)
        .count();
    doc.insert(holder, place, body)?;
    for (at, local) in ["bodyPr", "lstStyle", "p"].into_iter().enumerate() {
        let child = doc.create_element(Name {
            namespace: Some(a),
            prefix: "a",
            local,
        })?;
        doc.insert(body, at, child)?;
    }
    Ok((body, top))
}

/// Types `text` over `range` and gives the place after it.
fn insert(
    body: &mut Body<'_>,
    range: TextRange,
    text: &str,
    style: &RunStyle,
) -> Result<TextPosition, PptxError> {
    let mut at = range.from;
    body.check(at)?;
    let mut like = None;
    if !range.is_caret() {
        // Text typed over itself changes nothing, a field included.
        if style.is_empty() && body.between(range.from, range.to)? == text {
            return Ok(range.to);
        }
        like = body.delete(range.from, range.to)?;
    }
    for (index, line) in text.split('\n').enumerate() {
        if index > 0 {
            body.split_paragraph(at.paragraph, at.offset)?;
            at = TextPosition {
                paragraph: at.paragraph + 1,
                offset: 0,
            };
            like = None;
        }
        if line.is_empty() {
            continue;
        }
        let paragraph = body.check(at)?;
        let mut properties = like;
        if !style.is_empty() {
            let (source, linked) = match like {
                Some(like) => (Some(like), true),
                None => body.style_before(paragraph, at.offset)?,
            };
            let made = match body.properties_like(source, "rPr", linked)? {
                Some(made) => made,
                None => body.create("rPr")?,
            };
            body.write_run(made, style)?;
            properties = Some(made);
        }
        body.insert_in(paragraph, at.offset, line, properties)?;
        at.offset += line.len();
    }
    Ok(at)
}

/// A GUID as a field's id writes it (`ST_Guid`), of random digits.
fn guid() -> String {
    let random = || RandomState::new().build_hasher().finish();
    let (high, low) = (random(), random());
    format!(
        "{{{:08X}-{:04X}-4{:03X}-{:04X}-{:012X}}}",
        high >> 32,
        (high >> 16) & 0xFFFF,
        high & 0x0FFF,
        0x8000 | ((low >> 48) & 0x3FFF),
        low & 0xFFFF_FFFF_FFFF
    )
}

fn insert_field(
    body: &mut Body<'_>,
    at: TextPosition,
    kind: &str,
    value: &str,
) -> Result<TextPosition, PptxError> {
    let paragraph = body.check(at)?;
    let (source, _) = body.style_before(paragraph, at.offset)?;
    let properties = body.properties_like(source, "rPr", false)?;
    let field = body.create("fld")?;
    body.set(field, "id", &guid())?;
    body.set(field, "type", kind)?;
    if let Some(properties) = properties {
        body.append(field, properties)?;
    }
    body.set_run_text(field, value)?;
    let index = body.split_at(paragraph, at.offset)?;
    body.doc.insert(paragraph, index, field)?;
    Ok(TextPosition {
        offset: at.offset + value.len(),
        ..at
    })
}

/// Calls `each` for every run, field and break the range covers, after
/// cutting runs at its ends, and for a paragraph's end where the range covers
/// it. A field is covered whole.
fn each_stretch(
    body: &mut Body<'_>,
    range: TextRange,
    mut each: impl FnMut(&mut Body<'_>, NodeId, bool) -> Result<(), PptxError>,
) -> Result<(), PptxError> {
    body.check(range.from)?;
    body.check(range.to)?;
    for index in range.from.paragraph..=range.to.paragraph {
        let paragraph = body.paragraph(index)?;
        let length = body.text(paragraph).len();
        let from = if index == range.from.paragraph {
            range.from.offset
        } else {
            0
        };
        let to = if index == range.to.paragraph {
            range.to.offset
        } else {
            length
        };
        for offset in [to, from] {
            let within = body
                .items(paragraph)
                .into_iter()
                .any(|i| i.kind == ItemKind::Run && i.start < offset && offset < i.end);
            if within {
                body.split_at(paragraph, offset)?;
            }
        }
        for item in body.items(paragraph) {
            // An equation's look is its own.
            if item.kind != ItemKind::Math && item.start < to && item.end > from {
                each(body, item.node, false)?;
            }
        }
        if length == 0 || index < range.to.paragraph {
            each(body, paragraph, true)?;
        }
    }
    Ok(())
}

fn apply_style(
    body: &mut Body<'_>,
    range: TextRange,
    style: &CopiedStyle,
    style_doc: &XmlDoc,
) -> Result<(), PptxError> {
    each_stretch(body, range, |body, node, end| {
        let name = if end { "endParaRPr" } else { "rPr" };
        let old = body.drawing_child(node, name);
        let new = match style.run {
            Some(run) => body.doc.import(style_doc, run),
            None => body.create(name)?,
        };
        body.doc.rename(new, name)?;
        // The text keeps its own link and language.
        if let Some(old) = old {
            if let Some(language) = xml::attr(body.doc, old, "lang").map(str::to_owned) {
                body.set(new, "lang", &language)?;
            }
            for link in ["hlinkClick", "hlinkMouseOver"] {
                if let Some(link) = body.drawing_child(old, link) {
                    let link = body::copy(body.doc, link);
                    let local = xml::local(body.doc, link).to_owned();
                    body.place(new, &body::run_order(), &local, Some(link))?;
                }
            }
            body.doc.remove(old)?;
        }
        if end {
            body.append(node, new)
        } else {
            Ok(body.doc.insert(node, 0, new)?)
        }
    })?;
    let Some(source) = style.paragraph else {
        return Ok(());
    };
    for index in range.from.paragraph..=range.to.paragraph {
        let paragraph = body.paragraph(index)?;
        let length = body.text(paragraph).len();
        // A paragraph's own properties go with a paragraph taken whole.
        let whole = (index > range.from.paragraph || range.from.offset == 0)
            && (index < range.to.paragraph || range.to.offset == length);
        if !whole {
            continue;
        }
        if let Some(old) = body.drawing_child(paragraph, "pPr") {
            body.doc.remove(old)?;
        }
        let new = body.doc.import(style_doc, source);
        body.doc.insert(paragraph, 0, new)?;
    }
    Ok(())
}

/// Writes what the text shrank to into the shape's own `bodyPr`.
fn write_shrink(doc: &mut XmlDoc, target: TextTarget, fit: Autofit) -> Result<(), PptxError> {
    let Autofit::Shrink {
        font_scale,
        line_reduction,
    } = fit
    else {
        return Ok(());
    };
    let (node, _) = locate(doc, target, false)?;
    let none = |_: &str| None;
    let mut body = body_at(doc, node, &none);
    let properties = match body.drawing_child(node, "bodyPr") {
        Some(found) => found,
        None => {
            let made = body.create("bodyPr")?;
            body.doc.insert(node, 0, made)?;
            made
        }
    };
    let shrink = body.create("normAutofit")?;
    // Thousandths of a percent (20.1.10.40).
    for (name, value, whole) in [
        ("fontScale", font_scale, 100.0),
        ("lnSpcReduction", line_reduction, 0.0),
    ] {
        if value != whole {
            let written = (value * 1000.0).round() as i64;
            body.set(shrink, name, &written.to_string())?;
        }
    }
    let order: [&[&str]; 5] = [
        &["prstTxWarp"],
        &["noAutofit", "normAutofit", "spAutoFit"],
        &["scene3d"],
        &["sp3d", "flatTx"],
        &["extLst"],
    ];
    body.place(properties, &order, "normAutofit", Some(shrink))
}

/// Makes the shape's box `grown` points larger, its top where it was.
fn grow(
    doc: &mut XmlDoc,
    shape: u32,
    frame: kernkraft_drawing::Frame,
    grown: (f64, f64),
) -> Result<(), PptxError> {
    let tree = shapes::tree(doc).ok_or(PptxError::NoShape(shape))?;
    let Some((found, top)) = shapes::find(doc, tree, shape) else {
        return Err(PptxError::NoShape(shape));
    };
    // A shape in a group is sized in the group's own units: it is left.
    if top != shape {
        return Ok(());
    }
    let properties = xml::child(doc, found.node, "spPr").ok_or(PptxError::NoShape(shape))?;
    let rect = frame.rect;
    let (width, height) = (rect.width + grown.0, rect.height + grown.1);
    // The middle of the new box, so that the old one's top edge, turned as it
    // stands, does not move.
    let (sin, cos) = frame.rotation.to_radians().sin_cos();
    let middle = (
        rect.x + rect.width / 2.0 - sin * grown.1 / 2.0,
        rect.y + rect.height / 2.0 + cos * grown.1 / 2.0,
    );
    let a = DRAWING[usize::from(xml::is_strict(doc))];
    let element = |doc: &mut XmlDoc, local: &str| {
        doc.create_element(Name {
            namespace: Some(a),
            prefix: "a",
            local,
        })
    };
    let xfrm = match xml::a_child(doc, properties, "xfrm") {
        Some(xfrm) => xfrm,
        None => {
            let xfrm = element(doc, "xfrm")?;
            doc.insert(properties, 0, xfrm)?;
            for (name, set, value) in [
                (
                    "rot",
                    frame.rotation != 0.0,
                    (frame.rotation * 60_000.0).round() as i64,
                ),
                ("flipH", frame.flip_horizontal, 1),
                ("flipV", frame.flip_vertical, 1),
            ] {
                if set {
                    set_value(doc, xfrm, name, value)?;
                }
            }
            xfrm
        }
    };
    let emu = |points: f64| (points * EMU_PER_POINT).round() as i64;
    for (at, local, values) in [
        (
            0,
            "off",
            [
                ("x", emu(middle.0 - width / 2.0)),
                ("y", emu(middle.1 - height / 2.0)),
            ],
        ),
        (1, "ext", [("cx", emu(width)), ("cy", emu(height))]),
    ] {
        let node = match xml::a_child(doc, xfrm, local) {
            Some(node) => node,
            None => {
                let node = element(doc, local)?;
                doc.insert(xfrm, at, node)?;
                node
            }
        };
        for (name, value) in values {
            set_value(doc, node, name, value)?;
        }
    }
    Ok(())
}

fn set_value(doc: &mut XmlDoc, node: NodeId, name: &str, value: i64) -> Result<(), PptxError> {
    let name = Name {
        namespace: None,
        prefix: "",
        local: name,
    };
    Ok(doc.set_attr(node, name, &value.to_string())?)
}
