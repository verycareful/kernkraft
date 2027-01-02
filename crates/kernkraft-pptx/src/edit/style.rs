// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Run, paragraph and list properties written into a body (ECMA-376 Part 1,
//! 21.1.2). What is not named stays as it was, attributes and elements Kern
//! does not know included.

use kernkraft_opc::NodeId;

use crate::xml::{self, EMU_PER_POINT};
use crate::PptxError;

use super::body::{self, Body, PARAGRAPH_ORDER};
use super::objects::{paint, NewEffects};

/// `ST_TextFontSize` runs from 1 to 4000 points (20.1.10.72), written in
/// hundredths.
const SIZES: std::ops::RangeInclusive<f64> = 1.0..=4000.0;
/// `ST_TextPoint`, the space between characters (20.1.10.74).
const SPACINGS: std::ops::RangeInclusive<f64> = -4000.0..=4000.0;
/// Percentages are written in thousandths of a percent (20.1.10.40).
const PERCENT: f64 = 1000.0;
const HUNDREDTHS: f64 = 100.0;
/// Where a tab stop may stand, in points: from the box's edge to as far as
/// `ST_Coordinate32` reaches in EMU (20.1.10.19).
const TAB_PLACES: std::ops::RangeInclusive<f64> = 0.0..=(i32::MAX as f64 / EMU_PER_POINT);
/// The list levels of `ST_TextIndentLevelType` (20.1.10.72).
const LEVELS: u8 = 8;
/// The hanging indent PowerPoint 365 gives a bullet and a number it turns on
/// in a text box, and the step of each level, in EMU, as its decks store
/// them.
const BULLET_HANG: i64 = 285_750;
const NUMBER_HANG: i64 = 342_900;
const LEVEL_STEP: i64 = 457_200;

#[derive(Debug, Clone, PartialEq, Eq, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ColourChoice {
    /// `RRGGBB`.
    Rgb(#[serde(deserialize_with = "hex")] u32),
    /// A theme colour as `ST_SchemeColorVal` names it, such as `accent1`.
    Theme(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CapsChoice {
    None,
    Small,
    All,
}

/// Changes to the look of text. `None` leaves a property as it is.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct RunStyle {
    pub bold: Option<bool>,
    pub italic: Option<bool>,
    pub underline: Option<bool>,
    pub strike: Option<bool>,
    /// In points.
    pub size: Option<f64>,
    /// How far above the baseline, as a percentage of the size.
    pub baseline: Option<f64>,
    pub caps: Option<CapsChoice>,
    /// Between characters, in points.
    pub spacing: Option<f64>,
    pub colour: Option<ColourChoice>,
    pub highlight: Option<Option<ColourChoice>>,
    pub typeface: Option<String>,
    pub language: Option<String>,
    /// An `ST_TextUnderlineType` such as `dashHeavy`, in place of `underline`.
    pub underline_style: Option<String>,
    /// `Some(None)` gives the underline the text's colour.
    pub underline_colour: Option<Option<ColourChoice>>,
    /// In place of `strike`.
    pub strike_style: Option<StrikeChoice>,
    /// `Some(None)` takes the letters' own outline away.
    pub outline: Option<Option<TextOutline>>,
    /// The letters' own shadow, glow and reflection.
    pub effects: Option<NewEffects>,
}

/// How text is struck through.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum StrikeChoice {
    None,
    Single,
    Double,
}

impl StrikeChoice {
    /// The `ST_TextStrikeType` name (20.1.10.79).
    fn written(self) -> &'static str {
        match self {
            StrikeChoice::None => "noStrike",
            StrikeChoice::Single => "sngStrike",
            StrikeChoice::Double => "dblStrike",
        }
    }
}

/// A line around each letter.
#[derive(Debug, Clone, PartialEq, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TextOutline {
    pub colour: ColourChoice,
    /// In points.
    pub width: f64,
}

/// `ST_LineWidth` runs to 1584 points (20.1.10.35).
const OUTLINE_WIDTHS: std::ops::RangeInclusive<f64> = 0.0..=1584.0;

impl RunStyle {
    pub fn is_empty(&self) -> bool {
        *self == RunStyle::default()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Alignment {
    Left,
    Center,
    Right,
    Justify,
    Distributed,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum LineSpacing {
    /// A percentage of single spacing.
    Percent(f64),
    Points(f64),
}

/// How text stands at a tab stop (`ST_TextTabAlignType`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum TabAlignment {
    Left,
    Center,
    Right,
    Decimal,
}

/// A tab stop, `position` in points from the box's inner left edge.
#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct TabStop {
    pub position: f64,
    pub align: TabAlignment,
}

/// Changes to how paragraphs are set. `None` leaves a property as it is.
/// Lengths are in points.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ParagraphChange {
    pub align: Option<Alignment>,
    pub level: Option<u8>,
    pub rtl: Option<bool>,
    pub margin_left: Option<f64>,
    pub indent: Option<f64>,
    pub line: Option<LineSpacing>,
    pub before: Option<LineSpacing>,
    pub after: Option<LineSpacing>,
    /// The paragraph's tab stops, in place of the ones it has or inherits.
    pub tabs: Option<Vec<TabStop>>,
}

/// What stands before each paragraph.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum List {
    None,
    Bullet(char),
    /// The bytes of a picture file.
    Picture(std::sync::Arc<[u8]>),
    /// A scheme of `ST_TextAutonumberScheme`, such as `arabicPeriod`.
    Numbered {
        scheme: String,
        start: u16,
    },
}

/// `ST_TextMargin` and `ST_TextIndent` reach this far, in points.
const MOST_MARGIN: f64 = 4032.0;
/// The last number `ST_TextBulletStartAtNum` allows.
const MOST_START: i64 = 32767;

fn emu(points: f64) -> String {
    ((points * EMU_PER_POINT).round() as i64).to_string()
}

fn within(value: f64, range: std::ops::RangeInclusive<f64>, what: &str) -> Result<f64, PptxError> {
    if range.contains(&value) {
        Ok(value)
    } else {
        Err(PptxError::BadValue(format!("{what} {value}")))
    }
}

impl Body<'_> {
    fn colour(&mut self, choice: &ColourChoice) -> Result<NodeId, PptxError> {
        let (element, value) = match choice {
            ColourChoice::Rgb(rgb) if *rgb <= 0x00FF_FFFF => ("srgbClr", format!("{rgb:06X}")),
            ColourChoice::Rgb(rgb) => {
                return Err(PptxError::BadValue(format!("colour {rgb:#x}")));
            }
            ColourChoice::Theme(name) => ("schemeClr", name.clone()),
        };
        let node = self.create(element)?;
        self.set(node, "val", &value)?;
        Ok(node)
    }

    fn holding(&mut self, name: &str, child: NodeId) -> Result<NodeId, PptxError> {
        let node = self.create(name)?;
        self.append(node, child)?;
        Ok(node)
    }

    /// The one element `text` writes, not yet anywhere.
    fn written(&mut self, text: &str) -> Result<NodeId, PptxError> {
        let holder = self.create("rPr")?;
        let made = super::slides::graft(self.doc, holder, 0, text)?;
        let first = *made.first().ok_or(PptxError::BadPosition)?;
        self.doc.remove(first)?;
        Ok(first)
    }

    /// Writes `style` into an `rPr` or one of its likes.
    pub(super) fn write_run(
        &mut self,
        properties: NodeId,
        style: &RunStyle,
    ) -> Result<(), PptxError> {
        let flags = [("b", style.bold), ("i", style.italic)];
        for (name, value) in flags {
            if let Some(value) = value {
                self.set(properties, name, if value { "1" } else { "0" })?;
            }
        }
        if let Some(on) = style.underline {
            self.set(properties, "u", if on { "sng" } else { "none" })?;
        }
        if let Some(on) = style.strike {
            self.set(
                properties,
                "strike",
                if on { "sngStrike" } else { "noStrike" },
            )?;
        }
        if let Some(name) = &style.underline_style {
            if !kernkraft_drawing::UNDERLINES
                .iter()
                .any(|(known, ..)| known == name)
            {
                return Err(PptxError::BadValue(format!("underline {name}")));
            }
            self.set(properties, "u", name)?;
        }
        if let Some(strike) = style.strike_style {
            self.set(properties, "strike", strike.written())?;
        }
        if let Some(size) = style.size {
            let size = within(size, SIZES, "font size")?;
            let written = (size * HUNDREDTHS).round() as i64;
            self.set(properties, "sz", &written.to_string())?;
        }
        if let Some(baseline) = style.baseline {
            let baseline = within(baseline, -10.0..=10.0, "a baseline")?;
            let written = (baseline * PERCENT).round() as i64;
            self.set(properties, "baseline", &written.to_string())?;
        }
        if let Some(caps) = style.caps {
            let written = match caps {
                CapsChoice::None => "none",
                CapsChoice::Small => "small",
                CapsChoice::All => "all",
            };
            self.set(properties, "cap", written)?;
        }
        if let Some(spacing) = style.spacing {
            let spacing = within(spacing, SPACINGS, "character spacing")?;
            let written = (spacing * HUNDREDTHS).round() as i64;
            self.set(properties, "spc", &written.to_string())?;
        }
        if let Some(language) = &style.language {
            self.set(properties, "lang", language)?;
        }
        let order = body::run_order();
        if let Some(colour) = &style.colour {
            let colour = self.colour(colour)?;
            let fill = self.holding("solidFill", colour)?;
            self.place(properties, &order, "solidFill", Some(fill))?;
        }
        if let Some(outline) = &style.outline {
            let node = match outline {
                Some(outline) => {
                    let width = within(outline.width, OUTLINE_WIDTHS, "outline width")?;
                    let colour = paint::colour(&outline.colour, 0.0)?;
                    Some(self.written(&format!(
                        "<a:ln w=\"{}\"><a:solidFill>{colour}</a:solidFill></a:ln>",
                        emu(width)
                    ))?)
                }
                None => None,
            };
            self.place(properties, &order, "ln", node)?;
        }
        if let Some(effects) = &style.effects {
            let list = self.written(&paint::effects(effects)?)?;
            self.place(properties, &order, "effectLst", Some(list))?;
        }
        if let Some(underline) = &style.underline_colour {
            let node = match underline {
                Some(choice) => {
                    let colour = paint::colour(choice, 0.0)?;
                    Some(self.written(&format!(
                        "<a:uFill><a:solidFill>{colour}</a:solidFill></a:uFill>"
                    ))?)
                }
                None => None,
            };
            self.place(properties, &order, "uFill", node)?;
        }
        if let Some(highlight) = &style.highlight {
            let node = match highlight {
                Some(choice) => {
                    let colour = self.colour(choice)?;
                    Some(self.holding("highlight", colour)?)
                }
                None => None,
            };
            self.place(properties, &order, "highlight", node)?;
        }
        if let Some(typeface) = &style.typeface {
            let latin = self.create("latin")?;
            self.set(latin, "typeface", typeface)?;
            self.place(properties, &order, "latin", Some(latin))?;
        }
        Ok(())
    }

    /// The `rPr` of an item, or the `endParaRPr` of a paragraph, made where
    /// there is none.
    pub(super) fn run_properties(&mut self, node: NodeId, end: bool) -> Result<NodeId, PptxError> {
        let name = if end { "endParaRPr" } else { "rPr" };
        if let Some(found) = self.drawing_child(node, name) {
            return Ok(found);
        }
        let made = self.create(name)?;
        if end {
            self.append(node, made)?;
        } else {
            self.doc.insert(node, 0, made)?;
        }
        Ok(made)
    }

    pub(super) fn paragraph_properties(&mut self, paragraph: NodeId) -> Result<NodeId, PptxError> {
        if let Some(found) = self.drawing_child(paragraph, "pPr") {
            return Ok(found);
        }
        let made = self.create("pPr")?;
        self.doc.insert(paragraph, 0, made)?;
        Ok(made)
    }

    fn spacing(&mut self, name: &str, spacing: LineSpacing) -> Result<NodeId, PptxError> {
        let (element, value) = match spacing {
            LineSpacing::Percent(percent) => (
                "spcPct",
                (within(percent, 0.0..=13_200.0, "spacing")? * PERCENT).round() as i64,
            ),
            LineSpacing::Points(points) => (
                "spcPts",
                (within(points, 0.0..=1584.0, "spacing")? * HUNDREDTHS).round() as i64,
            ),
        };
        let inner = self.create(element)?;
        self.set(inner, "val", &value.to_string())?;
        self.holding(name, inner)
    }

    pub(super) fn write_paragraph(
        &mut self,
        paragraph: NodeId,
        change: &ParagraphChange,
    ) -> Result<(), PptxError> {
        let properties = self.paragraph_properties(paragraph)?;
        if let Some(align) = change.align {
            let written = match align {
                Alignment::Left => "l",
                Alignment::Center => "ctr",
                Alignment::Right => "r",
                Alignment::Justify => "just",
                Alignment::Distributed => "dist",
            };
            self.set(properties, "algn", written)?;
        }
        if let Some(level) = change.level {
            if level > LEVELS {
                return Err(PptxError::BadValue(format!("list level {level}")));
            }
            self.set(properties, "lvl", &level.to_string())?;
        }
        if let Some(rtl) = change.rtl {
            self.set(properties, "rtl", if rtl { "1" } else { "0" })?;
        }
        if let Some(margin) = change.margin_left {
            let margin = within(margin, 0.0..=MOST_MARGIN, "a margin")?;
            self.set(properties, "marL", &emu(margin))?;
        }
        if let Some(indent) = change.indent {
            let indent = within(indent, -MOST_MARGIN..=MOST_MARGIN, "an indent")?;
            self.set(properties, "indent", &emu(indent))?;
        }
        let spacings = [
            ("lnSpc", change.line),
            ("spcBef", change.before),
            ("spcAft", change.after),
        ];
        for (name, spacing) in spacings {
            if let Some(spacing) = spacing {
                let node = self.spacing(name, spacing)?;
                self.place(properties, &PARAGRAPH_ORDER, name, Some(node))?;
            }
        }
        if let Some(tabs) = &change.tabs {
            let list = self.tab_list(tabs)?;
            self.place(properties, &PARAGRAPH_ORDER, "tabLst", Some(list))?;
        }
        Ok(())
    }

    fn tab_list(&mut self, tabs: &[TabStop]) -> Result<NodeId, PptxError> {
        let mut ordered = tabs.to_vec();
        for tab in &ordered {
            within(tab.position, TAB_PLACES, "tab stop")?;
        }
        ordered.sort_by(|a, b| a.position.total_cmp(&b.position));
        let list = self.create("tabLst")?;
        for tab in ordered {
            let node = self.create("tab")?;
            self.set(node, "pos", &emu(tab.position))?;
            let align = match tab.align {
                TabAlignment::Left => "l",
                TabAlignment::Center => "ctr",
                TabAlignment::Right => "r",
                TabAlignment::Decimal => "dec",
            };
            self.set(node, "algn", align)?;
            self.append(list, node)?;
        }
        Ok(list)
    }

    /// Makes the paragraph a list item, or none. `hangs` says whether what it
    /// inherits already hangs its first line for a bullet. `picture` is the
    /// relationship to the picture of a picture bullet.
    pub(super) fn write_list(
        &mut self,
        paragraph: NodeId,
        list: &List,
        hangs: bool,
        picture: Option<&str>,
    ) -> Result<(), PptxError> {
        let properties = self.paragraph_properties(paragraph)?;
        let level = xml::number::<i64>(self.doc, properties, "lvl").unwrap_or(0);
        let (mark, hang) = match list {
            List::Picture(_) => {
                let embed = picture.ok_or(PptxError::BadPosition)?;
                let mark = self.create("buBlip")?;
                let blip = format!("<a:blip r:embed=\"{embed}\"/>");
                super::slides::graft(self.doc, mark, 0, &blip)?;
                (mark, Some(BULLET_HANG))
            }
            List::None => {
                // A line keeps the indent of its level.
                self.set(properties, "marL", &(level * LEVEL_STEP).to_string())?;
                self.set(properties, "indent", "0")?;
                (self.create("buNone")?, None)
            }
            List::Bullet(character) => {
                let mark = self.create("buChar")?;
                self.set(mark, "char", &character.to_string())?;
                (mark, Some(BULLET_HANG))
            }
            List::Numbered { scheme, start } => {
                if kernkraft_typeset::number::NumberScheme::from_name(scheme).is_none() {
                    return Err(PptxError::BadValue(format!("numbering scheme {scheme}")));
                }
                let mark = self.create("buAutoNum")?;
                self.set(mark, "type", scheme)?;
                if !(1..=MOST_START).contains(&i64::from(*start)) {
                    return Err(PptxError::BadValue(format!(
                        "a list that starts at {start}"
                    )));
                }
                if *start != 1 {
                    self.set(mark, "startAt", &start.to_string())?;
                }
                (mark, Some(NUMBER_HANG))
            }
        };
        if let (Some(hang), false) = (hang, hangs) {
            self.set(properties, "marL", &(level * LEVEL_STEP + hang).to_string())?;
            self.set(properties, "indent", &(-hang).to_string())?;
        }
        if matches!(list, List::Bullet(_))
            && self.drawing_child(properties, "buFont").is_none()
            && self.drawing_child(properties, "buFontTx").is_none()
        {
            let font = self.create("buFont")?;
            self.set(font, "typeface", "Arial")?;
            self.place(properties, &PARAGRAPH_ORDER, "buFont", Some(font))?;
        }
        let name = xml::local(self.doc, mark).to_owned();
        self.place(properties, &PARAGRAPH_ORDER, &name, Some(mark))
    }
}

/// A colour written as six hex digits.
fn hex<'de, D: serde::Deserializer<'de>>(from: D) -> Result<u32, D::Error> {
    let text = <String as serde::Deserialize>::deserialize(from)?;
    u32::from_str_radix(&text, 16)
        .ok()
        .filter(|_| text.len() == 6)
        .ok_or_else(|| serde::de::Error::custom("a colour is six hex digits"))
}
