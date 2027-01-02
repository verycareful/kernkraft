// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! What an emphasis effect changes of a shape at one moment of the show: the
//! colours of its fill, line and letters, and how its letters are set.

use std::collections::BTreeMap;

use kernkraft_drawing::{hsl_shifted, Text, Underline};
use kernkraft_scene::{Paint, Rgba, Step, Stops};

use crate::{TargetPart, Tint};

/// The attributes of a tint, as the file names them.
pub(crate) const FILL: &str = "fillcolor";
pub(crate) const LINE: &str = "stroke.color";
pub(crate) const LETTERS: &str = "style.color";

/// The colour changes and the styles a frame of the show gives one piece.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Emphasis {
    pub tints: Vec<Tint>,
    /// Properties such as `style.fontWeight`, with their values.
    pub styles: BTreeMap<String, String>,
}

impl Emphasis {
    fn tints_of(&self, attribute: &str) -> impl Iterator<Item = &Tint> {
        let attribute = attribute.to_owned();
        self.tints.iter().filter(move |t| t.attribute == attribute)
    }

    /// Whether a shape with no fill is to be given one.
    pub(crate) fn fills(&self) -> bool {
        self.styles.get("fill.on").is_some_and(|on| on == "true")
            && self.tints_of(FILL).next().is_some()
    }

    /// `own` as the tints of `attribute` have it.
    fn tinted(&self, attribute: &str, own: Rgba) -> Rgba {
        self.tints_of(attribute).fold(own, |colour, tint| {
            let start = tint.from.map_or(colour, |c| c.to_rgba());
            let end = tint
                .to
                .map_or_else(|| hsl_shifted(colour, tint.shift), |c| c.to_rgba());
            let share = tint.progress.clamp(0.0, 1.0);
            let mix = |a: u8, b: u8| {
                // Between two bytes, so the rounded value is one.
                (f64::from(a) + (f64::from(b) - f64::from(a)) * share).round() as u8
            };
            Rgba {
                r: mix(start.r, end.r),
                g: mix(start.g, end.g),
                b: mix(start.b, end.b),
                a: colour.a,
            }
        })
    }

    /// Gives the colours of `steps` the tints of `attribute`. Pictures keep
    /// theirs, as do shadows and glows. `glyphs_only` leaves what is filled
    /// behind or under letters, such as a highlight, as it is.
    pub(crate) fn recolour(&self, attribute: &str, steps: &mut [Step], glyphs_only: bool) {
        if self.tints_of(attribute).next().is_none() {
            return;
        }
        for step in steps {
            match step {
                Step::Glyphs { paint, .. } => self.repaint(attribute, paint),
                Step::Fill { paint, .. } | Step::Stroke { paint, .. } if !glyphs_only => {
                    self.repaint(attribute, paint);
                }
                Step::Group { steps, .. } => self.recolour(attribute, steps, glyphs_only),
                Step::Fill { .. } | Step::Stroke { .. } | Step::Image { .. } => {}
            }
        }
    }

    fn repaint(&self, attribute: &str, paint: &mut Paint) {
        let one = |colour: &mut Rgba| *colour = self.tinted(attribute, *colour);
        let all = |stops: &mut Stops| stops.list.iter_mut().for_each(|(_, c)| one(c));
        match paint {
            Paint::Solid(colour) => one(colour),
            Paint::Linear { stops, .. }
            | Paint::Radial { stops, .. }
            | Paint::Rect { stops, .. }
            | Paint::PathGradient { stops, .. } => all(stops),
            Paint::Pattern {
                foreground,
                background,
                ..
            } => {
                one(foreground);
                one(background);
            }
            Paint::Tile { .. } => {}
        }
    }

    /// Sets the letters of the paragraphs `part` draws as the styles say.
    pub(crate) fn restyle(&self, text: &mut Text, part: TargetPart) {
        let said = |name: &str, on: &str| self.styles.get(name).map(|value| value == on);
        let bold = said("style.fontWeight", "bold");
        let italic = said("style.fontStyle", "italic");
        let underline = said("style.textDecorationUnderline", "true");
        if bold.is_none() && italic.is_none() && underline.is_none() {
            return;
        }
        let mut start = 0;
        let paragraphs = text.paragraphs.iter_mut().zip(&mut text.looks);
        for (at, (paragraph, looks)) in paragraphs.enumerate() {
            let letters: usize = paragraph.runs.iter().map(|r| r.text.chars().count()).sum();
            let end = start + letters;
            let drawn = match part {
                TargetPart::Shape | TargetPart::Background | TargetPart::Member(_) => true,
                TargetPart::Paragraphs(from, to) => (from as usize..=to as usize).contains(&at),
                TargetPart::Characters(from, to) => start <= to as usize && end > from as usize,
            };
            start = end;
            if !drawn {
                continue;
            }
            for (run, look) in paragraph.runs.iter_mut().zip(looks) {
                run.font.bold = bold.unwrap_or(run.font.bold);
                run.font.italic = italic.unwrap_or(run.font.italic);
                match underline {
                    Some(true) if look.underline == Underline::None => {
                        look.underline = Underline::Single;
                    }
                    Some(false) => look.underline = Underline::None,
                    _ => {}
                }
            }
        }
    }
}
