// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! PresentationML decks (ECMA-376 Part 1, 19): opened, and each slide turned
//! into layers of drawing steps, one for each top-level object.

mod clips;
mod controls;
mod deck;
mod draw;
mod edit;
mod embedded;
mod emphasis;
mod error;
mod export;
mod fields;
mod frames;
mod ink;
mod media;
mod model3d;
mod morph;
mod new;
mod parts;
mod pieces;
mod shapes;
mod show;
mod store;
mod timing;
mod transition;
mod xml;

use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use kernkraft_chart::ShortDate;
use kernkraft_font::FontList;
use kernkraft_fs::FileStamp;
use kernkraft_fs::Progress;
use kernkraft_opc::{Package, PartName, Target};
use kernkraft_typeset::fonts::{FontSet, Replaced};

use deck::{Part, Presentation};
use draw::{BodyText, Canvas, Page, Placed};
use media::Media;
use parts::Parts;
use store::Store;

pub use clips::{Caption, ClipKind, ClipSource, ClipStart, MediaClip};
pub use controls::{
    control_colour, ControlAlign, ControlChange, ControlFont, ControlKind, SlideControl,
};
pub use deck::{OpenOptions, Problem, Properties, Section, SlideId, SlideInfo};
pub use draw::model3d::{ModelInfo, ModelLook, ModelShot};
pub use draw::{
    Adjustment, AxisDetails, BevelDetails, Bounds, CameraDetails, ColourDetails, ConnectorDetails,
    EffectDetails, FillDetails, GlowDetails, HandleDetails, Join, LineDetails, MergedCell,
    ObjectDetails, ObjectEntry, Paint, PointDetails, ShadowDetails, StopDetails, TableDetails,
    TextBoxDetails, ThreeDDetails,
};
pub use edit::chart::ChartData;
pub use edit::comments::{Comment, CommentOp, Reply, ThreadKind};
pub use edit::design::{DesignOp, LayoutPage, MasterPage};
pub use edit::diagram::{
    diagram_gallery, DiagramData, DiagramGallery, DiagramOp, GalleryLayout, GalleryLook,
};
pub use edit::furniture::{DateText, HeaderFooter};
pub use edit::timing::{CustomShow, EffectInfo};
pub use edit::timing_types::{
    CustomShowOp, EffectClass, EffectStart, MediaChange, NewCaption, TimingOp, TransitionChange,
};
pub use edit::{
    Affinity, Alignment, BevelChange, CameraChange, CapsChoice, Cells, Changed, ColourChoice,
    CopiedStyle, DeckKind, Depth, DepthColour, Edge, EditSession, End, FindOptions, Guide,
    LanguageText, LineSpacing, LinkTarget, List, Look, MergeKind, Move, NewEffects, NewFill,
    NewGeometry, NewLine, ObjectOp, Op, ParagraphChange, PictureChange, Question, RunStyle, Saved,
    SelectionStyle, Shadow, Sides, SlideOp, State, StepMark, StrikeChoice, StyleOptions,
    TabAlignment, TabStop, TableOp, TextAnchor, TextBoxChange, TextCaret, TextDirection, TextFit,
    TextOutline, TextPosition, TextQuad, TextRange, TextTarget, ThreeDChange, Tone,
};
pub use embedded::EmbeddedFile;
pub use emphasis::Emphasis;
pub use error::PptxError;
pub use export::{ExportOptions, Paper, PerPage, PrintLayout};
pub use frames::{PieceFrame, ShapeFrame};
pub use ink::{InkObject, InkPoint, InkStroke};
pub use kernkraft_chart::{
    AxisOf, Cell, CellEdit, ChartKind, ChartOp, ChartPart, LegendAt, NewKind, Stacking, ALL_KINDS,
};
pub use kernkraft_diagram::edit::{Item as DiagramItem, Place};
pub use kernkraft_drawing::LinearRgba;
pub use kernkraft_opc::{OpcError, Password};
pub use kernkraft_scene::{PictureFormat, Rect};
pub use morph::{Morph, MorphFrame, MorphLayer};
pub use new::{new_deck, theme_elements, themes, DeckTheme};
pub use pieces::AnimationPiece;
pub use shapes::ShapeKind;
pub use show::{Blank, Refusal, Show, ShowMove, ShowStart};
pub use timing::{
    Clip, Fired, Frame, LayerFrame, State as ShowState, Target as AnimationTarget, TargetPart,
    Timeline, Tint,
};
pub use transition::{MorphBy, Piece, Side, Transition, TransitionFrame, TransitionKind, Vertex};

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
    Ink,
    /// A 3-D model.
    Model,
    /// A label, button or other control.
    Control,
    Other,
}

/// A layout a slide can have.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LayoutInfo {
    /// Names the layout in an operation.
    pub id: String,
    pub name: String,
    /// `ST_SlideLayoutType`, such as `title` or `obj`; `cust` where unsaid.
    pub kind: String,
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
/// How the relationship from the presentation to its VBA project ends
/// (MS-OFFMACRO2).
const MACROS: &str = "/vbaProject";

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
    /// The media last read, kept for the ranges asked of it next.
    held: Option<(PartName, Arc<[u8]>)>,
    /// Parts as edited, which stand for those of the package.
    edited: BTreeMap<PartName, Arc<Part>>,
    /// An unedited page kept parsed while one export reads it shape by shape.
    parsed: Option<Arc<Part>>,
    /// The masters and layouts by their ids, `true` for a master.
    design: BTreeMap<u32, (PartName, bool)>,
    /// The time date fields show.
    now: jiff::civil::DateTime,
    /// How the system writes a date.
    short_date: Option<ShortDate>,
    /// The file read, as it was then.
    file: Option<(PathBuf, FileStamp)>,
}

impl Deck {
    /// Opens the deck at `path`. Progress is in bytes of the file, then in
    /// slides listed.
    pub fn open(
        path: &Path,
        options: &OpenOptions,
        progress: &dyn Progress,
    ) -> Result<Deck, PptxError> {
        // Taken before reading: a change while reading must not pass for what
        // was read.
        let stamp = FileStamp::of(path);
        let package =
            Package::open_with(path, options.password.as_ref(), &options.limits, progress)?;
        // A file that was read but cannot be stamped would save over any change
        // made to it from outside.
        let file = Some((path.to_owned(), stamp.map_err(OpcError::from)?));
        Deck::build(package, deck::read_only(path), file, options, progress)
    }

    /// Opens a deck that stands for no file yet, such as one made from
    /// another format: it is saved only where the user says.
    pub fn from_package(
        package: Package,
        options: &OpenOptions,
        progress: &dyn Progress,
    ) -> Result<Deck, PptxError> {
        Deck::build(package, false, None, options, progress)
    }

    fn build(
        package: Package,
        read_only: bool,
        file: Option<(PathBuf, FileStamp)>,
        options: &OpenOptions,
        progress: &dyn Progress,
    ) -> Result<Deck, PptxError> {
        let mut problems = Vec::new();
        if package.integrity_unchecked() {
            problems.push(Problem {
                slide: None,
                what: "the file holds no check of its integrity, so damage to it may go \
                       unnoticed"
                    .to_owned(),
            });
        }
        let presentation = deck::read(&package, &options.limits, progress, &mut problems)?;
        let embedded =
            deck::embedded_fonts(&package, &presentation, &options.limits, &mut problems);
        let short_date = options.short_date.as_deref().and_then(|pattern| {
            let read = ShortDate::parse(pattern);
            if read.is_none() {
                problems.push(Problem {
                    slide: None,
                    what: format!(
                        "the system's date format {pattern:?} cannot be used: \
                         chart dates are shown as the file writes them"
                    ),
                });
            }
            read
        });
        let mut deck = Deck {
            short_date,
            fonts: Arc::new(FontSet::new(embedded, options.fonts.clone())),
            parts: Parts::default(),
            media: Media::default(),
            held: None,
            store: Store::new(options.memory),
            read_only,
            file,
            options: options.clone(),
            edited: BTreeMap::new(),
            parsed: None,
            design: BTreeMap::new(),
            now: options
                .now
                .unwrap_or_else(|| jiff::ZonedDateTime::now().datetime()),
            package,
            presentation,
            problems,
        };
        deck.design = deck.design_index();
        Ok(deck)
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

    /// Whether the deck is saved protected with a password.
    pub fn protected(&self) -> bool {
        self.package.protection().is_some()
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
            self.report(id, what);
        }
        self.store.put(id, drawing.clone());
        Ok(drawing)
    }

    /// Runs `draw` with what a notes page or a handout sheet of `master` is
    /// drawn with, `page` being the notes slide where there is one.
    fn with_master_canvas<R>(
        &mut self,
        master: &PartName,
        page: Option<&Part>,
        number: u32,
        problems: &RefCell<Vec<String>>,
        draw: impl FnOnce(&Canvas<'_>) -> Result<R, PptxError>,
    ) -> Result<R, PptxError> {
        let limits = &self.options.limits;
        let layout = self
            .parts
            .master_page(&self.package, &self.edited, master, limits)?;
        let over = page.map(parts::map_override).transpose()?.flatten();
        let canvas = Canvas {
            package: &self.package,
            edited: &self.edited,
            limits,
            presentation: &self.presentation,
            layout: &layout,
            theme: &layout.master.theme,
            map: kernkraft_drawing::ColourMap::in_force(layout.master.map, None, over),
            emphasis: None,
            fonts: &self.fonts,
            media: &self.media,
            now: self.now,
            short_date: self.short_date.as_ref(),
            slide_number: number,
            page: Page::Slide,
            problems,
            part: TargetPart::Shape,
        };
        draw(&canvas)
    }

    /// Runs `draw` with what the slide `id` is drawn with, and its part.
    fn with_canvas<R>(
        &mut self,
        id: SlideId,
        problems: &RefCell<Vec<String>>,
        draw: impl FnOnce(&Canvas<'_>, &Part) -> Result<R, PptxError>,
    ) -> Result<R, PptxError> {
        let number = self.number_of(id)?;
        let name = self.slide_part(id)?.clone();
        let part = self.part(&name)?;
        let limits = &self.options.limits;
        let page = match self.design.get(&id.0) {
            Some((_, true)) => Page::Master,
            Some((_, false)) => Page::Layout,
            None => Page::Slide,
        };
        let layout = match page {
            Page::Master => self
                .parts
                .master_page(&self.package, &self.edited, &name, limits)?,
            Page::Layout => self
                .parts
                .layout(&self.package, &self.edited, &name, limits)?,
            Page::Slide => {
                let layout = part
                    .of_kind("/slideLayout")
                    .ok_or_else(|| PptxError::Malformed {
                        part: part.name.as_str().to_owned(),
                        why: "it has no layout".to_owned(),
                    })?;
                self.parts
                    .layout(&self.package, &self.edited, layout, limits)?
            }
        };
        let theme = layout.theme.as_ref().unwrap_or(&layout.master.theme);
        let overridden = parts::theme_override(&self.package, &part, theme, limits)?;
        let map = kernkraft_drawing::ColourMap::in_force(
            layout.master.map,
            layout.map,
            parts::map_override(&part)?,
        );
        let canvas = Canvas {
            package: &self.package,
            edited: &self.edited,
            limits,
            presentation: &self.presentation,
            layout: &layout,
            theme: overridden.as_ref().unwrap_or(theme),
            map,
            emphasis: None,
            fonts: &self.fonts,
            media: &self.media,
            now: self.now,
            short_date: self.short_date.as_ref(),
            slide_number: number,
            page,
            problems,
            part: TargetPart::Shape,
        };
        draw(&canvas, &part)
    }

    /// The number a slide shows, and what a field on a master or layout
    /// does.
    fn number_of(&self, id: SlideId) -> Result<u32, PptxError> {
        let first = self.presentation.first_number;
        if id.is_design() {
            return Ok(first);
        }
        Ok(first.saturating_add(self.position(id)? as u32))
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
            None => {
                if let Some(parsed) = self.parsed.as_ref().filter(|p| &p.name == name) {
                    return Ok(parsed.clone());
                }
                let mut part = deck::load(&self.package, name, &self.options.limits)?;
                // A slide is edited with its equations in place; saving
                // writes their alternate content again.
                let page = self.presentation.slides.iter().any(|s| s.part == *name)
                    || self.design.values().any(|(part, _)| part == name);
                if page {
                    edit::equation::unwrap(&mut part.doc)?;
                }
                Ok(Arc::new(part))
            }
        }
    }

    pub(crate) fn edited(&self) -> impl Iterator<Item = &Part> {
        self.edited.values().map(Arc::as_ref)
    }

    /// Puts a part in place of the one of its name, and says whether the list
    /// of slides reads differently for it.
    pub(crate) fn put_part(&mut self, part: Arc<Part>) -> bool {
        self.edited.insert(part.name.clone(), part.clone());
        if part.name == self.presentation.part.name {
            let differs = self.relist(Part::clone(&part));
            self.design = self.design_index();
            return differs;
        }
        if self
            .design
            .values()
            .any(|(name, m)| *m && *name == part.name)
        {
            self.design = self.design_index();
        }
        // A control's part names what it holds, which its slide draws.
        if self
            .package
            .content_type(&part.name)
            .is_some_and(|t| t.ends_with("activeX+xml"))
        {
            self.store.clear();
        }
        // A comment list or its authors change nothing that is drawn.
        let drawn = self
            .package
            .content_type(&part.name)
            .is_none_or(|t| !t.ends_with("comments+xml") && !t.ends_with("uthors+xml"));
        let mut renamed = false;
        let mut slide_found = false;
        for slide in &mut self.presentation.slides {
            if slide.part == part.name {
                let name = deck::title(&part.doc);
                let hidden = xml::flag(&part.doc, part.doc.root(), "show") == Some(false);
                renamed |= name != slide.info.name || hidden != slide.info.hidden;
                slide.info.name = name;
                slide.info.hidden = hidden;
                self.store.remove(slide.info.id);
                slide_found = true;
            }
        }
        // A layout or master changed: every slide over it is drawn again.
        if !slide_found && drawn {
            self.parts = Parts::default();
            self.store.clear();
        }
        renamed
    }

    /// The part of a slide, or of the master or layout an id names.
    pub(crate) fn slide_part(&self, id: SlideId) -> Result<&PartName, PptxError> {
        if id.is_design() {
            return match self.design.get(&id.0) {
                Some((name, _)) => Ok(name),
                None => Err(PptxError::NoSlide(id.0)),
            };
        }
        Ok(&self.slide(id)?.part)
    }

    pub(crate) fn history_budget(&self) -> usize {
        self.options.history
    }

    /// Adds `what` to the problems told of the slide `id`.
    pub(crate) fn report(&mut self, id: SlideId, what: String) {
        let problem = Problem {
            slide: Some(id),
            what,
        };
        if !self.problems.contains(&problem) {
            self.problems.push(problem);
        }
    }

    /// A diagram's drawing part as Kern lays it out on the slide `id`.
    pub(crate) fn lay_out_diagram(
        &mut self,
        id: SlideId,
        model: &deck::Part,
        parts: &draw::DiagramParts<'_>,
        size: kernkraft_drawing::Frame,
    ) -> Result<Result<deck::Part, kernkraft_diagram::DiagramError>, PptxError> {
        // What cannot be drawn is told when the slide is drawn.
        let problems = RefCell::new(Vec::new());
        self.with_canvas(id, &problems, |canvas, _| {
            canvas.lay_out(model, parts, size)
        })
    }

    pub(crate) fn fonts(&self) -> &FontSet {
        &self.fonts
    }

    pub(crate) fn layer_of(shape: u32) -> u64 {
        Canvas::layer_of(shape)
    }

    /// The value a field of each type shows on the slide, as it is drawn.
    pub(crate) fn fields(&self, id: SlideId) -> Result<impl Fn(&str) -> Option<String>, PptxError> {
        let number = self.number_of(id)?;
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

    /// Every object of a slide, hidden ones and those inside groups
    /// included.
    pub fn objects(&self, id: SlideId) -> Result<Vec<ObjectEntry>, PptxError> {
        Ok(draw::objects(&*self.part(self.slide_part(id)?)?))
    }

    /// What one object of a slide shows.
    pub fn object_details(&mut self, id: SlideId, shape: u32) -> Result<ObjectDetails, PptxError> {
        let problems = RefCell::new(Vec::new());
        self.with_canvas(id, &problems, |canvas, part| canvas.details(part, shape))
    }

    /// The id of the layer that holds the target's shape, which is its top
    /// level object: a shape in a group is drawn in the group's layer.
    pub fn layer_holding(&self, target: TextTarget) -> Result<u64, PptxError> {
        let part = self.part(self.slide_part(target.slide)?)?;
        let tree = shapes::tree(&part.doc).ok_or(PptxError::BadPosition)?;
        let (_, top) =
            shapes::find(&part.doc, tree, target.shape).ok_or(PptxError::NoShape(target.shape))?;
        Ok(Deck::layer_of(top))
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
    /// The 3-D settings the slide's placeholders take from their layout or
    /// master, by shape id.
    pub(crate) fn inherited_three_d(
        &mut self,
        slide: SlideId,
    ) -> Result<HashMap<u32, edit::InheritedThreeD>, PptxError> {
        let problems = RefCell::new(Vec::new());
        self.with_canvas(slide, &problems, |canvas, part| {
            Ok(canvas.inherited_three_d(part))
        })
    }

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
        self.add_part("image", data, extension, content_type)
    }

    /// Keeps bytes as a media part of the deck, named after `base`; the same
    /// bytes kept already are the one part.
    pub(crate) fn add_part(
        &mut self,
        base: &str,
        data: &[u8],
        extension: &str,
        content_type: &str,
    ) -> Result<PartName, PptxError> {
        self.add_part_in(MEDIA, base, data, extension, content_type)
    }

    /// Whether one more part of `size` bytes keeps the package within what it
    /// can be read back with: a save that is refused later takes everything
    /// since the part was added with it.
    fn fits(&self, size: u64) -> Result<(), PptxError> {
        let limits = &self.options.limits;
        let mut entries = 1u64;
        let mut total = size;
        for part in self.package.parts() {
            entries += 1;
            total = total.saturating_add(self.package.part_size(part).unwrap_or(0));
        }
        let what = if size > limits.max_part {
            "part size"
        } else if total > limits.max_total {
            "total size"
        } else if entries > u64::from(limits.max_entries) {
            "entry count"
        } else {
            return Ok(());
        };
        Err(PptxError::Package(OpcError::TooLarge { what }))
    }

    /// As [`Deck::add_part`], in the folder `folder`.
    pub(crate) fn add_part_in(
        &mut self,
        folder: &str,
        base: &str,
        data: &[u8],
        extension: &str,
        content_type: &str,
    ) -> Result<PartName, PptxError> {
        let held: Vec<PartName> = self
            .package
            .parts()
            .filter(|p| p.as_str().starts_with(folder))
            .cloned()
            .collect();
        let size = u64::try_from(data.len()).unwrap_or(u64::MAX);
        for name in &held {
            // Sizes first: comparing bytes unpacks the part.
            if self.package.part_size(name) == Some(size)
                && self.package.part(name)?.as_ref() == data
            {
                return Ok(name.clone());
            }
        }
        self.fits(size)?;
        let mut number = held.len() + 1;
        let name = loop {
            let name = PartName::new(&format!("{folder}{base}{number}.{extension}"))?;
            if self.package.part(&name).is_err() {
                break name;
            }
            number += 1;
        };
        self.package
            .set_part(name.clone(), content_type, data.to_vec())?;
        Ok(name)
    }

    /// The layouts a slide can be given, master by master, in their order.
    pub fn layouts(&self) -> Result<Vec<LayoutInfo>, PptxError> {
        let presentation = self.part(&self.presentation.part.name)?;
        let mut out = Vec::new();
        for master in presentation
            .rels
            .iter()
            .filter(|r| r.kind.ends_with("/slideMaster"))
        {
            let Target::Part(master) = &master.target else {
                continue;
            };
            let master = self.part(master)?;
            let doc = &master.doc;
            let listed: Vec<&PartName> = xml::child(doc, doc.root(), "sldLayoutIdLst")
                .map(|list| {
                    doc.children(list)
                        .filter_map(|n| master.target(xml::related(doc, n, "id")?))
                        .collect()
                })
                .unwrap_or_default();
            let listed = if listed.is_empty() {
                master
                    .rels
                    .iter()
                    .filter(|r| r.kind.ends_with("/slideLayout"))
                    .filter_map(|r| master.target(&r.id))
                    .collect()
            } else {
                listed
            };
            for name in listed {
                let layout = self.part(name)?;
                let doc = &layout.doc;
                out.push(LayoutInfo {
                    id: name.as_str().to_owned(),
                    name: xml::child(doc, doc.root(), "cSld")
                        .and_then(|c| xml::attr(doc, c, "name"))
                        .unwrap_or_default()
                        .to_owned(),
                    kind: xml::attr(doc, doc.root(), "type")
                        .unwrap_or("cust")
                        .to_owned(),
                });
            }
        }
        Ok(out)
    }

    /// A name no part has, like `like`: the same folder and ending, and the
    /// first free number.
    pub(crate) fn free_name(&self, like: &str) -> Result<PartName, PptxError> {
        let (stem, ending) = like.rsplit_once('.').unwrap_or((like, "xml"));
        let stem = stem.trim_end_matches(|c: char| c.is_ascii_digit());
        let mut number: u32 = 1;
        loop {
            let name = PartName::new(&format!("{stem}{number}.{ending}"))?;
            // Asking the size tells that a name is free without unpacking.
            if self.package.part_size(&name).is_none() {
                return Ok(name);
            }
            number += 1;
        }
    }

    /// Reads the list of slides, the size and the sections again from the
    /// presentation part, and says whether the list reads differently.
    fn relist(&mut self, part: Part) -> bool {
        let doc = &part.doc;
        let top = doc.root();
        let slides: Vec<deck::SlideEntry> = xml::child(doc, top, "sldIdLst")
            .map(|list| doc.children(list).collect::<Vec<_>>())
            .unwrap_or_default()
            .into_iter()
            .filter_map(|node| {
                let id = SlideId(xml::number(doc, node, "id")?);
                let name = part.target(xml::related(doc, node, "id")?)?.clone();
                let mut info = SlideInfo {
                    id,
                    name: String::new(),
                    hidden: false,
                };
                if let Ok(slide) = self.part(&name) {
                    info.name = deck::title(&slide.doc);
                    info.hidden = xml::flag(&slide.doc, slide.doc.root(), "show") == Some(false);
                }
                Some(deck::SlideEntry { info, part: name })
            })
            .collect();
        let differs = !slides.iter().map(|s| &s.info).eq(self
            .presentation
            .slides
            .iter()
            .map(|s| &s.info));
        if let Some(size) = xml::child(doc, top, "sldSz") {
            if let (Some(width), Some(height)) =
                (xml::points(doc, size, "cx"), xml::points(doc, size, "cy"))
            {
                self.presentation.width = width;
                self.presentation.height = height;
            }
        }
        self.presentation.sections = deck::sections(doc);
        self.presentation.slides = slides;
        self.presentation.part = part;
        self.store.clear();
        differs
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

    /// Whether the deck holds a VBA project, so that only a kind with macros
    /// keeps all of it.
    pub fn has_macros(&self) -> Result<bool, PptxError> {
        let presentation = self.part(&self.presentation.part.name)?;
        Ok(presentation.of_kind(MACROS).is_some())
    }

    /// The deck's VBA project (`vbaProject.bin`) as it is stored, or `None`
    /// for a deck with no macros.
    pub fn macro_project(&self) -> Result<Option<Vec<u8>>, PptxError> {
        let presentation = self.part(&self.presentation.part.name)?;
        match presentation.of_kind(MACROS) {
            Some(name) => Ok(Some(self.package.part(name)?.into_owned())),
            None => Ok(None),
        }
    }

    /// The colour of the character after `at` as it is painted, or of the one
    /// before it at a paragraph's end. `None` where the text is not filled
    /// with one colour.
    pub(crate) fn text_colour_at(
        &mut self,
        target: TextTarget,
        at: TextPosition,
    ) -> Result<Option<ColourDetails>, PptxError> {
        let problems = RefCell::new(Vec::new());
        self.with_canvas(target.slide, &problems, |canvas, part| {
            canvas.text_colour(part, target, at)
        })
    }

    /// The text of the slide's notes, empty where it has none: a paragraph a
    /// line, `U+000B` where a line breaks within one.
    pub fn notes(&self, id: SlideId) -> Result<String, PptxError> {
        // A master or layout has none.
        let slide = self.part(self.slide_part(id)?)?;
        let Some(name) = slide.of_kind("/notesSlide") else {
            return Ok(String::new());
        };
        let notes = self.part(name)?;
        let doc = &notes.doc;
        let Some(tree) = shapes::tree(doc) else {
            return Ok(String::new());
        };
        Ok(shapes::children(doc, tree)
            .into_iter()
            .filter(|s| s.placeholder.as_ref().is_some_and(|p| p.kind == "body"))
            .filter_map(|s| xml::child(doc, s.node, "txBody"))
            .map(|body| shapes::notes_text(doc, body))
            .collect::<Vec<_>>()
            .join("\n"))
    }
}
