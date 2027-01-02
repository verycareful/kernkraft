// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! The Morph transition (MS-PPTX `p159:morph`): the objects of the slide
//! left become those of the slide arriving. A frame is a list of layers to
//! paint together, back to front, each drawn anew where its shape changes.

mod blend;
mod pair;
mod words;

use std::f64::consts::PI;

use kernkraft_drawing::turned;
use kernkraft_scene::{BlendMode, LayerId, Rect, Step, Transform};

use crate::draw::model3d::{filling, turning_picture, Subject};
use crate::draw::Placed;
use crate::{
    Deck, Kind, Layer, MorphBy, Origin, PptxError, ShowState, SlideDrawing, SlideId, TargetPart,
};
use words::Units;

/// One layer of a frame.
#[derive(Clone)]
pub struct MorphLayer {
    pub scene: kernkraft_scene::Layer,
    /// Where the object stood when its steps were made. The app carries the
    /// picture from this box to `rect`.
    pub drawn: Rect,
    /// Where it stands now, before it is turned about its middle.
    pub rect: Rect,
    pub rotation: f64,
    pub flip_horizontal: bool,
    pub flip_vertical: bool,
    pub opacity: f64,
    pub origin: Origin,
    pub shape: u32,
}

#[derive(Clone, Default)]
pub struct MorphFrame {
    pub layers: Vec<MorphLayer>,
}

/// An object of one of the two slides, as the animations leave or find it.
struct Object {
    layer: Layer,
    /// Where it stands: its layer's box, unless an animation moved it.
    rect: Rect,
    rotation: f64,
    opacity: f64,
    /// Its words as shown, a line each.
    text: String,
    /// The 3-D model it shows, where it shows one.
    model: Option<Subject>,
}

struct Item {
    from: Option<usize>,
    to: Option<usize>,
    /// The two texts cut into words or letters, where the Morph matches them.
    units: Option<(Units, Units)>,
}

/// A Morph between two slides, ready to ask for any moment.
pub struct Morph {
    from: Vec<Object>,
    to: Vec<Object>,
    /// Back to front, as the arriving slide paints, what only leaves kept
    /// near where it was.
    items: Vec<Item>,
    duration: f64,
}

/// Marks the layers of what is leaving, so that no two of a frame share a
/// number.
const LEAVING: u64 = 1 << 63;

/// The share of the way gone `ms` into `duration`, slow at both ends.
fn eased(ms: f64, duration: f64) -> f64 {
    let share = if duration > 0.0 {
        (ms / duration).clamp(0.0, 1.0)
    } else {
        1.0
    };
    match share {
        s if s <= 0.0 => 0.0,
        s if s >= 1.0 => 1.0,
        s => (1.0 - (PI * s).cos()) / 2.0,
    }
}

/// The text of a drawing apart from the rest of it.
fn split(steps: &[Step]) -> (Vec<Step>, Vec<Step>) {
    let (mut shape, mut letters) = (Vec::new(), Vec::new());
    for step in steps {
        match step {
            Step::Glyphs { .. } => letters.push(step.clone()),
            Step::Group {
                steps,
                opacity,
                blend,
                clip,
                effects,
            } => {
                let (under, over) = split(steps);
                for (part, into) in [(under, &mut shape), (over, &mut letters)] {
                    if !part.is_empty() {
                        into.push(Step::Group {
                            steps: part,
                            opacity: *opacity,
                            blend: *blend,
                            clip: clip.clone(),
                            effects: effects.clone(),
                        });
                    }
                }
            }
            _ => shape.push(step.clone()),
        }
    }
    (shape, letters)
}

/// `steps` carried by `shift` and see-through to `opacity`.
fn ghost(steps: &[Step], shift: (f64, f64), opacity: f64) -> Option<Step> {
    let by = Transform {
        x0: shift.0,
        y0: shift.1,
        ..Transform::default()
    };
    (!steps.is_empty() && opacity > 0.0).then(|| Step::Group {
        steps: turned(steps.to_vec(), &by),
        opacity,
        blend: BlendMode::Normal,
        clip: None,
        effects: Vec::new(),
    })
}

fn middle(r: Rect) -> (f64, f64) {
    (r.x + r.width / 2.0, r.y + r.height / 2.0)
}

impl Object {
    fn shown(&self, id: u64, opacity: f64) -> MorphLayer {
        let mut scene = self.layer.scene.clone();
        scene.id = LayerId(id);
        MorphLayer {
            scene,
            drawn: self.layer.rect,
            rect: self.rect,
            rotation: self.rotation,
            flip_horizontal: self.layer.flip_horizontal,
            flip_vertical: self.layer.flip_vertical,
            opacity: opacity * self.opacity,
            origin: self.layer.origin,
            shape: self.layer.shape,
        }
    }
}

/// The layer of one model seen two ways, drawn anew from where it is `t` of
/// the way. `None` where it cannot be drawn.
fn turned_model(a: &Object, b: &Object, t: f64) -> Result<Option<MorphLayer>, PptxError> {
    let (Some(m), Some(n)) = (&a.model, &b.model) else {
        return Ok(None);
    };
    if !m.same_model(n) {
        return Ok(None);
    }
    let between = blend::rect(a.layer.rect, b.layer.rect, t);
    let Some((picture, size)) = turning_picture(m, n, t, (between.width, between.height)) else {
        return Ok(None);
    };
    // How much an animation has grown each of the two.
    let grown = |o: &Object| {
        let share = |now: f64, was: f64| if was > 0.0 { now / was } else { 1.0 };
        (
            share(o.rect.width, o.layer.rect.width),
            share(o.rect.height, o.layer.rect.height),
        )
    };
    let (p, q) = (grown(a), grown(b));
    let around = |middle: (f64, f64), size: (f64, f64)| Rect {
        x: middle.0 - size.0 / 2.0,
        y: middle.1 - size.1 / 2.0,
        width: size.0,
        height: size.1,
    };
    let drawn = around(middle(between), size);
    let rect = around(
        middle(blend::rect(a.rect, b.rect, t)),
        (
            size.0 * blend::number(p.0, q.0, t),
            size.1 * blend::number(p.1, q.1, t),
        ),
    );
    let steps = vec![filling(picture, drawn)];
    Ok(Some(MorphLayer {
        scene: kernkraft_scene::Layer::new(b.layer.scene.id, steps)?,
        drawn,
        rect,
        rotation: turn_between(a.rotation, b.rotation, t),
        flip_horizontal: b.layer.flip_horizontal,
        flip_vertical: b.layer.flip_vertical,
        opacity: blend::number(a.opacity, b.opacity, t),
        origin: b.layer.origin,
        shape: b.layer.shape,
    }))
}

/// The rotation `t` of the way from `a` to `b`, the shorter way round.
fn turn_between(a: f64, b: f64, t: f64) -> f64 {
    a + ((b - a + 180.0).rem_euclid(360.0) - 180.0) * t
}

/// The layer of a pair `t` of the way, or `None` where the two cannot be
/// turned into each other and fade instead.
fn joined(
    a: &Object,
    b: &Object,
    units: Option<&(Units, Units)>,
    t: f64,
) -> Result<Option<MorphLayer>, PptxError> {
    if a.layer.flip_horizontal != b.layer.flip_horizontal
        || a.layer.flip_vertical != b.layer.flip_vertical
    {
        return Ok(None);
    }
    if let Some(layer) = turned_model(a, b, t)? {
        return Ok(Some(layer));
    }
    let (under, over) = split(&a.layer.scene.steps);
    let (under2, over2) = split(&b.layer.scene.steps);
    let Some(mut steps) = blend::steps(&under, &under2, t) else {
        return Ok(None);
    };
    let drawn = blend::rect(a.layer.rect, b.layer.rect, t);
    let from = |r: Rect| {
        let (now, then) = (middle(drawn), middle(r));
        (now.0 - then.0, now.1 - then.1)
    };
    let (left, arrived) = (from(a.layer.rect), from(b.layer.rect));
    if let Some((u, v)) = units {
        steps.extend(words::between(u, v, t, left, arrived));
    } else if let Some(text) = blend::steps(&over, &over2, t) {
        steps.extend(text);
    } else {
        steps.extend(ghost(&over, left, 1.0 - t));
        steps.extend(ghost(&over2, arrived, t));
    }
    Ok(Some(MorphLayer {
        scene: kernkraft_scene::Layer::new(b.layer.scene.id, steps)?,
        drawn,
        rect: blend::rect(a.rect, b.rect, t),
        rotation: turn_between(a.rotation, b.rotation, t),
        flip_horizontal: b.layer.flip_horizontal,
        flip_vertical: b.layer.flip_vertical,
        opacity: blend::number(a.opacity, b.opacity, t),
        origin: b.layer.origin,
        shape: b.layer.shape,
    }))
}

impl Morph {
    /// Milliseconds the transition takes.
    pub fn duration(&self) -> f64 {
        self.duration
    }

    /// The shapes of the slides' own that become each other, and those that
    /// only leave or only arrive, in the order they are painted.
    pub fn pairs(&self) -> Vec<(Option<u32>, Option<u32>)> {
        let own = |objects: &[Object], at: Option<usize>| {
            at.and_then(|i| objects.get(i))
                .filter(|o| o.layer.origin == Origin::Slide)
                .map(|o| o.layer.shape)
        };
        self.items
            .iter()
            .map(|item| (own(&self.from, item.from), own(&self.to, item.to)))
            .filter(|pair| *pair != (None, None))
            .collect()
    }

    /// The frame `ms` milliseconds in.
    pub fn at(&self, ms: f64) -> Result<MorphFrame, PptxError> {
        let t = eased(ms, self.duration);
        let mut layers = Vec::with_capacity(self.items.len());
        for item in &self.items {
            let a = item.from.and_then(|i| self.from.get(i));
            let b = item.to.and_then(|i| self.to.get(i));
            match (a, b) {
                (Some(a), Some(b)) => {
                    if t <= 0.0 {
                        layers.push(a.shown(b.layer.scene.id.0, 1.0));
                    } else if t >= 1.0 {
                        layers.push(b.shown(b.layer.scene.id.0, 1.0));
                    } else if let Some(layer) = joined(a, b, item.units.as_ref(), t)? {
                        layers.push(layer);
                    } else {
                        // The background stays solid under the one arriving.
                        let stays = b.layer.kind == Kind::Background;
                        let leaving = if stays { 1.0 } else { 1.0 - t };
                        layers.push(a.shown(a.layer.scene.id.0 | LEAVING, leaving));
                        layers.push(b.shown(b.layer.scene.id.0, t));
                    }
                }
                (Some(a), None) => layers.push(a.shown(a.layer.scene.id.0 | LEAVING, 1.0 - t)),
                (None, Some(b)) => layers.push(b.shown(b.layer.scene.id.0, t)),
                (None, None) => {}
            }
        }
        layers.retain(|l| l.opacity > 0.0);
        Ok(MorphFrame { layers })
    }
}

/// The items in paint order: the arriving slide's, with what only leaves put
/// before what was painted after it.
fn order(partner: &[Option<usize>], leaving: usize) -> Vec<Item> {
    let mut gone = vec![true; leaving];
    for &i in partner.iter().flatten() {
        gone[i] = false;
    }
    let item = |from, to| Item {
        from,
        to,
        units: None,
    };
    let mut items = Vec::new();
    let mut next = 0;
    for (j, &from) in partner.iter().enumerate() {
        let bound = from.unwrap_or(j + 1).min(leaving);
        while next < bound {
            if gone[next] {
                items.push(item(Some(next), None));
            }
            next += 1;
        }
        items.push(item(from, Some(j)));
    }
    items.extend(
        (next..leaving)
            .filter(|&i| gone[i])
            .map(|i| item(Some(i), None)),
    );
    items
}

impl Deck {
    /// The objects of a slide as they look once its animations have run, or
    /// before any has.
    fn morph_objects(&mut self, id: SlideId, ended: bool) -> Result<Vec<Object>, PptxError> {
        let drawing = self.layers(id)?;
        let timeline = self.timeline(id)?;
        let step = if ended { timeline.clicks() } else { 0 };
        let length = timeline.duration(step);
        let ms = if ended && length.is_finite() {
            length
        } else {
            0.0
        };
        let state = ShowState {
            step,
            fired: Vec::new(),
        };
        let frame = timeline.at(&state, ms);
        let (width, height) = self.size();
        let SlideDrawing { layers, texts } = &*drawing;
        let mut objects = Vec::with_capacity(layers.len());
        for layer in layers {
            let own = layer.origin == Origin::Slide;
            let animated = frame.layers.iter().find(|f| {
                own && f.target.shape == layer.shape && f.target.part == TargetPart::Shape
            });
            if animated.is_some_and(|f| !f.visible || f.opacity <= 0.0) {
                continue;
            }
            let (mut rect, mut rotation, mut opacity) = (layer.rect, layer.rotation, 1.0);
            if let Some(f) = animated {
                let (w, h) = (f.size.0 * width, f.size.1 * height);
                rect = Rect {
                    x: f.centre.0 * width - w / 2.0,
                    y: f.centre.1 * height - h / 2.0,
                    width: w,
                    height: h,
                };
                rotation += f.rotation;
                opacity = f.opacity;
            }
            let text = texts
                .iter()
                .filter(|t| t.origin == layer.origin && t.shape == layer.shape)
                .flat_map(|t| t.lines.iter().map(|l| l.text.as_str()))
                .collect::<Vec<_>>()
                .join("\n");
            let model = if own && layer.kind == Kind::Model {
                self.model_subject(id, layer.shape)?
            } else {
                None
            };
            objects.push(Object {
                model,
                layer: layer.clone(),
                rect,
                rotation,
                opacity,
                text,
            });
        }
        Ok(objects)
    }

    /// The Morph from the slide `from`, as its animations leave it, to the
    /// slide `to`, as it arrives. How it matches text and how long it takes
    /// are those of `to`'s transition.
    pub fn morph(&mut self, from: SlideId, to: SlideId) -> Result<Morph, PptxError> {
        let transition = self.transition(to)?;
        let leaving = self.morph_objects(from, true)?;
        let arriving = self.morph_objects(to, false)?;
        let partner = pair::pairs(&leaving, &arriving);
        let mut items = order(&partner, leaving.len());
        if transition.morph_by != MorphBy::Object {
            let letters = transition.morph_by == MorphBy::Character;
            for item in &mut items {
                let (Some(i), Some(j)) = (item.from, item.to) else {
                    continue;
                };
                let (a, b) = (&leaving[i], &arriving[j]);
                if a.layer.origin != Origin::Slide || a.text.is_empty() || b.text.is_empty() {
                    continue;
                }
                let texts = |deck: &mut Deck, id, layer: &Layer| -> Result<Vec<Placed>, _> {
                    deck.layer_texts(id, layer.scene.id.0)
                };
                let before = texts(self, from, &a.layer)?;
                let after = texts(self, to, &b.layer)?;
                item.units = Units::of(&a.layer.scene.steps, &before, letters).zip(Units::of(
                    &b.layer.scene.steps,
                    &after,
                    letters,
                ));
            }
        }
        Ok(Morph {
            from: leaving,
            to: arriving,
            items,
            duration: transition.duration,
        })
    }
}
