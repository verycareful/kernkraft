// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! The layouts for paper: handouts, notes pages and the outline.

use std::cell::RefCell;

use kernkraft_fs::Progress;
use kernkraft_opc::PartName;
use kernkraft_scene::{Path, PdfObject, PdfPage, PdfTag, Rect, Rgba, Step, Transform};

use super::text::{Flow, Words};
use super::{frame, line, ExportOptions, PerPage};
use crate::draw::notes::{Sheet, Usual};
use crate::xml::EMU_PER_POINT;
use crate::{shapes, xml, Deck, PptxError, SlideId};

/// A notes page where the deck says no size: 7.5 by 10 inches, what
/// PowerPoint makes, in points.
const NOTES_PAGE: (f64, f64) = (540.0, 720.0);
/// The blank edge of a sheet: half an inch, which desktop printers can
/// print inside.
const MARGIN: f64 = 36.0;
/// The room between slides, and between a slide and what goes with it.
const GAP: f64 = 18.0;
/// The ruled lines beside each slide of a sheet of three.
const RULED: u32 = 7;
const RULE_COLOUR: Rgba = Rgba::opaque(160, 160, 160);
/// The sizes of the notes' and the outline's text.
const NOTES_SIZE: f64 = 12.0;
const OUTLINE_TITLE_SIZE: f64 = 14.0;
/// How far each level of the outline is set in.
const LEVEL: f64 = 18.0;

impl PerPage {
    /// Slides across a sheet and down it. A sheet of three keeps the second
    /// column for lines.
    fn grid(self) -> (u32, u32) {
        match self {
            PerPage::One => (1, 1),
            PerPage::Two => (1, 2),
            PerPage::Three => (2, 3),
            PerPage::Four => (2, 2),
            PerPage::Six => (2, 3),
            PerPage::Nine => (3, 3),
        }
    }

    pub(super) fn count(self) -> usize {
        match self {
            PerPage::One => 1,
            PerPage::Two => 2,
            PerPage::Three => 3,
            PerPage::Four => 4,
            PerPage::Six => 6,
            PerPage::Nine => 9,
        }
    }
}

/// Where a slide of `size` stands, as large as `room` takes it, in the
/// middle: the map from slide points and the area covered.
fn fitted(size: (f64, f64), room: Rect) -> (Transform, Rect) {
    let scale = (room.width / size.0).min(room.height / size.1);
    let (width, height) = (size.0 * scale, size.1 * scale);
    let area = Rect {
        x: room.x + (room.width - width) / 2.0,
        y: room.y + (room.height - height) / 2.0,
        width,
        height,
    };
    let place = Transform {
        xx: scale,
        yy: scale,
        x0: area.x,
        y0: area.y,
        ..Transform::default()
    };
    (place, area)
}

fn cancelled(progress: &dyn Progress) -> Result<(), PptxError> {
    if progress.is_cancelled() {
        return Err(PptxError::Scene(kernkraft_scene::SceneError::Cancelled));
    }
    Ok(())
}

impl Deck {
    pub(super) fn handout_pages(
        &mut self,
        slides: &[SlideId],
        per_page: PerPage,
        options: &ExportOptions,
        progress: &dyn Progress,
    ) -> Result<Vec<PdfPage>, PptxError> {
        let size = self.size();
        let (width, height) = options.paper.size();
        let (across, down) = per_page.grid();
        let cell = (
            (width - 2.0 * MARGIN - GAP * f64::from(across - 1)) / f64::from(across),
            (height - 2.0 * MARGIN - GAP * f64::from(down - 1)) / f64::from(down),
        );
        let room = |column: u32, row: u32| Rect {
            x: MARGIN + f64::from(column) * (cell.0 + GAP),
            y: MARGIN + f64::from(row) * (cell.1 + GAP),
            width: cell.0,
            height: cell.1,
        };
        // Slides go across then down; a sheet of three has one column of
        // them.
        let columns = if per_page == PerPage::Three {
            1
        } else {
            across
        };
        let page_of = |to: SlideId| {
            slides
                .iter()
                .position(|&s| s == to)
                .map(|at| at / per_page.count())
        };
        let master = self.master_of("/handoutMaster");
        let mut pages = Vec::new();
        for (index, sheet) in slides.chunks(per_page.count()).enumerate() {
            let mut page = PdfPage {
                width,
                height,
                ..PdfPage::default()
            };
            if let Some(master) = &master {
                page.objects = self.handout_furniture(master, index, options)?;
            }
            for (place_on, &id) in (0..).zip(sheet) {
                cancelled(progress)?;
                let (column, row) = (place_on % columns, place_on / columns);
                let (place, area) = fitted(size, room(column, row));
                let placed = self.placed(id, &place, area, options, index, &page_of, slides)?;
                page.objects.extend(placed.objects);
                page.links.extend(placed.links);
                if options.frames {
                    page.objects.push(frame(area));
                }
                if per_page == PerPage::Three {
                    let beside = room(1, row);
                    for rule in 1..=RULED {
                        let y = area.y + area.height * f64::from(rule) / f64::from(RULED);
                        let mut path = Path::new();
                        path.move_to((beside.x, y));
                        path.line_to((beside.x + beside.width, y));
                        page.objects.push(line(path, RULE_COLOUR));
                    }
                }
            }
            pages.push(page);
        }
        Ok(pages)
    }

    /// The notes pages as the notes master lays them out, or else the slide
    /// in the upper half with its notes under it. Long notes run on to more
    /// sheets.
    pub(super) fn notes_pages(
        &mut self,
        slides: &[SlideId],
        options: &ExportOptions,
        progress: &dyn Progress,
    ) -> Result<Vec<PdfPage>, PptxError> {
        if let Some(master) = self.master_of("/notesMaster") {
            return self.mastered_notes(&master, slides, options, progress);
        }
        let size = self.size();
        let (width, height) = options.paper.size();
        let inside = width - 2.0 * MARGIN;
        let half = height / 2.0;
        let top = Rect {
            x: MARGIN,
            y: MARGIN,
            width: inside,
            height: half - MARGIN - GAP / 2.0,
        };
        let below = Rect {
            x: MARGIN,
            y: half + GAP / 2.0,
            width: inside,
            height: height - MARGIN - half - GAP / 2.0,
        };
        let mut pages: Vec<PdfPage> = Vec::new();
        for &id in slides {
            cancelled(progress)?;
            let notes = self.notes(id)?;
            let words: Vec<Words> = notes
                .split('\n')
                .map(|text| Words::plain(text, NOTES_SIZE))
                .collect();
            let mut flow = Flow::new(below, MARGIN, height - 2.0 * MARGIN);
            flow.add(self.fonts(), &words)?;
            let mut sheets = flow.finish().into_iter();
            let (place, area) = fitted(size, top);
            let index = pages.len();
            // A link to a slide goes to the first sheet of its notes, which
            // is not known before the sheets are made.
            let placed = self.placed(id, &place, area, options, index, &|_| None, slides)?;
            let mut page = PdfPage {
                width,
                height,
                objects: placed.objects,
                links: placed.links,
                bookmark: Some(self.called(id)),
            };
            if options.frames {
                page.objects.push(frame(area));
            }
            page.objects.extend(sheets.next().and_then(written));
            pages.push(page);
            for sheet in sheets {
                pages.push(PdfPage {
                    width,
                    height,
                    objects: written(sheet).into_iter().collect(),
                    ..PdfPage::default()
                });
            }
        }
        Ok(pages)
    }

    /// The notes or handout master, where the deck has one.
    fn master_of(&self, kind: &str) -> Option<PartName> {
        self.presentation.part.of_kind(kind).cloned()
    }

    /// The size of a notes page and a handout sheet, in points (`notesSz`,
    /// 19.2.1.22).
    fn notes_size(&self) -> (f64, f64) {
        let doc = &self.presentation.part.doc;
        let size = xml::child(doc, doc.root(), "notesSz");
        let side = |name, usual| {
            size.and_then(|s| xml::number::<i64>(doc, s, name))
                .filter(|&v| v > 0)
                .map_or(usual, |v| v as f64 / EMU_PER_POINT)
        };
        (side("cx", NOTES_PAGE.0), side("cy", NOTES_PAGE.1))
    }

    fn handout_furniture(
        &mut self,
        master: &PartName,
        index: usize,
        options: &ExportOptions,
    ) -> Result<Vec<PdfObject>, PptxError> {
        let size = self.notes_size();
        let (width, height) = options.paper.size();
        let (place, area) = fitted(
            size,
            Rect {
                x: 0.0,
                y: 0.0,
                width,
                height,
            },
        );
        let problems = RefCell::new(Vec::new());
        let number = u32::try_from(index + 1).unwrap_or(u32::MAX);
        let sheet = self.with_master_canvas(master, None, number, &problems, |canvas| {
            canvas.sheet(None, size, None)
        })?;
        Ok(super::layer_objects(&sheet.layers, &place, area, options))
    }

    fn mastered_notes(
        &mut self,
        master: &PartName,
        slides: &[SlideId],
        options: &ExportOptions,
        progress: &dyn Progress,
    ) -> Result<Vec<PdfPage>, PptxError> {
        let size = self.notes_size();
        let (width, height) = options.paper.size();
        let (place, area) = fitted(
            size,
            Rect {
                x: 0.0,
                y: 0.0,
                width,
                height,
            },
        );
        let inside = size.0 - 2.0 * MARGIN;
        let half = size.1 / 2.0;
        let usual = Usual {
            image: fitted(
                self.size(),
                Rect {
                    x: MARGIN,
                    y: MARGIN,
                    width: inside,
                    height: half - MARGIN - GAP / 2.0,
                },
            )
            .1,
            words: Rect {
                x: MARGIN,
                y: half + GAP / 2.0,
                width: inside,
                height: size.1 - MARGIN - half - GAP / 2.0,
            },
            margin: MARGIN,
        };
        let mut pages: Vec<PdfPage> = Vec::new();
        for &id in slides {
            cancelled(progress)?;
            let slide = self.part(self.slide_part(id)?)?;
            let notes = slide
                .of_kind("/notesSlide")
                .map(|name| self.part(name))
                .transpose()?;
            let number = self.number_of(id)?;
            let problems = RefCell::new(Vec::new());
            let sheet =
                self.with_master_canvas(master, notes.as_deref(), number, &problems, |canvas| {
                    canvas.sheet(notes.as_deref(), size, Some(&usual))
                })?;
            for what in problems.into_inner() {
                self.report(id, what);
            }
            let mut page = PdfPage {
                width,
                height,
                objects: super::layer_objects(&sheet.layers, &place, area, options),
                links: Vec::new(),
                bookmark: Some(self.called(id)),
            };
            if let Some(image) = sheet.image {
                let (to_image, covered) = fitted(self.size(), super::mapped(image, &place));
                let index = pages.len();
                let placed =
                    self.placed(id, &to_image, covered, options, index, &|_| None, slides)?;
                page.objects.extend(placed.objects);
                page.links.extend(placed.links);
                page.objects
                    .extend(outline_over(&sheet, &place, area, options));
                if options.frames {
                    page.objects.push(frame(covered));
                }
            }
            let mut words = sheet.words.into_iter().map(|steps| PdfObject {
                steps,
                place,
                clip: None,
                tag: PdfTag::Text,
            });
            page.objects
                .extend(words.next().filter(|w| !w.steps.is_empty()));
            pages.push(page);
            pages.extend(words.map(|object| PdfPage {
                width,
                height,
                objects: vec![object],
                ..PdfPage::default()
            }));
        }
        Ok(pages)
    }

    /// Each slide's number and title, with its body text under it.
    pub(super) fn outline_pages(
        &mut self,
        slides: &[SlideId],
        options: &ExportOptions,
    ) -> Result<Vec<PdfPage>, PptxError> {
        let (width, height) = options.paper.size();
        let whole = Rect {
            x: MARGIN,
            y: MARGIN,
            width: width - 2.0 * MARGIN,
            height: height - 2.0 * MARGIN,
        };
        let numbers: Vec<(SlideId, String, usize)> = self
            .slides()
            .zip(1..)
            .map(|(s, n)| (s.id, s.name.clone(), n))
            .collect();
        let mut flow = Flow::new(whole, MARGIN, whole.height);
        for &id in slides {
            let Some((_, title, number)) = numbers.iter().find(|(s, ..)| *s == id) else {
                continue;
            };
            let mut words = vec![Words {
                text: format!("{number}\u{a0}\u{a0}{title}"),
                size: OUTLINE_TITLE_SIZE,
                bold: true,
                inset: 0.0,
            }];
            words.extend(self.body_words(id)?.into_iter().map(|(level, text)| Words {
                text,
                size: NOTES_SIZE,
                bold: false,
                inset: LEVEL * f64::from(level + 1),
            }));
            flow.add(self.fonts(), &words)?;
        }
        Ok(flow
            .finish()
            .into_iter()
            .map(|sheet| PdfPage {
                width,
                height,
                objects: written(sheet).into_iter().collect(),
                ..PdfPage::default()
            })
            .collect())
    }

    /// The paragraphs of the slide's body placeholders with their levels.
    fn body_words(&self, id: SlideId) -> Result<Vec<(u32, String)>, PptxError> {
        let slide = self.part(self.slide_part(id)?)?;
        let doc = &slide.doc;
        let Some(tree) = shapes::tree(doc) else {
            return Ok(Vec::new());
        };
        let mut found = Vec::new();
        for shape in shapes::children(doc, tree) {
            let body = shape
                .placeholder
                .as_ref()
                .is_some_and(|p| matches!(p.kind.as_str(), "body" | "obj" | "subTitle"));
            let Some(text) = xml::child(doc, shape.node, "txBody").filter(|_| body) else {
                continue;
            };
            for paragraph in doc.children(text).filter(|&c| xml::local(doc, c) == "p") {
                let words = shapes::paragraph_text(doc, paragraph).replace('\n', " ");
                if words.trim().is_empty() {
                    continue;
                }
                let level = xml::a_child(doc, paragraph, "pPr")
                    .and_then(|p| xml::number(doc, p, "lvl"))
                    .unwrap_or(0);
                found.push((level, words));
            }
        }
        Ok(found)
    }
}

/// The line of the slide image's box, drawn again over the slide.
fn outline_over(
    sheet: &Sheet,
    place: &Transform,
    clip: Rect,
    options: &ExportOptions,
) -> Vec<PdfObject> {
    let Some(under) = sheet.image_layer.and_then(|at| sheet.layers.get(at..=at)) else {
        return Vec::new();
    };
    let mut over = super::layer_objects(under, place, clip, options);
    for object in &mut over {
        object
            .steps
            .retain(|step| matches!(step, Step::Stroke { .. }));
    }
    over.retain(|object| !object.steps.is_empty());
    over
}

/// A sheet's lines as one object read as text.
fn written(steps: Vec<kernkraft_scene::Step>) -> Option<PdfObject> {
    (!steps.is_empty()).then(|| PdfObject {
        steps,
        place: Transform::default(),
        clip: None,
        tag: PdfTag::Text,
    })
}
