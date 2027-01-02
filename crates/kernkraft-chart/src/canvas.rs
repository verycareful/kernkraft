// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Shapes and words put down as drawing steps.

use std::cell::RefCell;

use kernkraft_drawing::{
    line_step, paint, text_steps, BodyProperties, BulletLook, ColourMap, Fill, Frame, Line, Look,
    Palette, Slot, Strike, Surroundings, Text, TextPlace, Theme, Underline, UnderlinePattern,
};
use kernkraft_scene::{FillRule, Paint, Path, Rect, Rgba, Step, Stroke, Transform};
use kernkraft_typeset::fonts::FontSet;
use kernkraft_typeset::frame::{Anchor, Insets};
use kernkraft_typeset::paragraph::{Align, Caps, FontSpec, Paragraph, ParagraphStyle, Run};

use crate::model::{Format, TextLook};
use crate::ChartError;

/// What a chart's text takes where nothing says: PowerPoint's chart style
/// writes these into every part it makes.
const TEXT_SIZE: f64 = 10.0;
const TEXT_GREY: Rgba = Rgba::opaque(89, 89, 89);
const BODY_FONT: &str = "+mn-lt";
/// Wider than any chart, for text that is not to wrap.
const UNWRAPPED: f64 = 10_000.0;

/// Where a chart is drawn and what its colours and fonts stand for.
#[derive(Clone, Copy)]
pub struct Surface<'a> {
    pub theme: &'a Theme,
    /// The colour map of the slide or document the chart is on.
    pub map: ColourMap,
    pub fonts: &'a FontSet,
}

/// Which point of a box a position names.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Hold {
    /// 0 is the left edge, 1 the right.
    pub x: f64,
    /// 0 is the top edge, 1 the bottom.
    pub y: f64,
}

pub const CENTRE: Hold = Hold { x: 0.5, y: 0.5 };
pub const TOP: Hold = Hold { x: 0.5, y: 0.0 };
pub const BOTTOM: Hold = Hold { x: 0.5, y: 1.0 };
pub const LEFT: Hold = Hold { x: 0.0, y: 0.5 };
pub const RIGHT: Hold = Hold { x: 1.0, y: 0.5 };

pub struct Canvas<'a> {
    pub surface: Surface<'a>,
    pub steps: Vec<Step>,
    pub size: (f64, f64),
    problems: RefCell<Vec<String>>,
    /// The one colour the chart's style shades its series from, and how many
    /// it shades; `None` takes the accents in turn.
    shaded: Option<(Slot, u32)>,
}

/// The colour a chart style shades from (ECMA-376 Part 1, 21.2.2.202): the
/// styles come in rows of eight, the first of each in greys, the second in
/// every accent and the other six in one accent each.
fn shaded_from(style: u32) -> Option<Slot> {
    match style.wrapping_sub(1) % 8 {
        0 => Some(Slot::Dark1),
        2 => Some(Slot::Accent1),
        3 => Some(Slot::Accent2),
        4 => Some(Slot::Accent3),
        5 => Some(Slot::Accent4),
        6 => Some(Slot::Accent5),
        7 => Some(Slot::Accent6),
        _ => None,
    }
}

/// How far the first and last shade stand from the colour itself, as Excel
/// spreads them.
const SPREAD: f64 = 0.7;

impl<'a> Canvas<'a> {
    pub fn new(surface: Surface<'a>, size: (f64, f64)) -> Canvas<'a> {
        Canvas {
            surface,
            steps: Vec::new(),
            size,
            problems: RefCell::default(),
            shaded: None,
        }
    }

    /// Colours `count` series as the style numbered `style` does.
    pub fn take_style(&mut self, style: u32, count: u32) {
        self.shaded = shaded_from(style).map(|slot| (slot, count.max(1)));
    }

    pub fn report(&self, what: &str) {
        let mut problems = self.problems.borrow_mut();
        if !problems.iter().any(|p| p == what) {
            problems.push(what.to_owned());
        }
    }

    pub fn finish(self) -> (Vec<Step>, Vec<String>) {
        (self.steps, self.problems.into_inner())
    }

    fn palette(&self) -> Palette<'a> {
        Palette {
            scheme: &self.surface.theme.colours,
            map: self.surface.map,
            placeholder: None,
        }
    }

    fn around(&self) -> Surroundings<'a> {
        Surroundings {
            palette: self.palette(),
            frame: Frame::upright(Rect {
                x: 0.0,
                y: 0.0,
                width: self.size.0,
                height: self.size.1,
            }),
            group: None,
            pictures: &|_| None,
        }
    }

    /// The theme's accent of a series or point, shaded or tinted from the
    /// seventh on so that no two look alike.
    pub fn accent(&self, index: u32) -> Rgba {
        const ACCENTS: [Slot; 6] = [
            Slot::Accent1,
            Slot::Accent2,
            Slot::Accent3,
            Slot::Accent4,
            Slot::Accent5,
            Slot::Accent6,
        ];
        let resolved = |slot| {
            self.surface
                .theme
                .colours
                .get(slot)
                .resolve(&self.palette())
                .map_or(TEXT_GREY, |c| c.to_rgba())
        };
        if let Some((slot, count)) = self.shaded {
            let base = resolved(slot);
            // Greys start half way to white, so both ends have room.
            let base = if slot == Slot::Dark1 {
                shade(base, 0.5)
            } else {
                base
            };
            let place = f64::from(index % count + 1) / f64::from(count + 1);
            return shade(base, place * 2.0 * SPREAD - SPREAD);
        }
        // Below six.
        let base = resolved(ACCENTS[(index % 6) as usize]);
        match (index / 6) % 3 {
            0 => base,
            1 => shade(base, -0.4),
            _ => shade(base, 0.4),
        }
    }

    /// The colour a fill shows, for keys and faces of three-dimensional
    /// shapes; `otherwise` where the format has none of its own.
    pub fn colour_of(&self, format: &Format, otherwise: Rgba) -> Rgba {
        let colour = match &format.fill {
            Some(Fill::Solid(c)) => c.resolve(&self.palette()).ok(),
            Some(Fill::Gradient(g)) => g
                .stops
                .first()
                .and_then(|s| s.colour.resolve(&self.palette()).ok()),
            Some(Fill::None) => return Rgba { a: 0, ..otherwise },
            _ => None,
        };
        colour.map_or(otherwise, |c| c.to_rgba())
    }

    /// The colour of a format's line, or `otherwise`.
    pub fn line_colour(&self, format: &Format, otherwise: Rgba) -> Rgba {
        match format.line.as_ref().and_then(|l| l.fill.clone()) {
            Some(Fill::Solid(c)) => c
                .resolve(&self.palette())
                .map_or(otherwise, |c| c.to_rgba()),
            Some(Fill::None) => Rgba { a: 0, ..otherwise },
            _ => otherwise,
        }
    }

    /// Fills `path` as the format says, or with `otherwise` where it says
    /// nothing.
    pub fn fill(
        &mut self,
        path: &Path,
        format: &Format,
        otherwise: Option<Rgba>,
    ) -> Result<(), ChartError> {
        let paint = match &format.fill {
            Some(fill) => paint(fill, path, &self.around())?,
            None => otherwise.map(Paint::Solid),
        };
        if let Some(paint) = paint {
            self.steps.push(Step::Fill {
                path: path.clone(),
                paint,
                rule: FillRule::NonZero,
            });
        }
        Ok(())
    }

    pub fn solid(&mut self, path: Path, colour: Rgba) {
        if colour.a > 0 {
            self.steps.push(Step::Fill {
                path,
                paint: Paint::Solid(colour),
                rule: FillRule::NonZero,
            });
        }
    }

    /// Draws `path` as the format's line says. Where it says nothing, with
    /// `otherwise`'s colour and width.
    pub fn stroke(
        &mut self,
        path: &Path,
        format: &Format,
        otherwise: Option<(Rgba, f64)>,
    ) -> Result<(), ChartError> {
        match &format.line {
            Some(line) if line.fill.is_some() => {
                let line = Line {
                    width: line.width.or(otherwise.map(|o| o.1)),
                    ..line.clone()
                };
                self.steps
                    .extend(line_step(&line, path.clone(), &self.around())?);
            }
            own => {
                if let Some((colour, width)) = otherwise {
                    let width = own.as_ref().and_then(|l| l.width).unwrap_or(width);
                    let mut stroke = own.as_ref().map_or_else(Stroke::default, Line::stroke);
                    stroke.width = width;
                    self.steps.push(Step::Stroke {
                        path: path.clone(),
                        paint: Paint::Solid(colour),
                        stroke,
                    });
                }
            }
        }
        Ok(())
    }

    pub fn segment(
        &mut self,
        from: (f64, f64),
        to: (f64, f64),
        format: &Format,
        otherwise: Option<(Rgba, f64)>,
    ) -> Result<(), ChartError> {
        let mut path = Path::new();
        path.move_to(from);
        path.line_to(to);
        self.stroke(&path, format, otherwise)
    }

    pub fn hairline(&mut self, from: (f64, f64), to: (f64, f64), colour: Rgba, width: f64) {
        let mut path = Path::new();
        path.move_to(from);
        path.line_to(to);
        let stroke = Stroke {
            width,
            ..Stroke::default()
        };
        self.steps.push(Step::Stroke {
            path,
            paint: Paint::Solid(colour),
            stroke,
        });
    }

    /// A rectangle filled and edged as the format says.
    pub fn block(
        &mut self,
        rect: Rect,
        format: &Format,
        fill: Option<Rgba>,
        line: Option<(Rgba, f64)>,
    ) -> Result<(), ChartError> {
        let path = Path::rect(rect);
        self.fill(&path, format, fill)?;
        self.stroke(&path, format, line)
    }

    pub fn size_of(&self, look: &TextLook) -> f64 {
        look.size.unwrap_or(TEXT_SIZE)
    }

    fn text(&self, paragraphs: &[Vec<(String, TextLook)>], wrap: bool) -> Result<Text, ChartError> {
        let fonts = &self.surface.theme.fonts;
        let mut set = Vec::new();
        let mut looks = Vec::new();
        for runs in paragraphs {
            let mut own = Vec::new();
            let mut drawn = Vec::new();
            for (text, look) in runs {
                let asked = look.typeface.as_deref().unwrap_or(BODY_FONT);
                let family = fonts.resolve(asked, None).unwrap_or(asked);
                own.push(Run {
                    text: text.replace('\n', "\u{b}"),
                    font: FontSpec {
                        family: family.to_owned(),
                        bold: look.bold.unwrap_or(false),
                        italic: look.italic.unwrap_or(false),
                    },
                    size: self.size_of(look),
                    spacing: 0.0,
                    baseline: 0.0,
                    caps: Caps::None,
                    language: None,
                    kern: true,
                    inline: None,
                });
                let colour = match &look.colour {
                    Some(c) => Fill::Solid(c.clone()),
                    None => Fill::Solid(grey()?),
                };
                drawn.push(Look {
                    node: None,
                    fill: colour,
                    line: None,
                    underline: Underline::None,
                    underline_pattern: UnderlinePattern::Solid,
                    underline_fill: None,
                    effects: Vec::new(),
                    strike: Strike::None,
                    highlight: None,
                    link: None,
                    field: None,
                    equation: None,
                });
            }
            set.push(Paragraph {
                runs: own,
                style: ParagraphStyle {
                    align: Align::Center,
                    ..ParagraphStyle::default()
                },
            });
            looks.push(drawn);
        }
        let bullets = vec![
            BulletLook {
                colour: None,
                picture: None,
            };
            set.len()
        ];
        Ok(Text {
            body: BodyProperties {
                insets: Insets {
                    left: 0.0,
                    top: 0.0,
                    right: 0.0,
                    bottom: 0.0,
                },
                anchor: Anchor::Top,
                wrap,
                ..BodyProperties::default()
            },
            paragraphs: set,
            looks,
            bullets,
            problems: Vec::new(),
        })
    }

    /// The width and height of the words, wrapped to `most` if given.
    pub fn measure_runs(
        &self,
        paragraphs: &[Vec<(String, TextLook)>],
        most: Option<f64>,
    ) -> Result<(f64, f64), ChartError> {
        let text = self.text(paragraphs, most.is_some())?;
        let rect = Rect {
            x: 0.0,
            y: 0.0,
            width: most.unwrap_or(UNWRAPPED),
            height: UNWRAPPED,
        };
        let layout = kernkraft_drawing::set_text(&text, rect, self.surface.fonts)?;
        let width = layout
            .lines
            .iter()
            .map(|l| l.rect.width)
            .fold(0.0, f64::max);
        Ok((width, layout.height))
    }

    pub fn measure(&self, words: &str, look: &TextLook) -> Result<(f64, f64), ChartError> {
        self.measure_runs(&[vec![(words.to_owned(), look.clone())]], None)
    }

    /// Sets the words with the point `hold` of their box at `at`, turned by
    /// `turn` degrees clockwise about that box's middle.
    pub fn write_runs(
        &mut self,
        paragraphs: &[Vec<(String, TextLook)>],
        at: (f64, f64),
        hold: Hold,
        turn: f64,
        most: Option<f64>,
    ) -> Result<(), ChartError> {
        let (width, height) = self.measure_runs(paragraphs, most)?;
        // A little room, so that rounding does not break the last word off.
        let width = width + 0.5;
        let (sin, cos) = turn.to_radians().sin_cos();
        // The size of the turned box, which `hold` is measured on.
        let across = (width * cos).abs() + (height * sin).abs();
        let down = (width * sin).abs() + (height * cos).abs();
        let middle = (at.0 + (0.5 - hold.x) * across, at.1 + (0.5 - hold.y) * down);
        let rect = Rect {
            x: middle.0 - width / 2.0,
            y: middle.1 - height / 2.0,
            width,
            height,
        };
        let transform = Transform {
            xx: cos,
            xy: -sin,
            x0: middle.0 - (cos * width - sin * height) / 2.0,
            yx: sin,
            yy: cos,
            y0: middle.1 - (sin * width + cos * height) / 2.0,
        };
        let text = self.text(paragraphs, most.is_some())?;
        let layout = kernkraft_drawing::set_text(&text, rect, self.surface.fonts)?;
        let around = self.around();
        let steps = text_steps(
            &text,
            &layout,
            self.surface.fonts,
            &TextPlace { rect, transform },
            &around,
        )?;
        self.steps.extend(steps);
        Ok(())
    }

    pub fn write(
        &mut self,
        words: &str,
        look: &TextLook,
        at: (f64, f64),
        hold: Hold,
        turn: f64,
    ) -> Result<(), ChartError> {
        if words.is_empty() {
            return Ok(());
        }
        self.write_runs(
            &[vec![(words.to_owned(), look.clone())]],
            at,
            hold,
            turn,
            None,
        )
    }
}

/// Lighter by `share` of the way to white, or darker for a negative one.
pub fn shade(colour: Rgba, share: f64) -> Rgba {
    let target = if share > 0.0 { 255.0 } else { 0.0 };
    let mix = |c: u8| {
        let c = f64::from(c);
        // Between two bytes.
        (c + (target - c) * share.abs()).round().clamp(0.0, 255.0) as u8
    };
    Rgba {
        r: mix(colour.r),
        g: mix(colour.g),
        b: mix(colour.b),
        a: colour.a,
    }
}

/// The grey of chart text, as a theme-free colour.
fn grey() -> Result<kernkraft_drawing::Colour, ChartError> {
    let Rgba { r, g, b, .. } = TEXT_GREY;
    Ok(kernkraft_drawing::Colour::srgb([r, g, b]))
}
