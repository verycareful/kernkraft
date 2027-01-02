// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! A deck written out: as a PDF or a picture of a slide, its slides as they
//! are or laid out for paper as handouts, notes pages or an outline.

mod grey;
mod papers;
mod text;

use std::collections::HashSet;

use kernkraft_drawing::composed;
use kernkraft_fs::Progress;
use kernkraft_scene::{
    encode_picture, write_pdf, Paint, Painter, Path, PdfDocument, PdfLink, PdfObject, PdfPage,
    PdfTag, PdfTarget, PictureFormat, Rect, Rgba, Step, Stroke, Transform,
};

use crate::show::{action, text_links, Action};
use crate::{Deck, Kind, Layer, Origin, PptxError, SlideId};

/// What the painter of exports may keep: decoded pictures and shadows.
const PAINTING_BYTES: usize = 64 << 20;
/// A frame's line, in points.
const FRAME_WIDTH: f64 = 0.75;

/// What goes on each page.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PrintLayout {
    /// A slide a page, the page of the slide's size.
    #[default]
    Slides,
    /// Several slides on a sheet, to hand out.
    Handouts(PerPage),
    /// A slide with its notes under it.
    Notes,
    /// The titles and body text of the slides.
    Outline,
}

/// How many slides a handout sheet takes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PerPage {
    One,
    Two,
    /// With ruled lines beside each, to write on.
    Three,
    Four,
    Six,
    Nine,
}

/// The sheet the layouts for paper are made for, upright.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Paper {
    #[default]
    A4,
    Letter,
}

impl Paper {
    /// Width and height in points (ISO 216; ANSI A).
    pub fn size(self) -> (f64, f64) {
        match self {
            Paper::A4 => (595.276, 841.89),
            Paper::Letter => (612.0, 792.0),
        }
    }
}

/// What of the deck is written and how.
#[derive(Debug, Clone, Default)]
pub struct ExportOptions {
    pub layout: PrintLayout,
    /// The slides wanted, all where none are named. They go in the deck's
    /// order.
    pub slides: Option<Vec<SlideId>>,
    /// Whether hidden slides go in too.
    pub hidden: bool,
    /// Whether a line is drawn round each slide.
    pub frames: bool,
    /// Whether everything is drawn in greys.
    pub grey: bool,
    pub paper: Paper,
}

/// A slide's drawing placed on a page.
struct Placed {
    objects: Vec<PdfObject>,
    links: Vec<PdfLink>,
}

/// Whether opening `address` would run code: a scheme readers execute.
fn runs_script(address: &str) -> bool {
    // A reader ignores white space and control characters in a scheme.
    let scheme: String = address
        .chars()
        .filter(|c| !c.is_whitespace() && !c.is_control())
        .take_while(|&c| c != ':')
        .collect();
    ["javascript", "vbscript", "data"]
        .iter()
        .any(|known| scheme.eq_ignore_ascii_case(known))
}

impl Deck {
    /// The deck as a PDF. `progress` counts pages as they are written.
    pub fn export_pdf(
        &mut self,
        options: &ExportOptions,
        progress: &dyn Progress,
    ) -> Result<Vec<u8>, PptxError> {
        let slides = self.exported(options)?;
        let pages = match options.layout {
            PrintLayout::Slides => self.slide_pages(&slides, options, progress)?,
            PrintLayout::Handouts(per_page) => {
                self.handout_pages(&slides, per_page, options, progress)?
            }
            PrintLayout::Notes => self.notes_pages(&slides, options, progress)?,
            PrintLayout::Outline => self.outline_pages(&slides, options)?,
        };
        let document = PdfDocument {
            pages,
            title: self.properties().title.clone(),
            language: None,
        };
        let mut painter = Painter::cpu(PAINTING_BYTES);
        Ok(write_pdf(&document, &mut painter, progress)?)
    }

    /// The slide `id` as a picture `width` pixels across.
    pub fn export_picture(
        &mut self,
        id: SlideId,
        width: u32,
        format: PictureFormat,
        progress: &dyn Progress,
    ) -> Result<Vec<u8>, PptxError> {
        let options = ExportOptions {
            slides: Some(vec![id]),
            hidden: true,
            ..ExportOptions::default()
        };
        let slides = self.exported(&options)?;
        let page = self
            .slide_pages(&slides, &options, progress)?
            .pop()
            .ok_or(PptxError::NoSlide(id.0))?;
        let scale = f64::from(width) / page.width;
        let pixels = Painter::cpu(PAINTING_BYTES).paint_page(&page, scale, progress)?;
        Ok(encode_picture(&pixels, format)?)
    }

    fn exported(&self, options: &ExportOptions) -> Result<Vec<SlideId>, PptxError> {
        if let Some(wanted) = &options.slides {
            if let Some(&unknown) = wanted.iter().find(|&&id| self.slide_part(id).is_err()) {
                return Err(PptxError::NoSlide(unknown.0));
            }
        }
        let found: Vec<SlideId> = self
            .slides()
            .filter(|s| options.hidden || !s.hidden)
            .filter(|s| {
                options
                    .slides
                    .as_ref()
                    .is_none_or(|wanted| wanted.contains(&s.id))
            })
            .map(|s| s.id)
            .collect();
        if found.is_empty() {
            return Err(PptxError::NothingToExport);
        }
        Ok(found)
    }

    /// The slide's title, or its number where it has none.
    fn called(&self, id: SlideId) -> String {
        self.slides()
            .zip(1..)
            .find(|(s, _)| s.id == id)
            .map(|(s, number)| match s.name.trim() {
                "" => format!("Slide {number}"),
                name => name.to_owned(),
            })
            .unwrap_or_default()
    }

    fn slide_pages(
        &mut self,
        slides: &[SlideId],
        options: &ExportOptions,
        progress: &dyn Progress,
    ) -> Result<Vec<PdfPage>, PptxError> {
        let (width, height) = self.size();
        let whole = Rect {
            x: 0.0,
            y: 0.0,
            width,
            height,
        };
        let mut pages = Vec::with_capacity(slides.len());
        for &id in slides {
            if progress.is_cancelled() {
                return Err(PptxError::Scene(kernkraft_scene::SceneError::Cancelled));
            }
            let pages_of = |to: SlideId| slides.iter().position(|&s| s == to);
            let place = Transform::default();
            let mut placed = self.placed(id, &place, whole, options, &pages_of, slides)?;
            if options.frames {
                placed.objects.push(frame(whole));
            }
            pages.push(PdfPage {
                width,
                height,
                objects: placed.objects,
                links: placed.links,
                bookmark: Some(self.called(id)),
            });
        }
        Ok(pages)
    }

    /// The layers of the slide `id` as objects of a page, `place` taking
    /// slide points to the page and `clip` the slide's room there. `page_of`
    /// gives the page a slide of `slides` is on.
    #[allow(clippy::too_many_arguments)]
    fn placed(
        &mut self,
        id: SlideId,
        place: &Transform,
        clip: Rect,
        options: &ExportOptions,
        page_of: &dyn Fn(SlideId) -> Option<usize>,
        slides: &[SlideId],
    ) -> Result<Placed, PptxError> {
        let name = self.slide_part(id)?.clone();
        self.parsed = Some(self.part(&name)?);
        let placed = self.placed_parsed(id, place, clip, options, page_of, slides);
        self.parsed = None;
        placed
    }

    #[allow(clippy::too_many_arguments)]
    fn placed_parsed(
        &mut self,
        id: SlideId,
        place: &Transform,
        clip: Rect,
        options: &ExportOptions,
        page_of: &dyn Fn(SlideId) -> Option<usize>,
        slides: &[SlideId],
    ) -> Result<Placed, PptxError> {
        let drawing = self.layers(id)?;
        let written: HashSet<u32> = drawing
            .texts
            .iter()
            .filter(|t| t.origin == Origin::Slide)
            .map(|t| t.shape)
            .collect();
        let count = drawing.layers.len();
        let mut objects = Vec::with_capacity(count);
        let mut links = Vec::new();
        for layer in &drawing.layers {
            let has_text = layer.origin == Origin::Slide && written.contains(&layer.shape);
            let placed = composed(&turned(layer), place);
            let steps = layer.scene.steps.clone();
            objects.push(PdfObject {
                steps: if options.grey {
                    grey::steps(steps)
                } else {
                    steps
                },
                place: placed,
                clip: Some(clip),
                tag: tag(layer, has_text),
            });
            if layer.origin == Origin::Background {
                continue;
            }
            let mut found = Vec::new();
            if let Some(leads) = action(self, id, layer.origin, layer.shape, None)? {
                found.push((mapped(layer.rect, &placed), leads));
            }
            if has_text {
                for (area, leads) in text_links(self, id, layer.scene.id.0)? {
                    found.push((mapped(area, &placed), leads));
                }
            }
            for (area, leads) in found {
                let target = match leads {
                    // A page is no place for a link a reader would run.
                    Action::Url(address) => {
                        (!runs_script(&address)).then_some(PdfTarget::Address(address))
                    }
                    Action::Slide(to) | Action::Zoom { slide: to, .. } => {
                        page_of(to).map(PdfTarget::Page)
                    }
                    Action::First => slides
                        .first()
                        .and_then(|&s| page_of(s))
                        .map(PdfTarget::Page),
                    Action::Last => slides.last().and_then(|&s| page_of(s)).map(PdfTarget::Page),
                    Action::Next => slides
                        .iter()
                        .position(|&s| s == id)
                        .and_then(|at| slides.get(at + 1))
                        .and_then(|&s| page_of(s))
                        .map(PdfTarget::Page),
                    Action::Previous => slides
                        .iter()
                        .position(|&s| s == id)
                        .and_then(|at| at.checked_sub(1))
                        .and_then(|at| slides.get(at))
                        .and_then(|&s| page_of(s))
                        .map(PdfTarget::Page),
                    // What only a show can do has no place on a page.
                    _ => None,
                };
                if let Some(target) = target {
                    links.push(PdfLink { area, target });
                }
            }
        }
        Ok(Placed { objects, links })
    }
}

/// The layers of a notes or handout master's page as objects of a sheet.
fn layer_objects(
    layers: &[Layer],
    place: &Transform,
    clip: Rect,
    options: &ExportOptions,
) -> Vec<PdfObject> {
    layers
        .iter()
        .map(|layer| {
            let steps = layer.scene.steps.clone();
            PdfObject {
                steps: if options.grey {
                    grey::steps(steps)
                } else {
                    steps
                },
                place: composed(&turned(layer), place),
                clip: Some(clip),
                tag: tag(layer, false),
            }
        })
        .collect()
}

/// The map a layer is shown by: mirrored, then turned about its middle.
fn turned(layer: &Layer) -> Transform {
    let middle = (
        layer.rect.x + layer.rect.width / 2.0,
        layer.rect.y + layer.rect.height / 2.0,
    );
    let (sin, cos) = layer.rotation.to_radians().sin_cos();
    let across = if layer.flip_horizontal { -1.0 } else { 1.0 };
    let down = if layer.flip_vertical { -1.0 } else { 1.0 };
    let (xx, xy, yx, yy) = (cos * across, -sin * down, sin * across, cos * down);
    Transform {
        xx,
        xy,
        x0: middle.0 - xx * middle.0 - xy * middle.1,
        yx,
        yy,
        y0: middle.1 - yx * middle.0 - yy * middle.1,
    }
}

/// What a layer is to someone who cannot see it.
fn tag(layer: &Layer, has_text: bool) -> PdfTag {
    if layer.origin != Origin::Slide {
        return PdfTag::Artifact;
    }
    if has_text {
        return PdfTag::Text;
    }
    let stands_for = if layer.alt.is_empty() {
        &layer.name
    } else {
        &layer.alt
    };
    match layer.kind {
        Kind::Picture
        | Kind::Media
        | Kind::Chart
        | Kind::Diagram
        | Kind::Object
        | Kind::Ink
        | Kind::Model => PdfTag::Figure(stands_for.clone()),
        _ if !layer.alt.is_empty() => PdfTag::Figure(layer.alt.clone()),
        _ => PdfTag::Artifact,
    }
}

/// The box of `area` once carried by `map`.
fn mapped(area: Rect, map: &Transform) -> Rect {
    let corners = [
        (area.x, area.y),
        (area.x + area.width, area.y),
        (area.x, area.y + area.height),
        (area.x + area.width, area.y + area.height),
    ]
    .map(|p| map.apply(p));
    let [first, ..] = corners;
    let (low, high) = corners.iter().fold((first, first), |(low, high), p| {
        (
            (low.0.min(p.0), low.1.min(p.1)),
            (high.0.max(p.0), high.1.max(p.1)),
        )
    });
    Rect {
        x: low.0,
        y: low.1,
        width: high.0 - low.0,
        height: high.1 - low.1,
    }
}

/// A black line round `area`.
fn frame(area: Rect) -> PdfObject {
    line(Path::rect(area), Rgba::BLACK)
}

/// A thin line that is only decoration.
fn line(path: Path, colour: Rgba) -> PdfObject {
    PdfObject {
        steps: vec![Step::Stroke {
            path,
            paint: Paint::Solid(colour),
            stroke: Stroke {
                width: FRAME_WIDTH,
                cap: Default::default(),
                join: Default::default(),
                dash: Default::default(),
                compound: Default::default(),
                head: None,
                tail: None,
            },
        }],
        place: Transform::default(),
        clip: None,
        tag: PdfTag::Artifact,
    }
}
