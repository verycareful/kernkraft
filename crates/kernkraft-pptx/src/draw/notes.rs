// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Notes pages and handout sheets, drawn through the notes and handout masters
//! (ECMA-376 Part 1, 19.3.1.27 and 19.3.1.24). A notes slide stands to the
//! notes master as a slide to its layout; a slide with no notes shows what the
//! master's `hf` asks for, as does a handout sheet.

use std::ops::Range;

use kernkraft_drawing::{composed, text_steps_of, turned, Frame, Surroundings, TextPlace};
use kernkraft_scene::{Rect, Step, Transform};

use crate::deck::Part;
use crate::edit::furniture::{enabled, NOTES_KINDS};
use crate::shapes::{self, Shape};
use crate::{xml, Kind, Layer, Origin, PptxError, TargetPart};

use super::{translation, Canvas, LocalText, Source};

/// What adding up heights can round away.
const ROUNDING: f64 = 1e-6;

/// A notes page or a handout sheet, in the points of the master's page.
pub(crate) struct Sheet {
    /// All but the slide's picture and the notes' words.
    pub layers: Vec<Layer>,
    /// Where the slide's picture goes.
    pub image: Option<Rect>,
    /// The layer of the box the picture goes in, where the page draws one.
    pub image_layer: Option<usize>,
    /// The notes' words: those of this page first, then those of each page
    /// they run on to.
    pub words: Vec<Vec<Step>>,
}

/// Where a notes page's picture and words stand where no part says, and the
/// blank edge of a page the words run on to.
#[derive(Clone, Copy)]
pub(crate) struct Usual {
    pub image: Rect,
    pub words: Rect,
    pub margin: f64,
}

impl Canvas<'_> {
    /// The notes page of `notes`, or of a slide with none; with no `usual`,
    /// what a handout sheet shows beside its slides.
    pub fn sheet(
        &self,
        notes: Option<&Part>,
        size: (f64, f64),
        usual: Option<&Usual>,
    ) -> Result<Sheet, PptxError> {
        let master = &self.layout.master.part;
        let mut sheet = Sheet {
            layers: vec![self.background_over(notes.unwrap_or(master), size)?],
            image: None,
            image_layer: None,
            words: Vec::new(),
        };
        let mut texts = Vec::new();
        let shows =
            notes.is_none_or(|n| xml::flag(&n.doc, n.doc.root(), "showMasterSp") != Some(false));
        if shows {
            let source = Source {
                part: master,
                origin: Origin::Master,
            };
            self.tree(source, &mut sheet.layers, &mut texts)?;
        }
        let source = match notes {
            Some(part) => Source {
                part,
                origin: Origin::Slide,
            },
            None => Source {
                part: master,
                origin: Origin::Master,
            },
        };
        let asked = enabled(&master.doc, &NOTES_KINDS).unwrap_or_default();
        let Some(tree) = shapes::tree(&source.part.doc) else {
            return Ok(sheet);
        };
        for shape in shapes::children(&source.part.doc, tree) {
            if shape.hidden {
                continue;
            }
            let kind = shape.placeholder.as_ref().map(|p| p.kind.clone());
            let kind = kind.as_deref();
            // The master's own shapes are drawn already, and of its
            // placeholders a page with no notes takes only what is asked for.
            let unasked = notes.is_none()
                && !kind.is_some_and(|k| (k == "sldImg" && usual.is_some()) || asked.contains(&k));
            if unasked {
                continue;
            }
            if let (Some("sldImg"), Some(usual)) = (kind, usual) {
                let frame = self.frame_of(source, &shape)?;
                sheet.image = Some(frame.map_or(usual.image, |f| f.rect));
                if frame.is_none() {
                    continue;
                }
                sheet.image_layer = Some(sheet.layers.len());
            }
            match (kind, usual) {
                (Some("body"), Some(usual)) if sheet.words.is_empty() => {
                    self.notes_body(source, &shape, size, usual, &mut sheet)?;
                }
                _ => match self.object(source, &shape, &mut texts) {
                    Ok(Some(layer)) => sheet.layers.push(layer),
                    Ok(None) => {}
                    Err(error) => self.report(format!("{}: {error}", shape.name)),
                },
            }
        }
        Ok(sheet)
    }

    /// The box the notes are written in as a layer, and its words cut into
    /// pages between lines.
    fn notes_body(
        &self,
        source: Source<'_>,
        shape: &Shape,
        page: (f64, f64),
        usual: &Usual,
        sheet: &mut Sheet,
    ) -> Result<(), PptxError> {
        let frame = self
            .frame_of(source, shape)?
            .unwrap_or_else(|| Frame::upright(usual.words));
        let size = Frame {
            rect: Rect {
                x: 0.0,
                y: 0.0,
                ..frame.rect
            },
            ..frame
        };
        // The box without its words, which are cut up below.
        let bare = Canvas {
            part: TargetPart::Background,
            ..*self
        };
        let (local, _) = bare.local(source, shape, size, None)?;
        let steps = turned(local.steps, &translation(frame.rect.x, frame.rect.y));
        sheet.layers.push(Layer {
            scene: kernkraft_scene::Layer::new(Self::layer_id(source.origin, shape.id), steps)?,
            origin: source.origin,
            shape: shape.id,
            rect: frame.rect,
            rotation: frame.rotation,
            flip_horizontal: frame.flip_horizontal,
            flip_vertical: frame.flip_vertical,
            kind: Kind::Shape,
            name: shape.name.clone(),
            alt: shape.alt.clone(),
        });
        let Some(text) = local.texts.first() else {
            return Ok(());
        };
        let pictures = |id: &str| self.picture(source.part, id);
        for (lines, shift) in pages_of(text, frame.rect, page.1, usual.margin) {
            let rect = Rect {
                x: text.at.x0 + frame.rect.x,
                y: text.at.y0 + frame.rect.y - shift,
                width: text.size.0,
                height: text.size.1,
            };
            let place = TextPlace {
                rect,
                transform: composed(&text.at, &translation(frame.rect.x, frame.rect.y - shift)),
            };
            let around = Surroundings {
                palette: self.palette(),
                frame: Frame::upright(rect),
                group: None,
                pictures: &pictures,
            };
            let drawn =
                text_steps_of(&text.text, &text.layout, self.fonts, &place, &around, lines)?;
            sheet.words.push(drawn);
        }
        Ok(())
    }
}

/// The lines of each page the words take, with how far up they move: the
/// first page is filled to the foot of the box, the rest from margin to
/// margin. A page takes at least a line.
fn pages_of(text: &LocalText, frame: Rect, height: f64, margin: f64) -> Vec<(Range<usize>, f64)> {
    let layout = &text.layout;
    let a = layout.to_box;
    let line_space = Transform {
        xx: a.xx,
        xy: a.xy,
        x0: a.x0,
        yx: a.yx,
        yy: a.yy,
        y0: a.y0,
    };
    let map = composed(
        &composed(&line_space, &text.at),
        &translation(frame.x, frame.y),
    );
    let mut pages = Vec::new();
    let (mut first, mut shift) = (0, 0.0);
    let mut foot = frame.y + frame.height;
    let shown = layout.shown.min(layout.lines.len());
    for (at, line) in layout.lines.iter().take(shown).enumerate() {
        let r = line.rect;
        let top = map.apply((r.x, r.y)).1;
        let bottom = map.apply((r.x, r.y + r.height)).1;
        if at > first && bottom - shift > foot + ROUNDING {
            pages.push((first..at, shift));
            (first, shift, foot) = (at, top - margin, height - margin);
        }
    }
    pages.push((first..shown, shift));
    pages
}
