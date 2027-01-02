// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Names what a kept picture was made from: every value that goes into its
//! pixels, written out as bytes. Pictures and faces are named by address, and
//! pinned so that the address stays theirs. Every type is taken apart in full,
//! so that a new field cannot be left out of the name.

use std::sync::{Arc, Weak};

use crate::geometry::{Point, Rect, Transform};
use crate::paint::{Paint, Rgba, Space, Stops};
use crate::path::{FillRule, Path, Segment};
use crate::scene::{Adjust, Bitmap, BlendMode, Crop, Effect, Fade, Glyph, Step};
use crate::stroke::{Cap, Compound, Dash, EndKind, EndSize, Join, LineEnd, Stroke};
use crate::Face;

/// A value a key names by address.
#[derive(Clone)]
pub(crate) enum Pin {
    Bitmap(Weak<Bitmap>),
    Face(Weak<Face>),
}

impl Pin {
    /// Whether anything but a pin still holds the value.
    pub fn alive(&self) -> bool {
        match self {
            Pin::Bitmap(held) => held.strong_count() > 0,
            Pin::Face(held) => held.strong_count() > 0,
        }
    }
}

/// A key being written. Each value of a sort with several cases starts with
/// its case, and each list with its length, so that no two different inputs
/// write the same bytes.
#[derive(Clone, Default)]
pub(crate) struct Key {
    pub bytes: Vec<u8>,
    pub pins: Vec<Pin>,
}

impl Key {
    /// A key that starts with what sort of thing it names.
    pub fn of(sort: u8) -> Key {
        let mut key = Key::default();
        key.tag(sort);
        key
    }

    pub fn tag(&mut self, tag: u8) {
        self.bytes.push(tag);
    }

    pub fn whole(&mut self, value: u64) {
        self.bytes.extend(value.to_le_bytes());
    }

    fn count(&mut self, length: usize) {
        self.whole(length as u64);
    }

    pub fn number(&mut self, value: f64) {
        self.whole(value.to_bits());
    }

    fn numbers(&mut self, values: &[f64]) {
        for &value in values {
            self.number(value);
        }
    }

    fn point(&mut self, (x, y): Point) {
        self.numbers(&[x, y]);
    }

    fn rect(&mut self, rect: &Rect) {
        let Rect {
            x,
            y,
            width,
            height,
        } = *rect;
        self.numbers(&[x, y, width, height]);
    }

    pub fn transform(&mut self, map: &Transform) {
        let Transform {
            xx,
            xy,
            x0,
            yx,
            yy,
            y0,
        } = *map;
        self.numbers(&[xx, xy, x0, yx, yy, y0]);
    }

    fn colour(&mut self, colour: Rgba) {
        let Rgba { r, g, b, a } = colour;
        self.bytes.extend([r, g, b, a]);
    }

    pub fn bitmap(&mut self, bitmap: &Arc<Bitmap>) {
        self.whole(Arc::as_ptr(bitmap) as usize as u64);
        self.pins.push(Pin::Bitmap(Arc::downgrade(bitmap)));
    }

    fn face(&mut self, face: &Arc<Face>) {
        self.whole(Arc::as_ptr(face) as usize as u64);
        self.pins.push(Pin::Face(Arc::downgrade(face)));
    }

    pub fn crop(&mut self, crop: Crop) {
        let Crop {
            left,
            top,
            right,
            bottom,
        } = crop;
        self.numbers(&[left, top, right, bottom]);
    }

    fn path(&mut self, path: &Path) {
        let Path { segments } = path;
        self.count(segments.len());
        for segment in segments {
            match *segment {
                Segment::MoveTo(p) => {
                    self.tag(0);
                    self.point(p);
                }
                Segment::LineTo(p) => {
                    self.tag(1);
                    self.point(p);
                }
                Segment::QuadTo(c, p) => {
                    self.tag(2);
                    self.point(c);
                    self.point(p);
                }
                Segment::CubicTo(a, b, p) => {
                    self.tag(3);
                    self.point(a);
                    self.point(b);
                    self.point(p);
                }
                Segment::Close => self.tag(4),
            }
        }
    }

    fn stops(&mut self, stops: &Stops) {
        let Stops { list, space } = stops;
        self.count(list.len());
        for &(at, colour) in list {
            self.number(at);
            self.colour(colour);
        }
        self.tag(match space {
            Space::Srgb => 0,
            Space::Linear => 1,
        });
    }

    fn paint(&mut self, paint: &Paint) {
        match paint {
            Paint::Solid(colour) => {
                self.tag(0);
                self.colour(*colour);
            }
            Paint::Linear { from, to, stops } => {
                self.tag(1);
                self.point(*from);
                self.point(*to);
                self.stops(stops);
            }
            Paint::Radial {
                inner,
                outer,
                stops,
            } => {
                self.tag(2);
                self.rect(inner);
                self.rect(outer);
                self.stops(stops);
            }
            Paint::Rect {
                inner,
                outer,
                stops,
            } => {
                self.tag(3);
                self.rect(inner);
                self.rect(outer);
                self.stops(stops);
            }
            Paint::PathGradient {
                outline,
                centre,
                stops,
            } => {
                self.tag(4);
                self.path(outline);
                self.point(*centre);
                self.stops(stops);
            }
            Paint::Pattern {
                rows,
                cell,
                foreground,
                background,
            } => {
                self.tag(5);
                self.bytes.extend(rows);
                self.number(*cell);
                self.colour(*foreground);
                self.colour(*background);
            }
            Paint::Tile {
                image,
                placement,
                mirror_x,
                mirror_y,
            } => {
                self.tag(6);
                self.bitmap(image);
                self.transform(placement);
                self.tag(u8::from(*mirror_x));
                self.tag(u8::from(*mirror_y));
            }
        }
    }

    fn line_end(&mut self, end: Option<LineEnd>) {
        let Some(LineEnd {
            kind,
            width,
            length,
        }) = end
        else {
            self.tag(0);
            return;
        };
        self.tag(match kind {
            EndKind::Triangle => 1,
            EndKind::Stealth => 2,
            EndKind::Diamond => 3,
            EndKind::Oval => 4,
            EndKind::Arrow => 5,
        });
        for size in [width, length] {
            self.tag(match size {
                EndSize::Small => 0,
                EndSize::Medium => 1,
                EndSize::Large => 2,
            });
        }
    }

    fn stroke(&mut self, stroke: &Stroke) {
        let Stroke {
            width,
            cap,
            join,
            dash,
            compound,
            head,
            tail,
        } = stroke;
        self.number(*width);
        self.tag(match cap {
            Cap::Flat => 0,
            Cap::Round => 1,
            Cap::Square => 2,
        });
        match *join {
            Join::Round => self.tag(0),
            Join::Bevel => self.tag(1),
            Join::Miter { limit } => {
                self.tag(2);
                self.number(limit);
            }
        }
        match dash {
            Dash::Solid => self.tag(0),
            Dash::Dot => self.tag(1),
            Dash::Dash => self.tag(2),
            Dash::LargeDash => self.tag(3),
            Dash::DashDot => self.tag(4),
            Dash::LargeDashDot => self.tag(5),
            Dash::LargeDashDotDot => self.tag(6),
            Dash::SystemDash => self.tag(7),
            Dash::SystemDot => self.tag(8),
            Dash::SystemDashDot => self.tag(9),
            Dash::SystemDashDotDot => self.tag(10),
            Dash::Custom(pairs) => {
                self.tag(11);
                self.count(pairs.len());
                for &(line, gap) in pairs {
                    self.numbers(&[line, gap]);
                }
            }
        }
        self.tag(match compound {
            Compound::Single => 0,
            Compound::Double => 1,
            Compound::ThickThin => 2,
            Compound::ThinThick => 3,
            Compound::Triple => 4,
        });
        self.line_end(*head);
        self.line_end(*tail);
    }

    fn glyph(&mut self, glyph: &Glyph) {
        let Glyph {
            id,
            x,
            y,
            size,
            turn_about,
            // What a glyph stands for changes no pixel.
            text: _,
        } = *glyph;
        self.whole(u64::from(id.0));
        self.numbers(&[x, y, size]);
        match turn_about {
            None => self.tag(0),
            Some(about) => {
                self.tag(1);
                self.point(about);
            }
        }
    }

    fn fade(&mut self, fade: &Fade) {
        let Fade {
            from,
            to,
            start_alpha,
            start,
            end_alpha,
            end,
        } = *fade;
        self.point(from);
        self.point(to);
        self.numbers(&[start_alpha, start, end_alpha, end]);
    }

    pub fn effect(&mut self, effect: &Effect) {
        match *effect {
            Effect::OuterShadow {
                blur,
                distance,
                direction,
                colour,
                transform,
            } => {
                self.tag(0);
                self.numbers(&[blur, distance, direction]);
                self.colour(colour);
                self.transform(&transform);
            }
            Effect::InnerShadow {
                blur,
                distance,
                direction,
                colour,
            } => {
                self.tag(1);
                self.numbers(&[blur, distance, direction]);
                self.colour(colour);
            }
            Effect::Glow { radius, colour } => {
                self.tag(2);
                self.number(radius);
                self.colour(colour);
            }
            Effect::SoftEdge { radius } => {
                self.tag(3);
                self.number(radius);
            }
            Effect::Reflection {
                blur,
                distance,
                direction,
                transform,
                fade,
            } => {
                self.tag(4);
                self.numbers(&[blur, distance, direction]);
                self.transform(&transform);
                self.fade(&fade);
            }
            Effect::Blur { radius } => {
                self.tag(5);
                self.number(radius);
            }
        }
    }

    pub fn clip(&mut self, clip: Option<&Path>) {
        match clip {
            None => self.tag(0),
            Some(path) => {
                self.tag(1);
                self.path(path);
            }
        }
    }

    pub fn steps(&mut self, steps: &[Step]) {
        self.count(steps.len());
        for step in steps {
            match step {
                Step::Fill { path, paint, rule } => {
                    self.tag(0);
                    self.path(path);
                    self.paint(paint);
                    self.tag(match rule {
                        FillRule::NonZero => 0,
                        FillRule::EvenOdd => 1,
                    });
                }
                Step::Stroke {
                    path,
                    paint,
                    stroke,
                } => {
                    self.tag(1);
                    self.path(path);
                    self.paint(paint);
                    self.stroke(stroke);
                }
                Step::Glyphs {
                    face,
                    glyphs,
                    text: _,
                    paint,
                    transform,
                } => {
                    self.tag(2);
                    self.face(face);
                    self.count(glyphs.len());
                    for glyph in glyphs {
                        self.glyph(glyph);
                    }
                    self.paint(paint);
                    self.transform(transform);
                }
                Step::Image {
                    image,
                    placement,
                    crop,
                    adjust,
                } => {
                    self.tag(3);
                    self.bitmap(image);
                    self.transform(placement);
                    self.crop(*crop);
                    let Adjust {
                        brightness,
                        contrast,
                        transparency,
                        grey,
                    } = *adjust;
                    self.numbers(&[brightness, contrast, transparency]);
                    self.tag(u8::from(grey));
                }
                Step::Group {
                    steps,
                    opacity,
                    blend,
                    clip,
                    effects,
                } => {
                    self.tag(4);
                    self.steps(steps);
                    self.number(*opacity);
                    self.tag(match blend {
                        BlendMode::Normal => 0,
                        BlendMode::Multiply => 1,
                        BlendMode::Screen => 2,
                        BlendMode::Darken => 3,
                        BlendMode::Lighten => 4,
                        BlendMode::Overlay => 5,
                    });
                    self.clip(clip.as_ref());
                    self.count(effects.len());
                    for effect in effects {
                        self.effect(effect);
                    }
                }
            }
        }
    }
}
