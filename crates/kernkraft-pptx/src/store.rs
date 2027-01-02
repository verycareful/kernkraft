// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Drawn slides, kept within a budget of bytes that counts their decoded
//! pictures. The least recently used go first.

use std::collections::HashSet;
use std::mem::size_of;
use std::sync::Arc;

use kernkraft_scene::{Bitmap, Paint, Path, Segment, Step};

use crate::{SlideDrawing, SlideId};

#[derive(Default)]
pub struct Store {
    budget: usize,
    held: usize,
    /// The most recently used last.
    slides: Vec<(SlideId, Arc<SlideDrawing>, usize)>,
}

impl Store {
    pub fn new(budget: usize) -> Store {
        Store {
            budget,
            ..Store::default()
        }
    }

    pub fn get(&mut self, id: SlideId) -> Option<Arc<SlideDrawing>> {
        let at = self.slides.iter().position(|s| s.0 == id)?;
        let entry = self.slides.remove(at);
        let drawing = entry.1.clone();
        self.slides.push(entry);
        Some(drawing)
    }

    /// Keeps the slide, unless it alone is over the budget.
    pub fn put(&mut self, id: SlideId, drawing: Arc<SlideDrawing>) {
        let size = size(&drawing);
        if size > self.budget {
            return;
        }
        while self.held + size > self.budget && !self.slides.is_empty() {
            self.held -= self.slides.remove(0).2;
        }
        self.held += size;
        self.slides.push((id, drawing, size));
    }

    /// Forgets a slide that would be drawn differently now.
    pub fn remove(&mut self, id: SlideId) {
        if let Some(at) = self.slides.iter().position(|s| s.0 == id) {
            self.held -= self.slides.remove(at).2;
        }
    }

    pub fn held(&self) -> usize {
        self.held
    }

    pub fn clear(&mut self) {
        self.slides.clear();
        self.held = 0;
    }
}

/// The bytes a drawn slide holds: its steps, and each of its pictures once.
fn size(drawing: &SlideDrawing) -> usize {
    let mut pictures = HashSet::new();
    drawing
        .layers
        .iter()
        .map(|l| steps_size(&l.scene.steps, &mut pictures))
        .sum()
}

/// The bytes of a picture not yet counted.
fn picture(image: &Arc<Bitmap>, seen: &mut HashSet<*const Bitmap>) -> usize {
    if seen.insert(Arc::as_ptr(image)) {
        image.rgba.len()
    } else {
        0
    }
}

fn steps_size(steps: &[Step], seen: &mut HashSet<*const Bitmap>) -> usize {
    let path = |p: &Path| p.segments.len() * size_of::<Segment>();
    let mut total = 0;
    for step in steps {
        total += size_of::<Step>();
        total += match step {
            Step::Fill { path: p, paint, .. } | Step::Stroke { path: p, paint, .. } => {
                path(p)
                    + match paint {
                        Paint::Tile { image, .. } => picture(image, seen),
                        _ => 0,
                    }
            }
            Step::Glyphs { glyphs, .. } => std::mem::size_of_val(glyphs.as_slice()),
            Step::Image { image, .. } => picture(image, seen),
            Step::Group { steps, clip, .. } => {
                clip.as_ref().map_or(0, path) + steps_size(steps, seen)
            }
        };
    }
    total
}
