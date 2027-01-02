// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Open decks behind handles. Each request is typed, and answered as JSON
//! fields, with pixels apart, as `kernkraft-pdf-engine` answers for PDFs.

mod deck;
mod editing;
mod exporting;
mod macros;
mod models;
mod old;
mod painting;
mod showing;
mod spelling;

use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, RwLock};

use kernkraft_drawing::{turn_of, turned, Frame, LinearRgba};
use kernkraft_font::FontList;
use kernkraft_fs::Progress;
use kernkraft_pdf_engine::jobs::{Jobs, Running};
use kernkraft_pdf_engine::registry::Registry;
use kernkraft_pdf_engine::{Fields, JobId, JobRequest, WireError};
use kernkraft_pptx::{
    CopiedStyle, Deck, EditSession, Emphasis, Kind, Layer, OpcError, OpenOptions, Origin, Password,
    PptxError, SlideDrawing, SlideId, TargetPart, Tint,
};
use kernkraft_scene::{FillRule, LayerId, Paint, Path, Pixels, Rect, Rgba, Step};
use kernkraft_vba::Control;
use serde::Deserialize;
use serde_json::{json, Value};

pub use deck::{
    AddCaptionRequest, CopyRequest, DiagramPictureRequest, GuidesRequest, InsertMediaRequest,
    NewRequest, PasswordRequest, PictureFillRequest, PictureRequest, PosterRequest, SaveRequest,
    ThemeFileRequest,
};
pub use editing::{
    CaretRequest, ComposeRequest, EditRequest, FindRequest, HitLayerRequest, HitRequest,
    MoveRequest, PictureBulletRequest, Range, RangeRequest, TargetRequest,
};
pub use exporting::{
    ExportPdfRequest, ExportPictureRequest, LayoutName, PaperName, SaveEmbeddedRequest,
};
pub use kernkraft_pptx::Question;
pub use macros::{MacroScreen, MacroShape, RunMacroRequest};
pub use models::{ModelFileRequest, ModelPictureRequest};
use painting::PaintThread;
pub use showing::{
    BlankColour, CaptionRequest, ClickOrigin, FiredRequest, FrameRequest, MediaBytesRequest,
    MorphPictureRequest, PartRequest, ShowOp, ShowRequest, StillRequest, TransitionRequest,
};
pub use spelling::SpellingRequest;

/// What an engine may hold, set by the application for its device.
#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct Memory {
    /// Bytes for decoded pictures and drawn slides, for each open deck.
    pub deck: usize,
    /// Bytes the painter keeps of shadows, reflections and pictures.
    pub painter: usize,
}

impl Default for Memory {
    fn default() -> Memory {
        Memory {
            deck: OpenOptions::default().memory,
            // Half the deck's: the painter keeps only what effects cost.
            painter: OpenOptions::default().memory / 2,
        }
    }
}

struct Session {
    edit: EditSession,
    /// The revision of every layer not changed since the deck was last drawn
    /// anew, and the latest revision given.
    base: u64,
    revision: u64,
    /// The layers edited since, each with its revision.
    changed: HashMap<(u32, u64), u64>,
    /// The slides changed as a whole since, each with its revision.
    redrawn: HashMap<u32, u64>,
    /// The style last copied.
    copied: Option<CopiedStyle>,
    showing: showing::Showing,
    /// The old presentation the deck was made from, which is never written.
    original: Option<old::Original>,
    /// The file's name, as a macro reads it.
    name: String,
    /// The short date pattern the deck was opened with.
    date_format: Option<String>,
}

impl Session {
    fn revision_of(&self, slide: u32, layer: u64) -> u64 {
        self.changed
            .get(&(slide, layer))
            .or_else(|| self.redrawn.get(&slide))
            .copied()
            .unwrap_or(self.base)
    }
}

pub struct Engine {
    sessions: Registry<Session>,
    /// What was last copied, for this deck or another.
    clipboard: Mutex<deck::Clipboard>,
    jobs: Jobs,
    fonts: RwLock<Arc<FontList>>,
    memory: RwLock<Memory>,
    painter: RwLock<PaintThread>,
    /// The macro running on each deck that has one, to be stopped.
    running: Mutex<HashMap<i64, Arc<Control>>>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct OpenRequest {
    pub path: PathBuf,
    pub job: Option<JobId>,
    /// The system's short date pattern (`dd/MM/yyyy`, `M/d/yy`), in which
    /// chart dates that follow the system are shown.
    pub date_format: Option<String>,
    /// The password of a protected deck.
    pub password: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HandleRequest {
    pub handle: i64,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SlideRequest {
    pub handle: i64,
    pub slide: u32,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ObjectRequest {
    pub handle: i64,
    pub slide: u32,
    pub shape: u32,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RenderRequest {
    pub handle: i64,
    pub slide: u32,
    pub layer: u64,
    pub revision: u64,
    /// Pixels to the point.
    pub scale: f64,
    /// The part wanted, `[x, y, width, height]` in slide points: the visible
    /// part first, then the whole.
    pub area: Option<[f64; 4]>,
    /// The part of the shape an animation moves on its own, the whole where
    /// `None`.
    pub part: Option<PartRequest>,
    /// The `tints` and `styles` of a piece of the show's frame, to draw the
    /// shape with.
    #[serde(default)]
    pub emphasis: Option<EmphasisRequest>,
    pub job: Option<JobId>,
}

/// What an emphasis effect changes of a shape, as a frame's piece has it.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct EmphasisRequest {
    pub tints: Vec<TintRequest>,
    pub styles: BTreeMap<String, String>,
}

/// A colour change under way; colours are red, green, blue and opacity.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TintRequest {
    pub attribute: String,
    pub from: Option<[u8; 4]>,
    pub to: Option<[u8; 4]>,
    pub shift: [f64; 3],
    pub progress: f64,
}

impl From<EmphasisRequest> for Emphasis {
    fn from(request: EmphasisRequest) -> Emphasis {
        let colour = |[r, g, b, a]: [u8; 4]| LinearRgba::from_rgba(Rgba { r, g, b, a });
        Emphasis {
            tints: request
                .tints
                .into_iter()
                .map(|t| Tint {
                    attribute: t.attribute,
                    from: t.from.map(colour),
                    to: t.to.map(colour),
                    shift: t.shift,
                    progress: t.progress,
                })
                .collect(),
            styles: request.styles,
        }
    }
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ThumbnailRequest {
    pub handle: i64,
    pub slide: u32,
    /// The picture's width in pixels.
    pub width: u32,
    pub job: Option<JobId>,
}

#[derive(Debug, Deserialize, Default)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct SearchOptions {
    #[serde(default)]
    pub match_case: bool,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SearchRequest {
    pub handle: i64,
    pub query: String,
    #[serde(default)]
    pub options: SearchOptions,
    pub job: Option<JobId>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FontsRequest {
    pub paths: Vec<PathBuf>,
}

fn wire(error: &PptxError) -> WireError {
    let kind = match error {
        PptxError::Package(e) => return WireError::new(package_kind(e), e.to_string()),
        PptxError::NotAPresentation => "NotAPresentation",
        PptxError::Malformed { .. } => "Malformed",
        PptxError::NoSlide(_) => "NoSlide",
        PptxError::NoCustomShow(_) => "NoCustomShow",
        PptxError::NothingToExport => "NothingToExport",
        PptxError::NoShape(_) => "NoShape",
        PptxError::NoText(_) => "NoText",
        PptxError::BadPosition => "BadPosition",
        PptxError::BadValue(_) => "BadValue",
        PptxError::Unsupported(_) => "Unsupported",
        PptxError::Drawing(_) => "Drawing",
        PptxError::Scene(_) => "Scene",
        PptxError::Cancelled => "Cancelled",
    };
    WireError::new(kind, error.to_string())
}

/// The package failures an app acts on by name: a password to ask for, a wrong
/// one, a changed file and encryption that cannot be opened.
fn package_kind(error: &OpcError) -> &'static str {
    match error {
        OpcError::Encrypted => "PasswordNeeded",
        OpcError::WrongPassword => "WrongPassword",
        OpcError::Altered => "Altered",
        OpcError::UnsupportedEncryption { .. } => "UnsupportedEncryption",
        OpcError::Save(kernkraft_fs::FsError::Exists { .. }) => "Exists",
        OpcError::Save(kernkraft_fs::FsError::ExternalModification { .. }) => {
            "ExternalModification"
        }
        _ => "Package",
    }
}

fn four(rect: Rect) -> Value {
    json!([rect.x, rect.y, rect.width, rect.height])
}

fn kind(kind: Kind) -> &'static str {
    match kind {
        Kind::Background => "background",
        Kind::Shape => "shape",
        Kind::Connector => "connector",
        Kind::Control => "control",
        Kind::Picture => "picture",
        Kind::Media => "media",
        Kind::Group => "group",
        Kind::Table => "table",
        Kind::Chart => "chart",
        Kind::Diagram => "diagram",
        Kind::Object => "object",
        Kind::Ink => "ink",
        Kind::Model => "model",
        Kind::Other => "other",
    }
}

fn layer_fields(layer: &Layer, revision: u64) -> Value {
    let origin = match layer.origin {
        Origin::Background => "background",
        Origin::Master => "master",
        Origin::Layout => "layout",
        Origin::Slide => "slide",
    };
    json!({
        "id": layer.scene.id.0,
        "origin": origin,
        "shape": layer.shape,
        "revision": revision,
        "rect": four(layer.rect),
        "bounds": four(layer.scene.bounds),
        "rotation": layer.rotation,
        "flip": [layer.flip_horizontal, layer.flip_vertical],
        "kind": kind(layer.kind),
        "name": layer.name,
        "alt": layer.alt,
    })
}

fn problems(deck: &Deck) -> Value {
    deck.problems()
        .iter()
        .map(|p| json!({ "slide": p.slide.map(|s| s.0), "what": p.what }))
        .collect()
}

fn replaced(deck: &Deck) -> Value {
    deck.replaced_fonts()
        .into_iter()
        .map(|r| json!({ "family": r.family, "by": r.by }))
        .collect()
}

fn object(value: Value) -> Fields {
    match value {
        Value::Object(fields) => fields,
        _ => Fields::new(),
    }
}

fn drawn(session: &mut Session, slide: u32) -> Result<Arc<SlideDrawing>, WireError> {
    session
        .edit
        .deck_mut()
        .layers(SlideId(slide))
        .map_err(|e| wire(&e))
}

/// The layer id of the shape a set text belongs to.
fn text_layer(drawing: &SlideDrawing, at: usize) -> u64 {
    let text = &drawing.texts[at];
    drawing
        .layers
        .iter()
        .find(|l| l.origin == text.origin && l.shape == text.shape)
        .map_or(u64::from(text.shape), |l| l.scene.id.0)
}

/// Each slide's text joined per shape or cell, with where each line starts.
fn matches(
    drawing: &SlideDrawing,
    slide: SlideId,
    query: &str,
    match_case: bool,
    found: &mut Vec<Value>,
) {
    let fold = |s: &str| {
        if match_case {
            s.to_owned()
        } else {
            s.to_lowercase()
        }
    };
    let query = fold(query);
    for (at, text) in drawing.texts.iter().enumerate() {
        let joined = text
            .lines
            .iter()
            .map(|l| l.text.trim_end())
            .collect::<Vec<_>>()
            .join(" ");
        for _ in fold(&joined).match_indices(&query) {
            found.push(json!({
                "slide": slide.0,
                "layer": text_layer(drawing, at),
                "cell": text.cell.map(|(row, column)| [row, column]),
                "text": joined,
            }));
        }
    }
}

impl Engine {
    /// An engine with no decks open. The painter keeps its crash flag in
    /// `state_dir`; one engine to a folder.
    pub fn new(state_dir: PathBuf, memory: Memory) -> Engine {
        Engine {
            sessions: Registry::new(),
            clipboard: Mutex::default(),
            running: Mutex::default(),
            jobs: Jobs::default(),
            fonts: RwLock::new(Arc::new(FontList::default())),
            memory: RwLock::new(memory),
            painter: RwLock::new(PaintThread::new(state_dir, memory.painter)),
        }
    }

    /// The running macros. A panic while it is locked leaves it whole: each
    /// step that holds the lock is one `HashMap` call or a flag set.
    fn running(&self) -> MutexGuard<'_, HashMap<i64, Arc<Control>>> {
        self.running.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn painter<R>(&self, body: impl FnOnce(&PaintThread) -> R) -> R {
        body(&self.painter.read().unwrap_or_else(PoisonError::into_inner))
    }

    fn fonts(&self) -> Arc<FontList> {
        self.fonts
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    fn memory(&self) -> Memory {
        *self.memory.read().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn cancel(&self, request: JobRequest) -> Fields {
        self.jobs.cancel(request.job)
    }

    pub fn open(&self, request: OpenRequest) -> Result<Fields, WireError> {
        let running = self.jobs.begin(request.job, None)?;
        let options = OpenOptions {
            fonts: self.fonts(),
            memory: self.memory().deck,
            short_date: request.date_format.clone(),
            password: request.password.map(Password::new),
            ..OpenOptions::default()
        };
        let opened = old::open(&request.path, &options, &running)?;
        let deck = opened.deck;
        let (width, height) = deck.size();
        let slides: Vec<Value> = deck
            .slides()
            .map(|s| json!({ "id": s.id.0, "name": s.name, "hidden": s.hidden }))
            .collect();
        let fields = json!({
            "slides": slides,
            "sections": editing::sections(&deck),
            "width": width,
            "height": height,
            "readOnly": deck.read_only(),
            "protected": deck.protected(),
            "macros": deck.has_macros().map_err(|e| wire(&e))?,
            "replacedFonts": replaced(&deck),
            "problems": problems(&deck),
            "converted": opened.original.is_some(),
            "notCarried": opened.not_carried,
            "backend": self.painter(PaintThread::backend)?,
        });
        let handle = self.sessions.insert(Session {
            edit: EditSession::new(deck),
            base: 1,
            revision: 1,
            changed: HashMap::new(),
            redrawn: HashMap::new(),
            copied: None,
            showing: showing::Showing::default(),
            original: opened.original,
            name: request
                .path
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default(),
            date_format: request.date_format,
        });
        let mut fields = object(fields);
        fields.insert("handle".to_owned(), json!(handle));
        Ok(fields)
    }

    pub fn close(&self, request: HandleRequest) -> Fields {
        self.jobs.cancel_for(request.handle);
        self.stop_macro(HandleRequest {
            handle: request.handle,
        });
        let mut fields = Fields::new();
        fields.insert(
            "closed".to_owned(),
            json!(self.sessions.remove(request.handle)),
        );
        fields
    }

    pub fn slide(&self, request: SlideRequest) -> Result<Fields, WireError> {
        self.sessions.with(request.handle, |session| {
            let drawing = drawn(session, request.slide)?;
            let notes = session
                .edit
                .deck()
                .notes(SlideId(request.slide))
                .map_err(|e| wire(&e))?;
            let controls = session
                .edit
                .deck_mut()
                .controls(SlideId(request.slide))
                .map_err(|e| wire(&e))?;
            let mut layers = drawing
                .layers
                .iter()
                .map(|l| layer_fields(l, session.revision_of(request.slide, l.scene.id.0)));
            let background = layers.next();
            Ok(object(json!({
                "background": background,
                "layers": layers.collect::<Vec<_>>(),
                "notes": notes,
                "controls": controls,
                "replacedFonts": replaced(session.edit.deck()),
                "problems": problems(session.edit.deck()),
            })))
        })
    }

    /// The pixels of one layer as it stands, not turned: premultiplied RGBA,
    /// `width` by `height`, with their place `left`, `top` in pixels of the
    /// slide at `scale`.
    pub fn render(&self, request: RenderRequest) -> Result<(Fields, Vec<u8>), WireError> {
        let running = self.jobs.begin(request.job, Some(request.handle))?;
        // The session is let go before painting, so that other requests for
        // the deck go on meanwhile.
        let layer = self.sessions.with(request.handle, |session| {
            let current = session.revision_of(request.slide, request.layer);
            if request.revision != current {
                return Err(WireError::new(
                    "Outdated",
                    format!(
                        "the layer was asked for at revision {} and is at {current}",
                        request.revision
                    ),
                ));
            }
            let drawing = drawn(session, request.slide)?;
            let found = drawing
                .layers
                .iter()
                .find(|l| l.scene.id == LayerId(request.layer))
                .ok_or_else(|| WireError::bad_request("the slide has no such layer"))?;
            if request.part.is_none() && request.emphasis.is_none() {
                return Ok(found.scene.clone());
            }
            if found.origin != Origin::Slide {
                return Err(WireError::bad_request(
                    "only a shape of the slide is drawn in parts or with emphasis",
                ));
            }
            let shape = found.shape;
            let slide = SlideId(request.slide);
            let part = request.part.map_or(TargetPart::Shape, Into::into);
            let deck = session.edit.deck_mut();
            match request.emphasis {
                Some(emphasis) => deck.emphasised_layer(slide, shape, part, &emphasis.into()),
                None => deck.layer_part(slide, shape, part),
            }
            .map_err(|e| wire(&e))
        })?;
        let area = request.area.map(|[x, y, width, height]| Rect {
            x,
            y,
            width,
            height,
        });
        let (pixels, backend) = self.painter(|p| p.paint(layer, request.scale, area, &running))?;
        Ok(picture(pixels, backend))
    }

    /// The whole slide, each layer turned where it stands.
    pub fn thumbnail(&self, request: ThumbnailRequest) -> Result<(Fields, Vec<u8>), WireError> {
        let running = self.jobs.begin(request.job, Some(request.handle))?;
        let (layer, width, height) = self.sessions.with(request.handle, |session| {
            let drawing = drawn(session, request.slide)?;
            let (width, height) = session.edit.deck().size();
            Ok((composed(&drawing, width, height)?, width, height))
        })?;
        let area = Rect {
            x: 0.0,
            y: 0.0,
            width,
            height,
        };
        let scale = f64::from(request.width) / width;
        let (pixels, backend) = self.painter(|p| p.paint(layer, scale, Some(area), &running))?;
        Ok(picture(pixels, backend))
    }

    /// Every object of a slide, hidden ones and those inside groups
    /// included.
    pub fn objects(&self, request: SlideRequest) -> Result<Fields, WireError> {
        self.sessions.with(request.handle, |session| {
            let objects = session
                .edit
                .deck()
                .objects(SlideId(request.slide))
                .map_err(|e| wire(&e))?;
            Ok(object(json!({ "objects": objects })))
        })
    }

    /// What one object of a slide shows: its fill, line, effects, text box
    /// and adjustments.
    pub fn object_details(&self, request: ObjectRequest) -> Result<Fields, WireError> {
        self.sessions.with(request.handle, |session| {
            let details = session
                .edit
                .deck_mut()
                .object_details(SlideId(request.slide), request.shape)
                .map_err(|e| wire(&e))?;
            Ok(object(json!(details)))
        })
    }

    /// The cells behind a chart, as its data editor shows them.
    pub fn chart_data(&self, request: ObjectRequest) -> Result<Fields, WireError> {
        self.sessions.with(request.handle, |session| {
            let data = session
                .edit
                .chart_data(SlideId(request.slide), request.shape)
                .map_err(|e| wire(&e))?;
            Ok(object(json!(data)))
        })
    }

    /// The items and looks of a diagram, as its text pane shows them.
    pub fn diagram(&self, request: ObjectRequest) -> Result<Fields, WireError> {
        self.sessions.with(request.handle, |session| {
            let data = session
                .edit
                .diagram(SlideId(request.slide), request.shape)
                .map_err(|e| wire(&e))?;
            Ok(object(json!(data)))
        })
    }

    /// The comments of a slide with their replies, and the kind of comment
    /// the deck writes.
    pub fn comments(&self, request: SlideRequest) -> Result<Fields, WireError> {
        self.sessions.with(request.handle, |session| {
            let deck = session.edit.deck();
            let comments = deck
                .comments(SlideId(request.slide))
                .map_err(|e| wire(&e))?;
            let kind = deck.comment_kind().map_err(|e| wire(&e))?;
            Ok(object(json!({ "kind": kind, "comments": comments })))
        })
    }

    /// The date, number and footer a slide shows, and what the notes pages
    /// show.
    pub fn header_footer(&self, request: SlideRequest) -> Result<Fields, WireError> {
        self.sessions.with(request.handle, |session| {
            let deck = session.edit.deck();
            let slide = deck
                .header_footer(SlideId(request.slide))
                .map_err(|e| wire(&e))?;
            let notes = deck.notes_header_footer().map_err(|e| wire(&e))?;
            Ok(object(json!({ "slide": slide, "notes": notes })))
        })
    }

    /// The masters, their themes and their layouts.
    pub fn design(&self, request: HandleRequest) -> Result<Fields, WireError> {
        self.sessions.with(request.handle, |session| {
            let masters = session.edit.deck().design().map_err(|e| wire(&e))?;
            Ok(object(json!({ "masters": masters })))
        })
    }

    /// The layouts, colour sets and styles SmartArt can take.
    pub fn diagram_gallery(&self) -> Fields {
        object(json!(kernkraft_pptx::diagram_gallery()))
    }

    pub fn text(&self, request: SlideRequest) -> Result<Fields, WireError> {
        self.sessions.with(request.handle, |session| {
            let drawing = drawn(session, request.slide)?;
            let shapes: Vec<Value> = drawing
                .texts
                .iter()
                .enumerate()
                .map(|(at, text)| {
                    let lines: Vec<Value> = text
                        .lines
                        .iter()
                        .map(|l| json!({ "text": l.text, "rect": four(l.rect) }))
                        .collect();
                    json!({
                        "layer": text_layer(&drawing, at),
                        "cell": text.cell.map(|(row, column)| [row, column]),
                        "lines": lines,
                    })
                })
                .collect();
            Ok(object(json!({ "shapes": shapes })))
        })
    }

    /// Every place `query` stands in the text the slides show.
    pub fn search(&self, request: SearchRequest) -> Result<Fields, WireError> {
        let running = self.jobs.begin(request.job, Some(request.handle))?;
        if request.query.is_empty() {
            return Err(WireError::bad_request("there is nothing to search for"));
        }
        let ids: Vec<SlideId> = self.sessions.with(request.handle, |session| {
            Ok(session.edit.deck().slides().map(|s| s.id).collect())
        })?;
        let mut found = Vec::new();
        for (done, id) in ids.iter().enumerate() {
            cancelled(&running)?;
            running.report(done as u64, ids.len() as u64, "searching");
            self.sessions.with(request.handle, |session| {
                let drawing = drawn(session, id.0)?;
                let match_case = request.options.match_case;
                matches(&drawing, *id, &request.query, match_case, &mut found);
                Ok(())
            })?;
        }
        Ok(object(json!({ "matches": found })))
    }

    /// Indexes the installed fonts. Decks already open are set anew, and
    /// pictures asked for before are `Outdated`.
    pub fn set_system_fonts(
        &self,
        request: FontsRequest,
        open: &[i64],
    ) -> Result<Fields, WireError> {
        let running = self.jobs.begin(None, None)?;
        let list = FontList::index(&request.paths, &running)
            .map_err(|e| WireError::new("Font", e.to_string()))?;
        let list = Arc::new(list);
        *self.fonts.write().unwrap_or_else(PoisonError::into_inner) = list.clone();
        for &handle in open {
            self.sessions.with(handle, |session| {
                session.edit.deck_mut().set_fonts(list.clone());
                session.revision += 1;
                session.base = session.revision;
                session.changed.clear();
                session.redrawn.clear();
                Ok(())
            })?;
        }
        Ok(Fields::new())
    }

    /// Changes what the engine may hold. The painter starts again with its
    /// new share.
    pub fn set_limits(&self, memory: Memory) -> Fields {
        *self.memory.write().unwrap_or_else(PoisonError::into_inner) = memory;
        // Open decks take the new limit too, and set their slides again.
        self.sessions
            .each(|session| session.edit.deck_mut().set_memory(memory.deck));
        self.painter
            .write()
            .unwrap_or_else(PoisonError::into_inner)
            .restart(memory.painter);
        Fields::new()
    }

    /// Takes the GPU again after painting fell back to the processor.
    pub fn try_gpu_again(&self) -> Result<Fields, WireError> {
        let backend = self.painter(PaintThread::try_gpu_again)?;
        Ok(object(json!({ "backend": backend })))
    }
}

fn cancelled(running: &Running<'_>) -> Result<(), WireError> {
    if running.is_cancelled() {
        return Err(WireError::new("Cancelled", "the request was cancelled"));
    }
    Ok(())
}

fn picture(pixels: Pixels, backend: Value) -> (Fields, Vec<u8>) {
    let fields = object(json!({
        "width": pixels.width,
        "height": pixels.height,
        "left": pixels.left,
        "top": pixels.top,
        "backend": backend,
    }));
    (fields, pixels.data)
}

/// Every layer of a slide as one, each turned about its own middle, over
/// white as PowerPoint shows a slide with no background.
fn composed(
    drawing: &SlideDrawing,
    width: f64,
    height: f64,
) -> Result<kernkraft_scene::Layer, WireError> {
    let white = Rgba {
        r: 255,
        g: 255,
        b: 255,
        a: 255,
    };
    let mut steps = vec![Step::Fill {
        path: Path::rect(Rect {
            x: 0.0,
            y: 0.0,
            width,
            height,
        }),
        paint: Paint::Solid(white),
        rule: FillRule::NonZero,
    }];
    for layer in &drawing.layers {
        let turn = turn_of(&Frame {
            rect: layer.rect,
            rotation: layer.rotation,
            flip_horizontal: layer.flip_horizontal,
            flip_vertical: layer.flip_vertical,
        });
        steps.extend(turned(layer.scene.steps.clone(), &turn));
    }
    kernkraft_scene::Layer::new(LayerId(0), steps)
        .map_err(|e| WireError::new("Scene", e.to_string()))
}
