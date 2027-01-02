// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! The theme: its colours, fonts and styles, and the maps from a shape's colour names
//! to them (ECMA-376 Part 1, 20.1.6 and 19.3.1.6).

use kernkraft_opc::{NodeId, XmlDoc};

use crate::colour::{Colour, Palette};
use crate::effect::{read_effects, EffectSpec};
use crate::fill::Fill;
use crate::line::Line;
use crate::style::StyleRef;
use crate::xml;
use crate::DrawingError;

/// The twelve colours of a theme, in the order of `clrScheme`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Slot {
    Dark1,
    Light1,
    Dark2,
    Light2,
    Accent1,
    Accent2,
    Accent3,
    Accent4,
    Accent5,
    Accent6,
    Hyperlink,
    FollowedHyperlink,
}

impl Slot {
    const ALL: [(Slot, &'static str); 12] = [
        (Slot::Dark1, "dk1"),
        (Slot::Light1, "lt1"),
        (Slot::Dark2, "dk2"),
        (Slot::Light2, "lt2"),
        (Slot::Accent1, "accent1"),
        (Slot::Accent2, "accent2"),
        (Slot::Accent3, "accent3"),
        (Slot::Accent4, "accent4"),
        (Slot::Accent5, "accent5"),
        (Slot::Accent6, "accent6"),
        (Slot::Hyperlink, "hlink"),
        (Slot::FollowedHyperlink, "folHlink"),
    ];

    /// The name `clrScheme` and `schemeClr` give the slot.
    pub(crate) fn name(self) -> &'static str {
        Slot::ALL
            .iter()
            .find(|(slot, _)| *slot == self)
            .map_or("dk1", |(_, name)| name)
    }

    fn parse(name: &str) -> Option<Slot> {
        Slot::ALL.iter().find(|s| s.1 == name).map(|s| s.0)
    }
}

/// The colours of a theme.
#[derive(Debug, Clone, PartialEq)]
pub struct ColourScheme {
    colours: [Colour; 12],
}

impl ColourScheme {
    /// A `clrScheme` element.
    pub fn read(doc: &XmlDoc, node: NodeId) -> Result<ColourScheme, DrawingError> {
        let mut colours = Vec::with_capacity(Slot::ALL.len());
        for (_, name) in Slot::ALL {
            let slot = xml::required_child(doc, node, name)?;
            colours.push(Colour::required_inside(doc, slot)?);
        }
        let colours = colours
            .try_into()
            .map_err(|_| xml::missing(doc, node, "colour"))?;
        Ok(ColourScheme { colours })
    }

    pub fn get(&self, slot: Slot) -> &Colour {
        &self.colours[slot as usize]
    }
}

/// Which theme colour each of a shape's colour names stands for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ColourMap {
    slots: [Slot; 12],
}

impl ColourMap {
    /// The names a map translates (19.3.1.6).
    pub(crate) const NAMES: [&'static str; 12] = [
        "bg1", "tx1", "bg2", "tx2", "accent1", "accent2", "accent3", "accent4", "accent5",
        "accent6", "hlink", "folHlink",
    ];

    pub(crate) fn slot(&self, name: usize) -> Slot {
        self.slots[name]
    }

    /// An element that carries the map as attributes: a master's `clrMap`, or
    /// an `overrideClrMapping`.
    pub fn read(doc: &XmlDoc, node: NodeId) -> Result<ColourMap, DrawingError> {
        let mut map = ColourMap::default();
        for (slot, name) in map.slots.iter_mut().zip(ColourMap::NAMES) {
            *slot = xml::needed(doc, node, name, Slot::parse)?;
        }
        Ok(map)
    }

    /// The map a layout's or slide's `clrMapOvr` element brings, or `None`
    /// where it keeps the one it inherits (`masterClrMapping`).
    pub fn read_override(doc: &XmlDoc, node: NodeId) -> Result<Option<ColourMap>, DrawingError> {
        xml::child(doc, node, "overrideClrMapping")
            .map(|map| ColourMap::read(doc, map))
            .transpose()
    }

    /// The map in force on a slide: its own override, else its layout's,
    /// else the master's.
    pub fn in_force(
        master: ColourMap,
        layout: Option<ColourMap>,
        slide: Option<ColourMap>,
    ) -> ColourMap {
        slide.or(layout).unwrap_or(master)
    }
}

impl Default for ColourMap {
    /// Text dark on a light background.
    fn default() -> ColourMap {
        ColourMap {
            slots: [
                Slot::Light1,
                Slot::Dark1,
                Slot::Light2,
                Slot::Dark2,
                Slot::Accent1,
                Slot::Accent2,
                Slot::Accent3,
                Slot::Accent4,
                Slot::Accent5,
                Slot::Accent6,
                Slot::Hyperlink,
                Slot::FollowedHyperlink,
            ],
        }
    }
}

/// The heading or the body fonts of a theme.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct FontCollection {
    pub latin: String,
    pub east_asian: String,
    pub complex: String,
    /// A typeface for each script tag (ISO 15924) the theme names.
    pub scripts: Vec<(String, String)>,
}

impl FontCollection {
    fn read(doc: &XmlDoc, node: NodeId) -> Result<FontCollection, DrawingError> {
        let face = |name: &'static str| -> Result<String, DrawingError> {
            let element = xml::required_child(doc, node, name)?;
            Ok(xml::required(doc, element, "typeface")?.to_owned())
        };
        let mut scripts = Vec::new();
        for font in xml::elements(doc, node).filter(|&c| xml::local(doc, c) == "font") {
            scripts.push((
                xml::required(doc, font, "script")?.to_owned(),
                xml::required(doc, font, "typeface")?.to_owned(),
            ));
        }
        Ok(FontCollection {
            latin: face("latin")?,
            east_asian: face("ea")?,
            complex: face("cs")?,
            scripts,
        })
    }
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct FontScheme {
    pub major: FontCollection,
    pub minor: FontCollection,
}

impl FontScheme {
    fn read(doc: &XmlDoc, node: NodeId) -> Result<FontScheme, DrawingError> {
        Ok(FontScheme {
            major: FontCollection::read(doc, xml::required_child(doc, node, "majorFont")?)?,
            minor: FontCollection::read(doc, xml::required_child(doc, node, "minorFont")?)?,
        })
    }

    /// The family a run's `typeface` stands for. A name such as `+mn-ea`
    /// points into the theme (20.1.4.1.16); where the theme leaves an East
    /// Asian or complex face empty, the one for `script` is taken. `None`
    /// where the theme names none.
    pub fn resolve<'a>(&'a self, typeface: &'a str, script: Option<&str>) -> Option<&'a str> {
        let Some(reference) = typeface.strip_prefix('+') else {
            return Some(typeface).filter(|t| !t.is_empty());
        };
        let (collection, kind) = reference.split_once('-')?;
        let fonts = match collection {
            "mj" => &self.major,
            "mn" => &self.minor,
            _ => return None,
        };
        let face = match kind {
            "lt" => &fonts.latin,
            "ea" => &fonts.east_asian,
            "cs" => &fonts.complex,
            _ => return None,
        };
        if !face.is_empty() {
            return Some(face);
        }
        fonts
            .scripts
            .iter()
            .find(|(tag, _)| kind != "lt" && Some(tag.as_str()) == script)
            .map(|(_, face)| face.as_str())
    }
}

/// The numbers of background fill styles start above this (20.1.4.2.10).
const BACKGROUND_STYLES: u32 = 1000;

/// The fills and lines a shape's style picks from, each list from the
/// subtlest to the most intense.
#[derive(Debug, Clone, PartialEq)]
pub struct FormatScheme {
    pub fills: Vec<Fill>,
    pub lines: Vec<Line>,
    pub background_fills: Vec<Fill>,
    pub effects: Vec<Vec<EffectSpec>>,
}

impl FormatScheme {
    fn read(doc: &XmlDoc, node: NodeId) -> Result<FormatScheme, DrawingError> {
        let fills = |name| -> Result<Vec<Fill>, DrawingError> {
            let list = xml::required_child(doc, node, name)?;
            let mut fills = Vec::new();
            for element in xml::elements(doc, list) {
                fills.extend(Fill::read(doc, element)?);
            }
            Ok(fills)
        };
        let list = xml::required_child(doc, node, "lnStyleLst")?;
        Ok(FormatScheme {
            fills: fills("fillStyleLst")?,
            lines: xml::elements(doc, list)
                .map(|line| Line::read(doc, line))
                .collect::<Result<_, _>>()?,
            background_fills: fills("bgFillStyleLst")?,
            effects: {
                let list = xml::required_child(doc, node, "effectStyleLst")?;
                xml::elements(doc, list)
                    .map(|style| Ok(read_effects(doc, style)?.unwrap_or_default()))
                    .collect::<Result<_, DrawingError>>()?
            },
        })
    }
}

/// A theme's colours, fonts and styles.
#[derive(Debug, Clone, PartialEq)]
pub struct Theme {
    pub colours: ColourScheme,
    pub fonts: FontScheme,
    pub formats: FormatScheme,
}

impl Theme {
    /// A theme part, whose root is `theme`.
    pub fn read(doc: &XmlDoc) -> Result<Theme, DrawingError> {
        let elements = xml::required_child(doc, doc.root(), "themeElements")?;
        Ok(Theme {
            colours: ColourScheme::read(doc, xml::required_child(doc, elements, "clrScheme")?)?,
            fonts: FontScheme::read(doc, xml::required_child(doc, elements, "fontScheme")?)?,
            formats: FormatScheme::read(doc, xml::required_child(doc, elements, "fmtScheme")?)?,
        })
    }

    /// This theme with the schemes a theme override part (`themeOverride`)
    /// replaces.
    pub fn overridden(&self, doc: &XmlDoc) -> Result<Theme, DrawingError> {
        let mut theme = self.clone();
        if let Some(node) = xml::child(doc, doc.root(), "clrScheme") {
            theme.colours = ColourScheme::read(doc, node)?;
        }
        if let Some(node) = xml::child(doc, doc.root(), "fontScheme") {
            theme.fonts = FontScheme::read(doc, node)?;
        }
        if let Some(node) = xml::child(doc, doc.root(), "fmtScheme") {
            theme.formats = FormatScheme::read(doc, node)?;
        }
        Ok(theme)
    }

    /// The fill a `fillRef` or background reference picks, with the palette
    /// to work it out against: `None` for numbers 0 and 1000, which pick none
    /// (20.1.4.2.10).
    pub fn styled_fill<'a>(
        &'a self,
        reference: &StyleRef,
        palette: Palette<'a>,
    ) -> Result<Option<(&'a Fill, Palette<'a>)>, DrawingError> {
        let (list, number) = match reference.index {
            0 | BACKGROUND_STYLES => return Ok(None),
            n if n > BACKGROUND_STYLES => (&self.formats.background_fills, n - BACKGROUND_STYLES),
            n => (&self.formats.fills, n),
        };
        let fill = list
            .get(number as usize - 1)
            .ok_or(DrawingError::NoStyle(reference.index))?;
        let palette = palette.with_placeholder(reference.colour.as_ref())?;
        Ok(Some((fill, palette)))
    }

    /// The effects an `effectRef` picks, with their palette: `None` for
    /// number 0.
    pub fn styled_effects<'a>(
        &'a self,
        reference: &StyleRef,
        palette: Palette<'a>,
    ) -> Result<Option<(&'a [EffectSpec], Palette<'a>)>, DrawingError> {
        let Some(at) = (reference.index as usize).checked_sub(1) else {
            return Ok(None);
        };
        let effects = self
            .formats
            .effects
            .get(at)
            .ok_or(DrawingError::NoStyle(reference.index))?;
        let palette = palette.with_placeholder(reference.colour.as_ref())?;
        Ok(Some((effects, palette)))
    }

    /// The line an `lnRef` picks, with its palette: `None` for number 0.
    pub fn styled_line<'a>(
        &'a self,
        reference: &StyleRef,
        palette: Palette<'a>,
    ) -> Result<Option<(&'a Line, Palette<'a>)>, DrawingError> {
        let Some(at) = (reference.index as usize).checked_sub(1) else {
            return Ok(None);
        };
        let line = self
            .formats
            .lines
            .get(at)
            .ok_or(DrawingError::NoStyle(reference.index))?;
        let palette = palette.with_placeholder(reference.colour.as_ref())?;
        Ok(Some((line, palette)))
    }
}
