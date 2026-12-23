// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! PresentationML decks (ECMA-376 Part 1, 19): opened, and each slide turned
//! into layers of drawing steps, one for each top-level object.

mod deck;
mod draw;
mod edit;
mod error;
mod fields;
mod media;
mod parts;
mod shapes;
mod store;
mod xml;

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Arc;

use kernkraft_font::FontList;
use kernkraft_fs::Progress;
use kernkraft_opc::{Package, PartName};
use kernkraft_scene::Rect;
use kernkraft_typeset::fonts::{FontSet, Replaced};

use deck::{Part, Presentation};
use draw::{BodyText, Canvas, Placed};
use media::Media;
use parts::Parts;
use store::Store;

pub use deck::{OpenOptions, Problem, Properties, Section, SlideId, SlideInfo};
pub use edit::{
    Affinity, Alignment, CapsChoice, Cells, Changed, ColourChoice, CopiedStyle, Depth, Edge,
    EditSession, End, FindOptions, Guide, LineSpacing, LinkTarget, List, MergeKind, Move,
    NewEffects, NewFill, NewGeometry, NewLine, ObjectOp, Op, ParagraphChange, PictureChange,
    RunStyle, SelectionStyle, Shadow, Sides, State, StyleOptions, TableOp, TextCaret, TextPosition,
    TextQuad, TextRange, TextTarget, Tone,
};
pub use error::PptxError;

/// Which part a layer's shape stands in. Shapes are numbered within their
/// part only.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Origin {
    Background,
    Master,
    Layout,
    Slide,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Background,
    Shape,
    Connector,
    Picture,
    Media,
    Group,
    Table,
    Chart,
    Diagram,
    Object,
    Other,
}

/// One top-level object, drawn where it stands but not turned: the app turns
/// and mirrors it about the middle of `rect`.
#[derive(Clone)]
pub struct Layer {
    pub scene: kernkraft_scene::Layer,
    pub origin: Origin,
    /// The shape's id within its part.
    pub shape: u32,
    pub rect: Rect,
    pub rotation: f64,
    pub flip_horizontal: bool,
    pub flip_vertical: bool,
    pub kind: Kind,
    pub name: String,
    pub alt: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct TextLine {
    pub text: String,
    /// In slide points, before the object is turned.
    pub rect: Rect,
}

/// The set lines of one shape's or table cell's text.
#[derive(Debug, Clone, PartialEq)]
pub struct ShapeText {
    pub origin: Origin,
    pub shape: u32,
    pub cell: Option<(usize, usize)>,
    pub lines: Vec<TextLine>,
}

/// A slide as drawn: the background first, then each object from the back.
#[derive(Clone)]
pub struct SlideDrawing {
    pub layers: Vec<Layer>,
    pub texts: Vec<ShapeText>,
}

/// Where PowerPoint keeps pictures.
const MEDIA: &str = "/ppt/media/";

pub struct Deck {
    package: Package,
    options: OpenOptions,
    presentation: Presentation,
    read_only: bool,
    problems: Vec<Problem>,
    fonts: Arc<FontSet>,
    parts: Parts,
    media: Media,
    store: Store,
    /// Parts as edited, which stand for those of the package.
    edited: BTreeMap<PartName, Arc<Part>>,
    /// The time date fields show.
    now: jiff::civil::DateTime,
}

impl Deck {
    /// Opens the deck at `path`. Progress is in bytes of the file, then in
    /// slides listed.
    pub fn open(
        path: &Path,
        options: &OpenOptions,
        progress: &dyn Progress,
    ) -> Result<Deck, PptxError> {
        let package = Package::open(path, &options.limits, progress)?;
        let mut problems = Vec::new();
        let presentation = deck::read(&package, &options.limits, progress, &mut problems)?;
        let embedded =
            deck::embedded_fonts(&package, &presentation, &options.limits, &mut problems);
        Ok(Deck {
            fonts: Arc::new(FontSet::new(embedded, options.fonts.clone())),
            parts: Parts::default(),
            media: Media::default(),
            store: Store::new(options.memory),
            read_only: deck::read_only(path),
            options: options.clone(),
            edited: BTreeMap::new(),
            now: options
                .now
                .unwrap_or_else(|| jiff::ZonedDateTime::now().datetime()),
            package,
            presentation,
            problems,
        })
    }

    pub fn slides(&self) -> impl ExactSizeIterator<Item = &SlideInfo> {
        self.presentation.slides.iter().map(|s| &s.info)
    }

    /// The slide's width and height in points.
    pub fn size(&self) -> (f64, f64) {
        (self.presentation.width, self.presentation.height)
    }

    pub fn sections(&self) -> &[Section] {
        &self.presentation.sections
    }

    pub fn properties(&self) -> &Properties {
        &self.presentation.properties
    }

    pub fn read_only(&self) -> bool {
        self.read_only
    }

    /// What could not be read, or is not shown as written, in all that has
    /// been asked for so far.
    pub fn problems(&self) -> &[Problem] {
        &self.problems
    }

    fn slide(&self, id: SlideId) -> Result<&deck::SlideEntry, PptxError> {
        self.presentation
            .slides
            .iter()
            .find(|s| s.info.id == id)
            .ok_or(PptxError::NoSlide(id.0))
    }

    /// The slide drawn: a layer for each top-level object, over the
    /// background. A part of a slide that cannot be drawn is left out or
    /// outlined, and [`Deck::problems`] says so.
    pub fn layers(&mut self, id: SlideId) -> Result<Arc<SlideDrawing>, PptxError> {
        if let Some(found) = self.store.get(id) {
            return Ok(found);
        }
        let problems = RefCell::new(Vec::new());
        let drawing = Arc::new(self.with_canvas(id, &problems, draw::slide)?);
        for what in problems.into_inner() {
            let problem = Problem {
                slide: Some(id),
                what,
            };
            if !self.problems.contains(&problem) {
                self.problems.push(problem);
            }
        }
        self.store.put(id, drawing.clone());
        Ok(drawing)
    }

    /// Runs `draw` with what the slide `id` is drawn with, and its part.
    fn with_canvas<R>(
        &mut self,
        id: SlideId,
        problems: &RefCell<Vec<String>>,
        draw: impl FnOnce(&Canvas<'_>, &Part) -> Result<R, PptxError>,
    ) -> Result<R, PptxError> {
        let at = self.position(id)?;
        let name = self.presentation.slides[at].part.clone();
        let part = self.part(&name)?;
        let limits = &self.options.limits;
        let layout = part
            .of_kind("/slideLayout")
            .ok_or_else(|| PptxError::Malformed {
                part: part.name.as_str().to_owned(),
                why: "it has no layout".to_owned(),
            })?;
        let layout = self.parts.layout(&self.package, layout, limits)?;
        let theme = layout.theme.as_ref().unwrap_or(&layout.master.theme);
        let overridden = parts::theme_override(&self.package, &part, theme, limits)?;
        let map = kernkraft_drawing::ColourMap::in_force(
            layout.master.map,
            layout.map,
            parts::map_override(&part)?,
        );
        let canvas = Canvas {
            package: &self.package,
            limits,
            presentation: &self.presentation,
            layout: &layout,
            theme: overridden.as_ref().unwrap_or(theme),
            map,
            fonts: &self.fonts,
            media: &self.media,
            now: self.now,
            slide_number: self.presentation.first_number.saturating_add(at as u32),
            problems,
        };
        draw(&canvas, &part)
    }

    fn position(&self, id: SlideId) -> Result<usize, PptxError> {
        self.presentation
            .slides
            .iter()
            .position(|s| s.info.id == id)
            .ok_or(PptxError::NoSlide(id.0))
    }

    /// The part as it stands: edited, or as the package has it.
    pub(crate) fn part(&self, name: &PartName) -> Result<Arc<Part>, PptxError> {
        match self.edited.get(name) {
            Some(part) => Ok(part.clone()),
            None => Ok(Arc::new(deck::load(
                &self.package,
                name,
                &self.options.limits,
            )?)),
        }
    }

    pub(crate) fn edited(&self) -> impl Iterator<Item = &Part> {
        self.edited.values().map(Arc::as_ref)
    }

    /// Puts a part in place of the one of its name, and says whether the list
    /// of slides reads differently for it.
    pub(crate) fn put_part(&mut self, part: Arc<Part>) -> bool {
        let mut renamed = false;
        for slide in &mut self.presentation.slides {
            if slide.part == part.name {
                let name = deck::title(&part.doc);
                renamed |= name != slide.info.name;
                slide.info.name = name;
                self.store.remove(slide.info.id);
            }
        }
        self.edited.insert(part.name.clone(), part);
        renamed
    }

    pub(crate) fn slide_part(&self, id: SlideId) -> Result<&PartName, PptxError> {
        Ok(&self.slide(id)?.part)
    }

    pub(crate) fn history_budget(&self) -> usize {
        self.options.history
    }

    pub(crate) fn fonts(&self) -> &FontSet {
        &self.fonts
    }

    pub(crate) fn layer_of(shape: u32) -> u64 {
        Canvas::layer_of(shape)
    }

    /// The value a field of each type shows on the slide, as it is drawn.
    pub(crate) fn fields(&self, id: SlideId) -> Result<impl Fn(&str) -> Option<String>, PptxError> {
        let number = self
            .presentation
            .first_number
            .saturating_add(self.position(id)? as u32);
        let now = self.now;
        Ok(move |kind: &str| fields::text(kind, number, now))
    }

    /// One text body of a slide, set as it is drawn.
    pub(crate) fn body(&mut self, target: TextTarget) -> Result<Option<BodyText>, PptxError> {
        // What cannot be drawn is told when the slide is drawn.
        let problems = RefCell::new(Vec::new());
        self.with_canvas(target.slide, &problems, |canvas, part| {
            canvas.body_text(part, target.shape, target.cell)
        })
    }

    /// Every text body of one top level object of a slide.
    pub(crate) fn layer_texts(
        &mut self,
        slide: SlideId,
        layer: u64,
    ) -> Result<Vec<Placed>, PptxError> {
        let problems = RefCell::new(Vec::new());
        self.with_canvas(slide, &problems, |canvas, part| {
            canvas.layer_texts(part, layer)
        })
    }

    /// Where the target's top level shape stands.
    pub(crate) fn top_frame(
        &mut self,
        target: TextTarget,
    ) -> Result<Option<kernkraft_drawing::Frame>, PptxError> {
        let problems = RefCell::new(Vec::new());
        self.with_canvas(target.slide, &problems, |canvas, part| {
            canvas.shape_frame(part, target.shape)
        })
    }

    /// How many pictures, sounds and films the deck holds.
    pub fn media_parts(&self) -> usize {
        self.package
            .parts()
            .filter(|p| p.as_str().starts_with(MEDIA))
            .count()
    }

    /// The part holding `data`: one the deck has, else a new one.
    pub(crate) fn add_media(
        &mut self,
        data: &[u8],
        extension: &str,
        content_type: &str,
    ) -> Result<PartName, PptxError> {
        let held: Vec<PartName> = self
            .package
            .parts()
            .filter(|p| p.as_str().starts_with(MEDIA))
            .cloned()
            .collect();
        for name in &held {
            if self.package.part(name)?.as_ref() == data {
                return Ok(name.clone());
            }
        }
        let mut number = held.len() + 1;
        let name = loop {
            let name = PartName::new(&format!("{MEDIA}image{number}.{extension}"))?;
            if self.package.part(&name).is_err() {
                break name;
            }
            number += 1;
        };
        self.package
            .set_part(name.clone(), content_type, data.to_vec())?;
        Ok(name)
    }

    /// The bytes the kept drawn slides and their pictures hold.
    pub fn held(&self) -> usize {
        self.store.held()
    }

    /// The fonts that stood in for others, in what has been drawn so far.
    pub fn replaced_fonts(&self) -> Vec<Replaced> {
        self.fonts.replaced()
    }

    /// Changes the installed fonts, after which each slide is set anew.
    pub fn set_fonts(&mut self, installed: Arc<FontList>) {
        let embedded = deck::embedded_fonts(
            &self.package,
            &self.presentation,
            &self.options.limits,
            &mut self.problems,
        );
        self.options.fonts = installed.clone();
        self.fonts = Arc::new(FontSet::new(embedded, installed));
        self.store.clear();
    }

    pub fn set_memory(&mut self, bytes: usize) {
        self.options.memory = bytes;
        self.store = Store::new(bytes);
    }

    /// The text of the slide's notes, empty where it has none.
    pub fn notes(&self, id: SlideId) -> Result<String, PptxError> {
        let limits = &self.options.limits;
        let slide = self.part(&self.slide(id)?.part)?;
        let Some(name) = slide.of_kind("/notesSlide") else {
            return Ok(String::new());
        };
        let notes = deck::load(&self.package, name, limits)?;
        let doc = &notes.doc;
        let Some(tree) = shapes::tree(doc) else {
            return Ok(String::new());
        };
        Ok(shapes::children(doc, tree)
            .into_iter()
            .filter(|s| s.placeholder.as_ref().is_some_and(|p| p.kind == "body"))
            .filter_map(|s| xml::child(doc, s.node, "txBody"))
            .map(|body| shapes::plain_text(doc, body))
            .collect::<Vec<_>>()
            .join("\n"))
    }
}
