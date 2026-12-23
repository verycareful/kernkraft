// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! PresentationML decks (ECMA-376 Part 1, 19): opened, and each slide turned
//! into layers of drawing steps, one for each top-level object.

mod deck;
mod draw;
mod error;
mod fields;
mod media;
mod parts;
mod shapes;
mod store;
mod xml;

use std::cell::RefCell;
use std::path::Path;
use std::sync::Arc;

use kernkraft_font::FontList;
use kernkraft_fs::Progress;
use kernkraft_opc::Package;
use kernkraft_scene::Rect;
use kernkraft_typeset::fonts::{FontSet, Replaced};

use deck::Presentation;
use media::Media;
use parts::Parts;
use store::Store;

pub use deck::{OpenOptions, Problem, Properties, Section, SlideId, SlideInfo};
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
        let at = self
            .presentation
            .slides
            .iter()
            .position(|s| s.info.id == id)
            .ok_or(PptxError::NoSlide(id.0))?;
        let limits = &self.options.limits;
        let part = deck::load(&self.package, &self.presentation.slides[at].part, limits)?;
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
        let now = self
            .options
            .now
            .unwrap_or_else(|| jiff::ZonedDateTime::now().datetime());
        let problems = RefCell::new(Vec::new());
        let canvas = draw::Canvas {
            package: &self.package,
            limits,
            presentation: &self.presentation,
            layout: &layout,
            theme: overridden.as_ref().unwrap_or(theme),
            map,
            fonts: &self.fonts,
            media: &self.media,
            now,
            slide_number: self.presentation.first_number.saturating_add(at as u32),
            problems: &problems,
        };
        let drawing = Arc::new(draw::slide(&canvas, &part)?);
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
        let slide = deck::load(&self.package, &self.slide(id)?.part, limits)?;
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
