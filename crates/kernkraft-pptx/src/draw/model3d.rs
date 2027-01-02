// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! A 3-D model drawn into its frame, or the picture stored of it where the
//! model cannot be drawn.

use std::sync::Arc;

use kernkraft_drawing::Frame;
use kernkraft_model3d::{reach, render, Model, ModelView, MAX_PIXELS};
use kernkraft_opc::{NodeId, PartName};
use kernkraft_scene::{Adjust, Bitmap, Crop, Rect, Step, Transform};

use crate::deck::{Part, SlideId};
use crate::model3d::{between, dragged, element, ModelFrame};
use crate::shapes;
use crate::xml;
use crate::{Deck, Kind, PptxError};

use super::{Canvas, Local, Source};

/// Canvas pixels to a point of the slide: a 960 point wide slide comes out
/// 2880 pixels wide, sharp on a full high definition screen and on a zoom of
/// half as much again.
pub const PIXELS_PER_POINT: f64 = 3.0;
/// The longest side a model is drawn at, which holds a render under 70 MiB.
pub const LONGEST_SIDE: f64 = 2048.0;
/// The same for a model on the move, which is drawn many times a second.
pub const MOVING_PIXELS_PER_POINT: f64 = 1.5;
pub const MOVING_LONGEST_SIDE: f64 = 1024.0;

/// A model as a slide shows it: the part that holds it, and what its frame
/// says.
pub(crate) struct Subject {
    part: PartName,
    model: Arc<Model>,
    frame: ModelFrame,
}

impl Subject {
    /// Whether both show the model of one part.
    pub(crate) fn same_model(&self, other: &Subject) -> bool {
        self.part == other.part
    }
}

/// What a model on a slide can be asked to show.
#[derive(Debug, Clone, PartialEq)]
pub struct ModelInfo {
    /// The turns about x, y and z it stands at, in degrees.
    pub turns: [f64; 3],
    /// Each animation the model carries: its name and its seconds.
    pub animations: Vec<(String, f64)>,
}

/// A view of a model that is not the one stored.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct ModelLook {
    /// The turns to start from; the stored ones where absent.
    pub turns: Option<[f64; 3]>,
    /// Degrees dragged about the screen's vertical and horizontal.
    pub drag: (f64, f64),
    /// The animation and the seconds into it.
    pub animation: Option<(usize, f64)>,
    /// Drawn small, for a model on the move.
    pub moving: bool,
}

/// A model drawn for an app to show over its frame.
pub struct ModelShot {
    pub bitmap: Bitmap,
    /// The frame's size in points; its middle stays where it is.
    pub size: (f64, f64),
    pub turns: [f64; 3],
}

/// The model `t` of the way from `a`'s view to `b`'s, `height` points being a
/// window's height: its picture and the size of its frame.
pub(crate) fn turning_picture(
    a: &Subject,
    b: &Subject,
    t: f64,
    window: (f64, f64),
) -> Option<(Arc<Bitmap>, (f64, f64))> {
    let frame = between(&a.frame, &b.frame, t);
    let size = match frame.viewport {
        Some(_) => size_of(&b.model, &frame, window.1)?,
        None => window,
    };
    let picture = picture_of(
        &b.model,
        &frame,
        size,
        MOVING_PIXELS_PER_POINT,
        MOVING_LONGEST_SIDE,
        None,
    )
    .ok()?;
    Some((Arc::new(picture), size))
}

/// The size a frame of `width` by `height` points is drawn at, and the pixels
/// to a point that gives.
fn pixels(width: f64, height: f64, per_point: f64, longest: f64) -> (u32, u32, f64) {
    let side = width.max(height).max(f64::MIN_POSITIVE);
    let scale = per_point.min(longest / side);
    let across = (width * scale).round().max(1.0) as u32;
    let down = (height * scale).round().max(1.0) as u32;
    (across, down, scale)
}

/// The viewport of a frame `height` points tall, in points.
fn viewport(frame: &ModelFrame, height: f64) -> f64 {
    frame.viewport.unwrap_or(height)
}

fn view(frame: &ModelFrame, height: f64, scale: f64, centre: [f64; 2]) -> ModelView {
    ModelView {
        place: frame.place(),
        eye: frame.eye,
        lighting: frame.lighting.clone(),
        viewport: viewport(frame, height) * scale,
        centre,
    }
}

/// The animation and the time in it the model stands at when it does not move.
fn resting(model: &Model, frame: &ModelFrame) -> Option<(usize, f64)> {
    let (id, share) = frame.poster?;
    Some((id, model.animations.get(id)?.duration * share))
}

/// The model in a frame of `size` points, at most `per_point` pixels to a
/// point and `longest` pixels a side. `animation` is the animation and the
/// seconds into it; without one the model rests at its poster frame.
pub fn picture_of(
    model: &Model,
    frame: &ModelFrame,
    size: (f64, f64),
    per_point: f64,
    longest: f64,
    animation: Option<(usize, f64)>,
) -> Result<Bitmap, kernkraft_model3d::Error> {
    let (width, height, scale) = pixels(size.0, size.1, per_point, longest);
    if u64::from(width) * u64::from(height) > MAX_PIXELS {
        return Err(kernkraft_model3d::Error::CanvasTooLarge { width, height });
    }
    let centre = [f64::from(width) / 2.0, f64::from(height) / 2.0];
    let view = view(frame, size.1, scale, centre);
    let posed = model.pose(animation.or_else(|| resting(model, frame)));
    let mut rgba = render(model, &posed, &view, width, height)?;
    // The painter takes straight alpha.
    for pixel in rgba.as_chunks_mut::<4>().0 {
        let alpha = u16::from(pixel[3]);
        if alpha > 0 && alpha < u16::from(u8::MAX) {
            for channel in &mut pixel[..3] {
                *channel = ((u16::from(*channel) * u16::from(u8::MAX) + alpha / 2) / alpha)
                    .min(u16::from(u8::MAX)) as u8;
            }
        }
    }
    Ok(Bitmap {
        width,
        height,
        rgba,
    })
}

/// The size in points of the frame that holds all the model covers as `frame`
/// says it is seen, with what the camera looks at in its middle. `height` is
/// the frame's present height, which a window keeps as its viewport.
pub fn size_of(model: &Model, frame: &ModelFrame, height: f64) -> Option<(f64, f64)> {
    let side = viewport(frame, height);
    let view = view(frame, height, 1.0, [0.0, 0.0]);
    let [across, down] = reach(&model.pose(resting(model, frame)), &view)?;
    Some((2.0 * across * side, 2.0 * down * side))
}

/// A picture that fills `rect`.
pub(crate) fn filling(image: Arc<Bitmap>, rect: Rect) -> Step {
    Step::Image {
        image,
        placement: Transform {
            xx: rect.width,
            xy: 0.0,
            x0: rect.x,
            yx: 0.0,
            yy: rect.height,
            y0: rect.y,
        },
        crop: Crop::default(),
        adjust: Adjust::default(),
    }
}

impl Canvas<'_> {
    /// The model in the graphic data `data`. `None` where neither it nor its
    /// stored picture can be shown.
    pub(super) fn model(
        &self,
        source: Source<'_>,
        data: NodeId,
        size: Frame,
    ) -> Result<Option<Local>, PptxError> {
        let doc = &source.part.doc;
        let Some(element) = doc
            .children(data)
            .find(|&c| xml::local(doc, c) == "model3d")
        else {
            return Ok(None);
        };
        let Some(frame) = ModelFrame::read(doc, element, self.palette())? else {
            self.report("3-D model: it names no model or camera".to_owned());
            return Ok(None);
        };
        let drawn = source
            .part
            .target(&frame.model)
            .ok_or_else(|| "its part is missing".to_owned())
            .and_then(|name| self.media.model(self.package, name))
            .and_then(|model| {
                for problem in &model.problems {
                    self.report(format!("3-D model: {problem}"));
                }
                picture_of(
                    &model,
                    &frame,
                    (size.rect.width, size.rect.height),
                    PIXELS_PER_POINT,
                    LONGEST_SIDE,
                    None,
                )
                .map_err(|e| e.to_string())
            });
        let image = match drawn {
            Ok(bitmap) => Arc::new(bitmap),
            Err(why) => {
                self.report(format!("3-D model shown as its stored picture: {why}"));
                match frame.picture.and_then(|id| self.picture(source.part, &id)) {
                    Some(stored) => stored.image,
                    None => return Ok(None),
                }
            }
        };
        Ok(Some(Local {
            steps: vec![filling(image, size.rect)],
            texts: Vec::new(),
        }))
    }
}

impl Canvas<'_> {
    /// The model the shape `shape` of `slide` shows, where it shows one that
    /// can be read.
    fn subject(&self, slide: &Part, shape: u32) -> Result<Option<Subject>, PptxError> {
        let doc = &slide.doc;
        let Some(element) = shapes::tree(doc)
            .and_then(|tree| shapes::find_shown(doc, tree, shape))
            .and_then(|(node, _)| element(doc, node))
        else {
            return Ok(None);
        };
        let Some(frame) = ModelFrame::read(doc, element, self.palette())? else {
            return Ok(None);
        };
        let Some(part) = slide.target(&frame.model) else {
            return Ok(None);
        };
        Ok(self
            .media
            .model(self.package, part)
            .ok()
            .map(|model| Subject {
                part: part.clone(),
                model,
                frame,
            }))
    }
}

impl Deck {
    pub(crate) fn model_subject(
        &mut self,
        slide: SlideId,
        shape: u32,
    ) -> Result<Option<Subject>, PptxError> {
        let problems = std::cell::RefCell::new(Vec::new());
        self.with_canvas(slide, &problems, |canvas, part| canvas.subject(part, shape))
    }

    fn shown_model(&mut self, slide: SlideId, shape: u32) -> Result<Subject, PptxError> {
        self.model_subject(slide, shape)?
            .ok_or_else(|| PptxError::Unsupported("a shape that is not a 3-D model".to_owned()))
    }

    /// The view and the animations of the model `shape` of `slide`.
    pub fn model_info(&mut self, slide: SlideId, shape: u32) -> Result<ModelInfo, PptxError> {
        let subject = self.shown_model(slide, shape)?;
        Ok(ModelInfo {
            turns: subject.frame.turns,
            animations: subject
                .model
                .animations
                .iter()
                .map(|a| (a.name.clone(), a.duration))
                .collect(),
        })
    }

    /// The model `shape` of `slide` seen as `look` says, without a change to
    /// the slide: what a drag or a playing animation shows.
    pub fn model_picture(
        &mut self,
        slide: SlideId,
        shape: u32,
        look: ModelLook,
    ) -> Result<ModelShot, PptxError> {
        let subject = self.shown_model(slide, shape)?;
        let shown = self
            .layers(slide)?
            .layers
            .iter()
            .find(|l| l.kind == Kind::Model && l.shape == shape)
            .map(|l| (l.rect.width, l.rect.height))
            .ok_or(PptxError::NoShape(shape))?;
        let (about_up, about_right) = look.drag;
        let turns = look.turns.unwrap_or(subject.frame.turns);
        let turns = if about_up == 0.0 && about_right == 0.0 {
            turns
        } else {
            dragged(turns, about_up, about_right)
        };
        let numbers = turns.iter().chain([&about_up, &about_right]);
        if numbers.into_iter().any(|t| !t.is_finite()) {
            return Err(PptxError::BadValue("a turn is not a number".to_owned()));
        }
        let frame = ModelFrame {
            turns,
            ..subject.frame
        };
        let size = match frame.viewport {
            Some(_) => size_of(&subject.model, &frame, shown.1)
                .ok_or_else(|| PptxError::BadValue("the model cannot be seen".to_owned()))?,
            None => shown,
        };
        let (per_point, longest) = if look.moving {
            (MOVING_PIXELS_PER_POINT, MOVING_LONGEST_SIDE)
        } else {
            (PIXELS_PER_POINT, LONGEST_SIDE)
        };
        let bitmap = picture_of(
            &subject.model,
            &frame,
            size,
            per_point,
            longest,
            look.animation,
        )
        .map_err(|e| PptxError::BadValue(e.to_string()))?;
        Ok(ModelShot {
            bitmap,
            size,
            turns,
        })
    }
}
