// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Colours and their transforms (ECMA-376 Part 1, 20.1.2.3).
//!
//! A colour is worked on in linear light and written out in sRGB. `tint` and
//! `shade` mix in linear light, as the examples of 20.1.2.3.31 and .34 do; the
//! hue, saturation and luminance transforms work on the HSL form of the sRGB
//! values (20.1.2.3.28), as do the single channel transforms on the sRGB
//! values themselves (20.1.2.3.5).

use kernkraft_opc::{NodeId, XmlDoc};
use kernkraft_scene::Rgba;

use crate::preset_colours::PRESET_COLOURS;
use crate::theme::{ColourMap, ColourScheme, Slot};
use crate::xml;
use crate::DrawingError;

/// The weights of red, green and blue in the luminance of linear sRGB
/// (IEC 61966-2-1).
const LUMINANCE: [f64; 3] = [0.2126, 0.7152, 0.0722];

/// A colour in linear light with straight alpha, each part from 0 to 1.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LinearRgba {
    pub r: f64,
    pub g: f64,
    pub b: f64,
    pub a: f64,
}

/// An sRGB value from 0 to 1 as linear light (IEC 61966-2-1).
fn decode(c: f64) -> f64 {
    if c <= 0.040_45 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

fn encode(l: f64) -> f64 {
    if l <= 0.003_130_8 {
        12.92 * l
    } else {
        1.055 * l.powf(1.0 / 2.4) - 0.055
    }
}

fn byte(share: f64) -> u8 {
    // The share is clamped, so the rounded value is a byte.
    (share.clamp(0.0, 1.0) * 255.0).round() as u8
}

/// `colour` with `shift` added to its hue in degrees, its saturation and its
/// luminance, the last two as fractions.
pub fn hsl_shifted(colour: Rgba, [hue, saturation, luminance]: [f64; 3]) -> Rgba {
    let mut hsl = Hsl::of([colour.r, colour.g, colour.b].map(|c| f64::from(c) / 255.0));
    hsl.hue += hue;
    hsl.saturation += saturation;
    hsl.luminance += luminance;
    let [r, g, b] = hsl.srgb().map(byte);
    Rgba {
        r,
        g,
        b,
        a: colour.a,
    }
}

impl LinearRgba {
    /// An sRGB colour as linear light.
    pub fn from_rgba(colour: Rgba) -> LinearRgba {
        let share = |c: u8| f64::from(c) / 255.0;
        LinearRgba {
            a: share(colour.a),
            ..LinearRgba::from_srgb([colour.r, colour.g, colour.b].map(share))
        }
    }

    pub(crate) fn from_srgb([r, g, b]: [f64; 3]) -> LinearRgba {
        LinearRgba {
            r: decode(r),
            g: decode(g),
            b: decode(b),
            a: 1.0,
        }
    }

    fn srgb(self) -> [f64; 3] {
        [self.r, self.g, self.b].map(|c| encode(c.clamp(0.0, 1.0)))
    }

    pub fn to_rgba(self) -> Rgba {
        let [r, g, b] = self.srgb().map(byte);
        Rgba {
            r,
            g,
            b,
            a: byte(self.a),
        }
    }

    fn clamped(self) -> LinearRgba {
        self.each(|v| v)
    }

    /// Red, green and blue changed by `f` and kept from 0 to 1.
    fn each(self, f: impl Fn(f64) -> f64) -> LinearRgba {
        LinearRgba {
            r: f(self.r).clamp(0.0, 1.0),
            g: f(self.g).clamp(0.0, 1.0),
            b: f(self.b).clamp(0.0, 1.0),
            a: self.a,
        }
    }

    /// The colour with its sRGB values changed by `f`.
    fn in_srgb(self, f: impl FnOnce([f64; 3]) -> [f64; 3]) -> LinearRgba {
        let [r, g, b] = f(self.srgb()).map(|c| decode(c.clamp(0.0, 1.0)));
        LinearRgba { r, g, b, a: self.a }
    }

    fn in_hsl(self, f: impl FnOnce(&mut Hsl)) -> LinearRgba {
        self.in_srgb(|srgb| {
            let mut hsl = Hsl::of(srgb);
            f(&mut hsl);
            hsl.srgb()
        })
    }
}

/// Hue in degrees, saturation and luminance from 0 to 1.
#[derive(Debug, Clone, Copy)]
struct Hsl {
    hue: f64,
    saturation: f64,
    luminance: f64,
}

impl Hsl {
    fn of([r, g, b]: [f64; 3]) -> Hsl {
        let high = r.max(g).max(b);
        let low = r.min(g).min(b);
        let chroma = high - low;
        let luminance = (high + low) / 2.0;
        if chroma <= 0.0 {
            return Hsl {
                hue: 0.0,
                saturation: 0.0,
                luminance,
            };
        }
        let sixth = if high == r {
            ((g - b) / chroma).rem_euclid(6.0)
        } else if high == g {
            (b - r) / chroma + 2.0
        } else {
            (r - g) / chroma + 4.0
        };
        Hsl {
            hue: 60.0 * sixth,
            saturation: chroma / (1.0 - (2.0 * luminance - 1.0).abs()),
            luminance,
        }
    }

    fn srgb(self) -> [f64; 3] {
        let saturation = self.saturation.clamp(0.0, 1.0);
        let luminance = self.luminance.clamp(0.0, 1.0);
        let chroma = (1.0 - (2.0 * luminance - 1.0).abs()) * saturation;
        let sixth = self.hue.rem_euclid(360.0) / 60.0;
        let second = chroma * (1.0 - (sixth.rem_euclid(2.0) - 1.0).abs());
        let (r, g, b) = match sixth as u32 {
            0 => (chroma, second, 0.0),
            1 => (second, chroma, 0.0),
            2 => (0.0, chroma, second),
            3 => (0.0, second, chroma),
            4 => (second, 0.0, chroma),
            _ => (chroma, 0.0, second),
        };
        let low = luminance - chroma / 2.0;
        [r + low, g + low, b + low]
    }
}

/// One transform of a colour. Shares are of one and hues are degrees.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Change {
    Tint(f64),
    Shade(f64),
    Complement,
    Inverse,
    Grey,
    Alpha(f64),
    AlphaOffset(f64),
    AlphaModulate(f64),
    Hue(f64),
    HueOffset(f64),
    HueModulate(f64),
    Saturation(f64),
    SaturationOffset(f64),
    SaturationModulate(f64),
    Luminance(f64),
    LuminanceOffset(f64),
    LuminanceModulate(f64),
    Red(f64),
    RedOffset(f64),
    RedModulate(f64),
    Green(f64),
    GreenOffset(f64),
    GreenModulate(f64),
    Blue(f64),
    BlueOffset(f64),
    BlueModulate(f64),
    Gamma,
    InverseGamma,
}

/// What one of the red, green and blue transforms does to its channel.
#[derive(Clone, Copy)]
enum Channel {
    Set,
    Add,
    Times,
}

impl Change {
    fn read(doc: &XmlDoc, node: NodeId) -> Result<Option<Change>, DrawingError> {
        let name = xml::local(doc, node);
        let share = || xml::needed(doc, node, "val", xml::percent);
        let degrees = || xml::needed(doc, node, "val", xml::angle);
        Ok(Some(match name {
            "tint" => Change::Tint(share()?),
            "shade" => Change::Shade(share()?),
            "comp" => Change::Complement,
            "inv" => Change::Inverse,
            "gray" => Change::Grey,
            "alpha" => Change::Alpha(share()?),
            "alphaOff" => Change::AlphaOffset(share()?),
            "alphaMod" => Change::AlphaModulate(share()?),
            "hue" => Change::Hue(degrees()?),
            "hueOff" => Change::HueOffset(degrees()?),
            "hueMod" => Change::HueModulate(share()?),
            "sat" => Change::Saturation(share()?),
            "satOff" => Change::SaturationOffset(share()?),
            "satMod" => Change::SaturationModulate(share()?),
            "lum" => Change::Luminance(share()?),
            "lumOff" => Change::LuminanceOffset(share()?),
            "lumMod" => Change::LuminanceModulate(share()?),
            "red" => Change::Red(share()?),
            "redOff" => Change::RedOffset(share()?),
            "redMod" => Change::RedModulate(share()?),
            "green" => Change::Green(share()?),
            "greenOff" => Change::GreenOffset(share()?),
            "greenMod" => Change::GreenModulate(share()?),
            "blue" => Change::Blue(share()?),
            "blueOff" => Change::BlueOffset(share()?),
            "blueMod" => Change::BlueModulate(share()?),
            "gamma" => Change::Gamma,
            "invGamma" => Change::InverseGamma,
            _ => return Ok(None),
        }))
    }

    fn apply(self, c: LinearRgba) -> LinearRgba {
        let channel = |index: usize, how: Channel, v: f64| {
            c.in_srgb(|mut srgb| {
                srgb[index] = match how {
                    Channel::Set => v,
                    Channel::Add => srgb[index] + v,
                    Channel::Times => srgb[index] * v,
                };
                srgb
            })
        };
        let alpha = |a: f64| LinearRgba {
            a: a.clamp(0.0, 1.0),
            ..c
        };
        // A hue shift stops at either end of the circle (20.1.2.3.16).
        let turn = |hue: f64| hue.clamp(0.0, 360.0);
        match self {
            Change::Tint(v) => c.each(|x| x * v + (1.0 - v)),
            Change::Shade(v) => c.each(|x| x * v),
            Change::Complement => c.in_hsl(|h| h.hue += 180.0),
            Change::Inverse => c.each(|x| 1.0 - x),
            Change::Grey => {
                let y = LUMINANCE[0] * c.r + LUMINANCE[1] * c.g + LUMINANCE[2] * c.b;
                c.each(|_| y)
            }
            Change::Alpha(v) => alpha(v),
            Change::AlphaOffset(v) => alpha(c.a + v),
            Change::AlphaModulate(v) => alpha(c.a * v),
            Change::Hue(v) => c.in_hsl(|h| h.hue = turn(v)),
            Change::HueOffset(v) => c.in_hsl(|h| h.hue = turn(h.hue + v)),
            Change::HueModulate(v) => c.in_hsl(|h| h.hue = turn(h.hue * v)),
            Change::Saturation(v) => c.in_hsl(|h| h.saturation = v),
            Change::SaturationOffset(v) => c.in_hsl(|h| h.saturation += v),
            Change::SaturationModulate(v) => c.in_hsl(|h| h.saturation *= v),
            Change::Luminance(v) => c.in_hsl(|h| h.luminance = v),
            Change::LuminanceOffset(v) => c.in_hsl(|h| h.luminance += v),
            Change::LuminanceModulate(v) => c.in_hsl(|h| h.luminance *= v),
            Change::Red(v) => channel(0, Channel::Set, v),
            Change::RedOffset(v) => channel(0, Channel::Add, v),
            Change::RedModulate(v) => channel(0, Channel::Times, v),
            Change::Green(v) => channel(1, Channel::Set, v),
            Change::GreenOffset(v) => channel(1, Channel::Add, v),
            Change::GreenModulate(v) => channel(1, Channel::Times, v),
            Change::Blue(v) => channel(2, Channel::Set, v),
            Change::BlueOffset(v) => channel(2, Channel::Add, v),
            Change::BlueModulate(v) => channel(2, Channel::Times, v),
            Change::Gamma => c.each(encode),
            Change::InverseGamma => c.each(decode),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
enum Base {
    Srgb([u8; 3]),
    /// Linear light, as `scrgbClr` gives it (20.1.2.3.30).
    Linear([f64; 3]),
    Hsl {
        hue: f64,
        saturation: f64,
        luminance: f64,
    },
    /// A name of the theme's colours as a shape writes it.
    Scheme(SchemeName),
}

/// `ST_SchemeColorVal` (20.1.10.54).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SchemeName {
    /// One of the names the colour map translates, by its place in the map.
    Mapped(usize),
    /// One of the theme's dark and light colours, named directly.
    Direct(Slot),
    Placeholder,
}

impl SchemeName {
    fn parse(name: &str) -> Option<SchemeName> {
        match name {
            "phClr" => Some(SchemeName::Placeholder),
            "dk1" => Some(SchemeName::Direct(Slot::Dark1)),
            "lt1" => Some(SchemeName::Direct(Slot::Light1)),
            "dk2" => Some(SchemeName::Direct(Slot::Dark2)),
            "lt2" => Some(SchemeName::Direct(Slot::Light2)),
            _ => ColourMap::NAMES
                .iter()
                .position(|&n| n == name)
                .map(SchemeName::Mapped),
        }
    }
}

/// What a colour is worked out against.
#[derive(Debug, Clone, Copy)]
pub struct Palette<'a> {
    pub scheme: &'a ColourScheme,
    pub map: ColourMap,
    /// What `phClr` stands for: the colour of the style reference being
    /// followed.
    pub placeholder: Option<LinearRgba>,
}

impl<'a> Palette<'a> {
    pub fn new(scheme: &'a ColourScheme, map: ColourMap) -> Palette<'a> {
        Palette {
            scheme,
            map,
            placeholder: None,
        }
    }

    /// This palette inside a style whose reference gave `colour`.
    pub fn with_placeholder(self, colour: Option<&Colour>) -> Result<Palette<'a>, DrawingError> {
        let placeholder = colour.map(|c| c.resolve(&self)).transpose()?;
        Ok(Palette {
            placeholder,
            ..self
        })
    }
}

/// A colour as a document writes it: where it starts and what is done to it,
/// in order.
#[derive(Debug, Clone, PartialEq)]
pub struct Colour {
    base: Base,
    changes: Vec<Change>,
}

impl Colour {
    /// An sRGB colour with nothing done to it, for what a document leaves to
    /// the program that shows it.
    pub fn rgb(rgb: [u8; 3]) -> Colour {
        Colour {
            base: Base::Srgb(rgb),
            changes: Vec::new(),
        }
    }

    pub fn srgb(rgb: [u8; 3]) -> Colour {
        Colour {
            base: Base::Srgb(rgb),
            changes: Vec::new(),
        }
    }

    /// A theme colour by the name `schemeClr` gives it, such as `tx1`.
    pub(crate) fn themed(name: &str) -> Result<Colour, DrawingError> {
        let scheme = SchemeName::parse(name).ok_or_else(|| DrawingError::BadValue {
            element: "schemeClr".to_owned(),
            name: "val",
            value: name.to_owned(),
        })?;
        Ok(Colour {
            base: Base::Scheme(scheme),
            changes: Vec::new(),
        })
    }

    /// The colour of a colour element, or `None` for any other element.
    pub fn read(doc: &XmlDoc, node: NodeId) -> Result<Option<Colour>, DrawingError> {
        let base = match xml::local(doc, node) {
            "srgbClr" => Base::Srgb(xml::needed(doc, node, "val", hex)?),
            "scrgbClr" => Base::Linear([
                xml::needed(doc, node, "r", xml::percent)?,
                xml::needed(doc, node, "g", xml::percent)?,
                xml::needed(doc, node, "b", xml::percent)?,
            ]),
            "hslClr" => Base::Hsl {
                hue: xml::needed(doc, node, "hue", xml::angle)?,
                saturation: xml::needed(doc, node, "sat", xml::percent)?,
                luminance: xml::needed(doc, node, "lum", xml::percent)?,
            },
            "sysClr" => Base::Srgb(system(doc, node)?),
            "schemeClr" => Base::Scheme(xml::needed(doc, node, "val", SchemeName::parse)?),
            "prstClr" => Base::Srgb(xml::needed(doc, node, "val", preset)?),
            _ => return Ok(None),
        };
        let mut changes = Vec::new();
        for child in xml::elements(doc, node) {
            changes.extend(Change::read(doc, child)?);
        }
        Ok(Some(Colour { base, changes }))
    }

    /// The first colour element inside `node`.
    pub fn inside(doc: &XmlDoc, node: NodeId) -> Result<Option<Colour>, DrawingError> {
        for child in xml::elements(doc, node) {
            if let Some(colour) = Colour::read(doc, child)? {
                return Ok(Some(colour));
            }
        }
        Ok(None)
    }

    /// The colour inside `node`, which must have one.
    pub(crate) fn required_inside(doc: &XmlDoc, node: NodeId) -> Result<Colour, DrawingError> {
        Colour::inside(doc, node)?.ok_or_else(|| xml::missing(doc, node, "colour"))
    }

    /// The red, green and blue of an sRGB colour with nothing done to it.
    pub fn plain_rgb(&self) -> Option<[u8; 3]> {
        match self.base {
            Base::Srgb(rgb) if self.changes.is_empty() => Some(rgb),
            _ => None,
        }
    }

    /// The name `schemeClr` gives a theme colour that is changed by nothing
    /// but its opacity, such as `accent1`; `None` for any other colour.
    pub fn theme_name(&self) -> Option<&'static str> {
        let opacity_only = self.changes.iter().all(|c| {
            matches!(
                c,
                Change::Alpha(_) | Change::AlphaOffset(_) | Change::AlphaModulate(_)
            )
        });
        match self.base {
            Base::Scheme(name) if opacity_only => match name {
                SchemeName::Mapped(index) => ColourMap::NAMES.get(index).copied(),
                SchemeName::Direct(slot) => Some(slot.name()),
                SchemeName::Placeholder => None,
            },
            _ => None,
        }
    }

    pub fn resolve(&self, palette: &Palette<'_>) -> Result<LinearRgba, DrawingError> {
        let mut colour = match self.base {
            Base::Srgb(rgb) => LinearRgba::from_srgb(rgb.map(|v| f64::from(v) / 255.0)),
            Base::Linear([r, g, b]) => LinearRgba { r, g, b, a: 1.0 }.clamped(),
            Base::Hsl {
                hue,
                saturation,
                luminance,
            } => LinearRgba::from_srgb(
                Hsl {
                    hue,
                    saturation,
                    luminance,
                }
                .srgb(),
            ),
            Base::Scheme(SchemeName::Placeholder) => {
                palette.placeholder.ok_or(DrawingError::NoPlaceholder)?
            }
            Base::Scheme(SchemeName::Direct(slot)) => themed(palette, slot)?,
            Base::Scheme(SchemeName::Mapped(index)) => themed(palette, palette.map.slot(index))?,
        };
        for change in &self.changes {
            colour = change.apply(colour);
        }
        Ok(colour)
    }
}

/// A theme colour. Theme colours name no other theme colour, so they are
/// worked out with no placeholder.
fn themed(palette: &Palette<'_>, slot: Slot) -> Result<LinearRgba, DrawingError> {
    let colour = palette.scheme.get(slot);
    if matches!(colour.base, Base::Scheme(_)) {
        return Err(DrawingError::BadValue {
            element: "clrScheme".to_owned(),
            name: "colour",
            value: "schemeClr".to_owned(),
        });
    }
    colour.resolve(palette)
}

fn hex(text: &str) -> Option<[u8; 3]> {
    if text.len() != 6 || !text.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let [_, r, g, b] = u32::from_str_radix(text, 16).ok()?.to_be_bytes();
    Some([r, g, b])
}

/// A system colour is what the writing program last saw it as (20.1.10.58).
/// Without that, only the window and its text are known: white and black.
fn system(doc: &XmlDoc, node: NodeId) -> Result<[u8; 3], DrawingError> {
    if let Some(last) = xml::optional(doc, node, "lastClr", hex)? {
        return Ok(last);
    }
    match xml::required(doc, node, "val")? {
        "window" => Ok([255, 255, 255]),
        "windowText" => Ok([0, 0, 0]),
        other => Err(DrawingError::UnknownSystemColour(other.to_owned())),
    }
}

fn preset(name: &str) -> Option<[u8; 3]> {
    PRESET_COLOURS
        .binary_search_by_key(&name, |&(n, _)| n)
        .ok()
        .map(|i| PRESET_COLOURS[i].1)
}
