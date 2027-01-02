// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! The words or letters of two texts, matched so that those both have travel
//! from where they stood to where they stand.

use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

use kernkraft_scene::{BlendMode, Face, Glyph, Paint, Step, Transform};

use super::blend;
use crate::draw::Placed;

/// One glyph as drawn.
#[derive(Clone)]
struct Drawn {
    face: Arc<Face>,
    glyph: Glyph,
    text: Arc<str>,
    paint: Paint,
    transform: Transform,
}

/// A word or a letter: what it says and what draws it.
struct Unit {
    says: String,
    glyphs: Vec<Drawn>,
}

/// The units of one text, in the order it reads.
pub(super) struct Units {
    units: Vec<Unit>,
}

/// What tells a glyph of the drawing from the others: the values the drawing
/// copies from the set text.
type Mark = (u32, u64, u64, u64);

fn mark(id: u32, x: f64, y: f64, size: f64) -> Mark {
    (id, x.to_bits(), y.to_bits(), size.to_bits())
}

impl Units {
    /// The words, or with `letters` the letters, of one shape's text as its
    /// `steps` draw it. `None` where the shape holds no text or more than one.
    pub(super) fn of(steps: &[Step], texts: &[Placed], letters: bool) -> Option<Units> {
        let [placed] = texts else { return None };
        let layout = &placed.body.layout;
        let mut marks = HashMap::new();
        // The units by their paragraph and the byte they start at.
        let mut found: BTreeMap<(usize, usize), String> = BTreeMap::new();
        for line in layout.lines.iter().take(layout.shown) {
            let text = layout.texts.get(line.paragraph)?;
            // Where each word begins, found once: looking back from every
            // letter takes the square of a long word's length.
            let begins: Vec<usize> = std::iter::once(0)
                .chain(
                    text.char_indices()
                        .filter(|(_, c)| c.is_whitespace())
                        .map(|(i, c)| i + c.len_utf8()),
                )
                .collect();
            for glyph in layout.glyphs.get(line.glyphs.clone()).unwrap_or_default() {
                if glyph.bullet {
                    continue;
                }
                let Some(at) = text.get(glyph.cluster..) else {
                    continue;
                };
                let Some(first) = at.chars().next().filter(|c| !c.is_whitespace()) else {
                    continue;
                };
                let start = if letters {
                    glyph.cluster
                } else {
                    let after = begins.partition_point(|&b| b <= glyph.cluster);
                    begins.get(after.checked_sub(1)?).copied()?
                };
                let key = (line.paragraph, start);
                if let std::collections::btree_map::Entry::Vacant(unit) = found.entry(key) {
                    unit.insert(if letters {
                        first.to_string()
                    } else {
                        text[start..].split(char::is_whitespace).next()?.to_owned()
                    });
                }
                let id = u32::from(glyph.id.0);
                marks.insert(mark(id, glyph.x, glyph.y, glyph.size), key);
            }
        }
        let mut drawn: BTreeMap<(usize, usize), Vec<Drawn>> = BTreeMap::new();
        gather(steps, &marks, &mut drawn);
        let units = found
            .into_iter()
            .filter_map(|(key, says)| drawn.remove(&key).map(|glyphs| Unit { says, glyphs }))
            .collect();
        Some(Units { units })
    }
}

fn gather(
    steps: &[Step],
    marks: &HashMap<Mark, (usize, usize)>,
    into: &mut BTreeMap<(usize, usize), Vec<Drawn>>,
) {
    for step in steps {
        match step {
            Step::Glyphs {
                face,
                glyphs,
                text,
                paint,
                transform,
            } => {
                for glyph in glyphs {
                    let id = u32::from(glyph.id.0);
                    if let Some(&key) = marks.get(&mark(id, glyph.x, glyph.y, glyph.size)) {
                        into.entry(key).or_default().push(Drawn {
                            face: Arc::clone(face),
                            glyph: *glyph,
                            text: Arc::clone(text),
                            paint: paint.clone(),
                            transform: *transform,
                        });
                    }
                }
            }
            Step::Group { steps, .. } => gather(steps, marks, into),
            _ => {}
        }
    }
}

fn one(drawn: &Drawn, glyph: Glyph, paint: Paint, transform: Transform) -> Step {
    Step::Glyphs {
        face: Arc::clone(&drawn.face),
        glyphs: vec![glyph],
        text: Arc::clone(&drawn.text),
        paint,
        transform,
    }
}

/// A unit where it stood, carried by `shift` and see-through to `opacity`.
fn fading(unit: &Unit, shift: (f64, f64), opacity: f64) -> Step {
    let steps = unit
        .glyphs
        .iter()
        .map(|d| {
            let mut moved = d.transform;
            moved.x0 += shift.0;
            moved.y0 += shift.1;
            one(d, d.glyph, d.paint.clone(), moved)
        })
        .collect();
    Step::Group {
        steps,
        opacity,
        blend: BlendMode::Normal,
        clip: None,
        effects: Vec::new(),
    }
}

/// The text `t` of the way from `a` to `b`: a unit both say travels, in the
/// order each says it, and the rest fade where they stand, carried along by
/// `left` and `arrived` as their shape moves.
pub(super) fn between(
    a: &Units,
    b: &Units,
    t: f64,
    left: (f64, f64),
    arrived: (f64, f64),
) -> Vec<Step> {
    let mut unmatched: HashMap<&str, std::collections::VecDeque<usize>> = HashMap::new();
    for (i, unit) in a.units.iter().enumerate() {
        unmatched.entry(&unit.says).or_default().push_back(i);
    }
    let mut travels = vec![false; a.units.len()];
    let mut steps = Vec::new();
    for unit in &b.units {
        let found = unmatched
            .get_mut(unit.says.as_str())
            .and_then(std::collections::VecDeque::pop_front);
        let pair = found.and_then(|i| {
            let old = &a.units[i];
            let alike = old.glyphs.len() == unit.glyphs.len()
                && old
                    .glyphs
                    .iter()
                    .zip(&unit.glyphs)
                    .all(|(x, y)| Arc::ptr_eq(&x.face, &y.face) && x.glyph.id == y.glyph.id);
            alike.then_some((i, old))
        });
        let Some((i, old)) = pair else {
            steps.push(fading(unit, arrived, t));
            continue;
        };
        travels[i] = true;
        for (x, y) in old.glyphs.iter().zip(&unit.glyphs) {
            let paint = blend::paint(&x.paint, &y.paint, t).unwrap_or_else(|| y.paint.clone());
            steps.push(one(
                x,
                blend::glyph(&x.glyph, &y.glyph, t),
                paint,
                blend::transform(&x.transform, &y.transform, t),
            ));
        }
    }
    for (unit, _) in a.units.iter().zip(travels).filter(|(_, went)| !went) {
        steps.push(fading(unit, left, 1.0 - t));
    }
    steps
}
