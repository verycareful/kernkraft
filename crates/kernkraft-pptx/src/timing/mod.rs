// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)
//! A slide's animations: the timing tree (ECMA-376 Part 1, 19.5) read into a
//! timeline that says what every animated shape looks like at any moment.
//! Nodes this build does not play stay in the slide part untouched.

mod filter;
mod formula;
mod path;
mod play;
#[cfg(test)]
mod tests;
mod tree;

use std::cell::RefCell;
use std::collections::BTreeMap;

use kernkraft_drawing::LinearRgba;

use crate::{Deck, Origin, PptxError, SlideId};
use tree::Tree;

/// The part of a shape an effect works on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum TargetPart {
    Shape,
    Background,
    /// First and last paragraph, both counted from 0 and included.
    Paragraphs(u32, u32),
    /// First and last character, both counted from 0 and included.
    Characters(u32, u32),
    /// The shape of this id inside a group: what a picture of the group is
    /// cut into. No effect names it.
    Member(u32),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Target {
    pub shape: u32,
    pub part: TargetPart,
}

/// An entrance or exit that shows only some of a shape.
#[derive(Debug, Clone, PartialEq)]
pub struct Clip {
    /// The filter's name, such as `wipe` or `wheel`.
    pub filter: String,
    /// What stands in the filter's brackets, such as `down` or `1`.
    pub subtype: String,
    /// How far the effect has run, from 0 to 1.
    pub progress: f64,
    /// Whether the shape is leaving rather than arriving.
    pub out: bool,
}

impl Clip {
    /// The areas of the target that show, as polygons in fractions of its box.
    /// A filter this build does not know shows the whole of it.
    pub fn shown(&self) -> Vec<Vec<(f64, f64)>> {
        filter::shown(self)
    }
}

/// A colour change under way.
#[derive(Debug, Clone, PartialEq)]
pub struct Tint {
    /// The property changed, as the file names it: `fillcolor`,
    /// `style.color` or `stroke.color`.
    pub attribute: String,
    pub from: Option<LinearRgba>,
    pub to: Option<LinearRgba>,
    /// Shifts in hue (degrees), saturation and luminance (fractions) to add
    /// to the shape's own colour at full progress.
    pub shift: [f64; 3],
    pub progress: f64,
}

/// One animated target at one moment. Places and sizes are fractions of the
/// slide's width and height.
#[derive(Debug, Clone, PartialEq)]
pub struct LayerFrame {
    pub target: Target,
    pub visible: bool,
    pub opacity: f64,
    pub centre: (f64, f64),
    pub size: (f64, f64),
    /// Degrees clockwise added to the shape's own rotation.
    pub rotation: f64,
    pub clip: Option<Clip>,
    pub tints: Vec<Tint>,
    /// Other properties set on the target, such as `style.fontWeight`.
    pub styles: BTreeMap<String, String>,
}

/// What the animated targets of a slide look like. A shape not listed is as
/// the slide draws it.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Frame {
    pub layers: Vec<LayerFrame>,
}

/// A sequence started by clicking a shape, not by advancing the show.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Fired {
    /// Index into [`Timeline::triggers`].
    pub sequence: usize,
    /// How many times its shape has been clicked.
    pub clicks: usize,
    /// Milliseconds since the last of those clicks.
    pub ms: f64,
}

/// Where the show stands on a slide.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct State {
    /// Clicks made on this slide, 0 before the first.
    pub step: usize,
    pub fired: Vec<Fired>,
}

/// A slide's animations, ready to ask for any moment.
pub struct Timeline {
    tree: Tree,
    /// Each shape's centre and size, as fractions of the slide.
    geometry: BTreeMap<u32, [f64; 4]>,
    /// The slide's size in points, for distances along a motion path.
    slide: (f64, f64),
}

impl Deck {
    /// The animations of a slide.
    pub fn timeline(&mut self, id: SlideId) -> Result<Timeline, PptxError> {
        let drawing = self.layers(id)?;
        let (width, height) = self.size();
        let inner = self.members(id)?;
        let geometry = drawing
            .layers
            .iter()
            .filter(|l| l.origin == Origin::Slide)
            .map(|l| (l.shape, l.rect))
            .chain(inner.iter().map(|m| (m.id, m.rect)))
            .map(|(shape, r)| {
                let centre = (r.x + r.width / 2.0, r.y + r.height / 2.0);
                let place = [
                    centre.0 / width,
                    centre.1 / height,
                    r.width / width,
                    r.height / height,
                ];
                (shape, place)
            })
            .collect();
        let problems = RefCell::new(Vec::new());
        let tree = self.with_canvas(id, &problems, |canvas, part| {
            let palette = canvas.palette();
            let colour = |doc: &_, node| {
                kernkraft_drawing::Colour::inside(doc, node)
                    .and_then(|c| c.map(|c| c.resolve(&palette)).transpose())
                    .unwrap_or_else(|e| {
                        canvas.report(format!("an animation colour was not read: {e}"));
                        None
                    })
            };
            Ok(tree::read(&part.doc, &colour, &mut |what| {
                canvas.report(what)
            }))
        })?;
        for what in problems.into_inner() {
            self.report(id, what);
        }
        Ok(Timeline {
            tree,
            geometry,
            slide: (width, height),
        })
    }
}

impl Timeline {
    /// Clicks the slide waits for before the show moves on.
    pub fn clicks(&self) -> usize {
        self.tree.main.len() - usize::from(self.tree.starts_alone)
    }

    /// The shapes that start a sequence of their own when clicked, each with
    /// the number of clicks its sequence takes.
    pub fn triggers(&self) -> Vec<(u32, usize)> {
        self.tree
            .triggered
            .iter()
            .map(|s| (s.shape, s.steps.len()))
            .collect()
    }

    /// Milliseconds the effects of a step run for; infinite where one repeats
    /// until the next click.
    pub fn duration(&self, step: usize) -> f64 {
        self.group(step).map_or(0.0, tree::span)
    }

    /// Milliseconds the effects of click `clicks` of the triggered sequence
    /// `sequence` run for.
    pub fn fired_duration(&self, sequence: usize, clicks: usize) -> f64 {
        self.tree
            .triggered
            .get(sequence)
            .and_then(|s| s.steps.get(clicks.checked_sub(1)?))
            .map_or(0.0, tree::span)
    }

    /// The slide `ms` milliseconds into the step `state` is at.
    pub fn at(&self, state: &State, ms: f64) -> Frame {
        play::frame(self, state, ms)
    }

    fn group(&self, step: usize) -> Option<&tree::Node> {
        let index = if self.tree.starts_alone {
            Some(step)
        } else {
            step.checked_sub(1)
        };
        index.and_then(|i| self.tree.main.get(i))
    }
}
