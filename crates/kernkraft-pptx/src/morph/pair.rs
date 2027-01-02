// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Which object of the slide arriving each object of the slide left becomes.
//! PowerPoint documents only that a name starting `!!` forces a pair; the
//! rest is this library's own: the same shape id and kind, then the same
//! kind with the most alike text or picture.

use std::collections::BTreeSet;
use std::sync::Arc;

use kernkraft_scene::{Bitmap, Step};

use super::{blend, Object};
use crate::{Kind, Origin};

/// A name starting with these pairs with that name and no other.
const FORCED: &str = "!!";

fn pictures<'a>(steps: &'a [Step], found: &mut Vec<&'a Arc<Bitmap>>) {
    for step in steps {
        match step {
            Step::Image { image, .. } => found.push(image),
            Step::Group { steps, .. } => pictures(steps, found),
            _ => {}
        }
    }
}

fn words(text: &str) -> BTreeSet<&str> {
    text.split_whitespace().collect()
}

/// How alike two unpaired objects of one kind are, from 0 (not at all) to 1.
fn likeness(a: &Object, b: &Object) -> f64 {
    // A model is alike however each of the two sees it.
    if let (Some(m), Some(n)) = (&a.model, &b.model) {
        return if m.same_model(n) { 1.0 } else { 0.0 };
    }
    let (mut p, mut q) = (Vec::new(), Vec::new());
    pictures(&a.layer.scene.steps, &mut p);
    pictures(&b.layer.scene.steps, &mut q);
    if !a.text.is_empty() || !b.text.is_empty() {
        let (a, b) = (words(&a.text), words(&b.text));
        let shared = a.intersection(&b).count();
        let all = a.union(&b).count();
        // Counts of words in one shape are far within what a float holds.
        return if all == 0 {
            0.0
        } else {
            shared as f64 / all as f64
        };
    }
    if !p.is_empty() || !q.is_empty() {
        let alike = p.len() == q.len() && p.iter().zip(&q).all(|(a, b)| blend::same(a, b));
        return if alike { 1.0 } else { 0.0 };
    }
    // Plain shapes are alike where one can be turned into the other.
    if blend::steps(&a.layer.scene.steps, &b.layer.scene.steps, 0.5).is_some() {
        0.5
    } else {
        0.0
    }
}

fn apart(a: &Object, b: &Object) -> f64 {
    let middle = |o: &Object| {
        (
            o.rect.x + o.rect.width / 2.0,
            o.rect.y + o.rect.height / 2.0,
        )
    };
    let (a, b) = (middle(a), middle(b));
    (a.0 - b.0).hypot(a.1 - b.1)
}

/// For each object of `to`, the index of the object of `from` it was, if any.
pub(super) fn pairs(from: &[Object], to: &[Object]) -> Vec<Option<usize>> {
    let mut partner = vec![None; to.len()];
    let mut used = vec![false; from.len()];
    let take = |partner: &mut Vec<Option<usize>>, used: &mut Vec<bool>, i: usize, j: usize| {
        partner[j] = Some(i);
        used[i] = true;
    };
    let slide = |o: &Object| o.layer.origin == Origin::Slide;
    let forced = |o: &Object| slide(o) && o.layer.name.starts_with(FORCED);

    // The background, and what the layout and master show, stay as they are.
    for (j, b) in to.iter().enumerate().filter(|(_, b)| !slide(b)) {
        let found = from.iter().enumerate().position(|(i, a)| {
            !used[i]
                && a.layer.origin == b.layer.origin
                && (b.layer.kind == Kind::Background || a.layer.shape == b.layer.shape)
                && a.layer.kind == b.layer.kind
        });
        if let Some(i) = found {
            take(&mut partner, &mut used, i, j);
        }
    }
    for (j, b) in to.iter().enumerate().filter(|(_, b)| forced(b)) {
        let found = from
            .iter()
            .enumerate()
            .position(|(i, a)| !used[i] && forced(a) && a.layer.name == b.layer.name);
        if let Some(i) = found {
            take(&mut partner, &mut used, i, j);
        }
    }
    let free = |o: &Object| slide(o) && !o.layer.name.starts_with(FORCED);
    for (j, b) in to.iter().enumerate().filter(|(_, b)| free(b)) {
        let found = from.iter().enumerate().position(|(i, a)| {
            !used[i] && free(a) && a.layer.shape == b.layer.shape && a.layer.kind == b.layer.kind
        });
        if let Some(i) = found {
            take(&mut partner, &mut used, i, j);
        }
    }
    let mut candidates = Vec::new();
    for (j, b) in to.iter().enumerate().filter(|(_, b)| free(b)) {
        for (i, a) in from.iter().enumerate().filter(|(_, a)| free(a)) {
            if used[i] || partner[j].is_some() || a.layer.kind != b.layer.kind {
                continue;
            }
            let score = likeness(a, b);
            if score > 0.0 {
                candidates.push((score, apart(a, b), i, j));
            }
        }
    }
    // The most alike first, the nearest among equals.
    candidates.sort_by(|a, b| b.0.total_cmp(&a.0).then(a.1.total_cmp(&b.1)));
    for (_, _, i, j) in candidates {
        if !used[i] && partner[j].is_none() {
            take(&mut partner, &mut used, i, j);
        }
    }
    partner
}
