// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Reading a text body (ECMA-376 Part 1, 21.1.2). A property is that of the
//! nearest level that says it: the run, the paragraph, the body's list style
//! at the paragraph's level, the shape's style, then what is inherited.

use kernkraft_opc::{NodeId, XmlDoc};
use kernkraft_typeset::bullet::{Bullet, BulletKind, BulletSize};
use kernkraft_typeset::number::NumberScheme;
use kernkraft_typeset::paragraph::{
    Align, Caps, FontSpec, Paragraph, ParagraphStyle, Run, Spacing,
};
use kernkraft_typeset::tabs::{Tab, TabAlign};

use crate::colour::Colour;
use crate::effect::read_effects;
use crate::fill::Fill;
use crate::line::Line;
use crate::mc::alternate_children;
use crate::text::equation;
use crate::text::{
    BodyProperties, BulletLook, Link, Look, Strike, StyleText, Text, TextContext, TextSource,
    Underline, UnderlinePattern, UNDERLINES,
};
use crate::xml;
use crate::DrawingError;

/// The most characters of one bullet.
const MOST_BULLET: usize = 16;

/// The namespaces of relationship ids, transitional and strict.
const RELATIONSHIPS: [&str; 2] = [
    "http://schemas.openxmlformats.org/officeDocument/2006/relationships",
    "http://purl.oclc.org/ooxml/officeDocument/relationships",
];

/// `ST_TextFontSize` and the other text measures are in hundredths of a
/// point (20.1.10.68).
const HUNDREDTHS: f64 = 100.0;
/// The size of text that says none: `sz` of 1800 (21.1.2.3.9).
const DEFAULT_SIZE: f64 = 18.0;
/// The most a paragraph margin or indent may measure, in points: 51206400
/// EMU (`ST_TextMargin` 20.1.10.72, `ST_TextIndent` 20.1.10.65).
const MOST_MARGIN: f64 = 4032.0;
/// The numbers a numbered list may start at (`ST_TextBulletStartAtNum`,
/// 20.1.10.65).
const START_AT: std::ops::RangeInclusive<u32> = 1..=32_767;
/// Text that names no size to kern from is not kerned: PowerPoint breaks
/// its lines so, whatever 21.1.2.3.9 says of an omitted `kern`.
const DEFAULT_KERN: f64 = f64::INFINITY;
/// The character a line break within a paragraph is set as (UAX #14 BK).
const BREAK: &str = "\u{b}";

#[derive(Clone, Copy)]
enum Level<'a> {
    Element(&'a XmlDoc, NodeId),
    Style(&'a StyleText),
}

/// The paragraph properties of a paragraph, nearest first, and the run
/// properties that go with them.
pub(super) struct Chain<'a> {
    levels: Vec<Level<'a>>,
}

impl<'a> Chain<'a> {
    fn of(source: &TextSource<'a>, paragraph: Option<NodeId>, level: u8) -> Chain<'a> {
        let name = format!("lvl{}pPr", u16::from(level) + 1);
        let listed = |doc: &'a XmlDoc, list: NodeId| {
            [name.as_str(), "defPPr"]
                .into_iter()
                .filter_map(move |wanted| xml::child(doc, list, wanted))
                .map(move |node| Level::Element(doc, node))
                .collect::<Vec<_>>()
        };
        let mut levels: Vec<Level<'a>> = paragraph
            .map(|node| Level::Element(source.doc, node))
            .into_iter()
            .collect();
        if let Some(own) = xml::child(source.doc, source.body, "lstStyle") {
            levels.extend(listed(source.doc, own));
        }
        levels.push(Level::Style(source.style));
        for level in source.inherited {
            if let Some(list) = level.list_style {
                levels.extend(listed(level.doc, list));
            }
        }
        Chain { levels }
    }

    fn elements(&self) -> impl Iterator<Item = (&'a XmlDoc, NodeId)> + '_ {
        self.levels.iter().filter_map(|level| match *level {
            Level::Element(doc, node) => Some((doc, node)),
            Level::Style(_) => None,
        })
    }

    fn attribute<T>(
        &self,
        name: &'static str,
        parse: impl Fn(&str) -> Option<T>,
    ) -> Result<Option<T>, DrawingError> {
        for (doc, node) in self.elements() {
            if let Some(v) = xml::optional(doc, node, name, &parse)? {
                return Ok(Some(v));
            }
        }
        Ok(None)
    }

    /// The nearest child with one of these names.
    fn child(&self, names: &[&str]) -> Option<(&'a XmlDoc, NodeId)> {
        self.elements().find_map(|(doc, node)| {
            xml::elements(doc, node)
                .find(|&c| names.contains(&xml::local(doc, c)))
                .map(|c| (doc, c))
        })
    }
}

/// The run properties of one run, nearest first.
pub(super) struct RunChain<'a> {
    levels: Vec<Level<'a>>,
}

impl<'a> RunChain<'a> {
    /// The run's own properties, then the default run properties of each
    /// paragraph level.
    pub(super) fn of(own: Option<(&'a XmlDoc, NodeId)>, paragraph: &Chain<'a>) -> RunChain<'a> {
        let mut levels: Vec<Level<'a>> =
            own.map(|(d, n)| Level::Element(d, n)).into_iter().collect();
        for level in &paragraph.levels {
            match *level {
                Level::Element(doc, node) => {
                    levels.extend(xml::child(doc, node, "defRPr").map(|c| Level::Element(doc, c)));
                }
                Level::Style(style) => levels.push(Level::Style(style)),
            }
        }
        RunChain { levels }
    }

    fn attribute<T>(
        &self,
        name: &'static str,
        parse: impl Fn(&str) -> Option<T>,
        styled: impl Fn(&StyleText) -> Option<T>,
    ) -> Result<Option<T>, DrawingError> {
        for level in &self.levels {
            let found = match *level {
                Level::Element(doc, node) => xml::optional(doc, node, name, &parse)?,
                Level::Style(style) => styled(style),
            };
            if found.is_some() {
                return Ok(found);
            }
        }
        Ok(None)
    }

    fn child(&self, name: &str) -> Option<(&'a XmlDoc, NodeId)> {
        self.levels.iter().find_map(|level| match *level {
            Level::Element(doc, node) => xml::child(doc, node, name).map(|c| (doc, c)),
            Level::Style(_) => None,
        })
    }

    /// The nearest run properties holding a child named `name`.
    fn holder(&self, name: &str) -> Option<(&'a XmlDoc, NodeId)> {
        self.levels.iter().find_map(|level| match *level {
            Level::Element(doc, node) => xml::child(doc, node, name).map(|_| (doc, node)),
            Level::Style(_) => None,
        })
    }

    fn fill(&self) -> Result<Option<Fill>, DrawingError> {
        for level in &self.levels {
            let found = match *level {
                Level::Element(doc, node) => Fill::inside(doc, node)?,
                Level::Style(style) => style.colour.clone().map(Fill::Solid),
            };
            if found.is_some() {
                return Ok(found);
            }
        }
        Ok(None)
    }

    fn typeface(&self, element: &str, styled: bool) -> Result<Option<String>, DrawingError> {
        for level in &self.levels {
            match *level {
                Level::Element(doc, node) => {
                    if let Some(face) = xml::child(doc, node, element) {
                        return Ok(Some(xml::required(doc, face, "typeface")?.to_owned()));
                    }
                }
                Level::Style(style) => {
                    if let (true, Some(face)) = (styled, &style.typeface) {
                        return Ok(Some(face.clone()));
                    }
                }
            }
        }
        Ok(None)
    }
}

/// Which of a run's typefaces a character is set in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Latin,
    EastAsian,
    Complex,
    Symbol,
}

/// The blocks of the Unicode Standard that hold East Asian and complex
/// script letters, and the private use codes symbol fonts are mapped at.
fn kind(c: char) -> Kind {
    match u32::from(c) {
        0x0590..=0x109F | 0x1780..=0x17FF | 0xFB1D..=0xFDFF | 0xFE70..=0xFEFF => Kind::Complex,
        0x1100..=0x11FF
        | 0x2E80..=0x9FFF
        | 0xA000..=0xA4CF
        | 0xAC00..=0xD7AF
        | 0xF900..=0xFAFF
        | 0xFE30..=0xFE4F
        | 0xFF00..=0xFFEF
        | 0x2_0000..=0x3_FFFF => Kind::EastAsian,
        0xF000..=0xF0FF => Kind::Symbol,
        _ => Kind::Latin,
    }
}

/// The text cut where the typeface it takes changes. White space goes with
/// what stands before it.
fn stretches(text: &str) -> Vec<(Kind, &str)> {
    let mut cuts: Vec<(Kind, usize)> = Vec::new();
    for (at, c) in text.char_indices() {
        let kind = kind(c);
        match cuts.last() {
            Some(&(last, _)) if last == kind || c.is_whitespace() => {}
            _ => cuts.push((kind, at)),
        }
    }
    let mut out = Vec::with_capacity(cuts.len().max(1));
    for (i, &(kind, start)) in cuts.iter().enumerate() {
        let end = cuts.get(i + 1).map_or(text.len(), |&(_, at)| at);
        out.push((kind, &text[start..end]));
    }
    if out.is_empty() {
        out.push((Kind::Latin, text));
    }
    out
}

/// The script (ISO 15924) a language is written in, for a theme's fonts by
/// script.
fn script(language: &str) -> Option<&'static str> {
    let mut parts = language.split('-');
    let primary = parts.next()?;
    let region = parts.next().unwrap_or_default();
    Some(match primary {
        "ja" => "Jpan",
        "ko" => "Hang",
        "zh" if matches!(region, "TW" | "HK" | "MO" | "Hant") => "Hant",
        "zh" => "Hans",
        "ar" | "fa" | "ur" => "Arab",
        "he" | "yi" => "Hebr",
        "hi" | "mr" | "ne" | "sa" => "Deva",
        "bn" | "as" => "Beng",
        "ta" => "Taml",
        "te" => "Telu",
        "kn" => "Knda",
        "ml" => "Mlym",
        "gu" => "Gujr",
        "pa" => "Guru",
        "th" => "Thai",
        "km" => "Khmr",
        "my" => "Mymr",
        _ => return None,
    })
}

fn hundredths(text: &str) -> Option<f64> {
    text.parse::<f64>()
        .ok()
        .filter(|v| v.is_finite())
        .map(|v| v / HUNDREDTHS)
}

fn underline(text: &str) -> Option<(Underline, UnderlinePattern)> {
    UNDERLINES
        .iter()
        .find(|(name, _, _)| *name == text)
        .map(|&(_, line, pattern)| (line, pattern))
}

fn strike(text: &str) -> Option<Strike> {
    Some(match text {
        "noStrike" => Strike::None,
        "sngStrike" => Strike::Single,
        "dblStrike" => Strike::Double,
        _ => return None,
    })
}

fn caps(text: &str) -> Option<Caps> {
    Some(match text {
        "none" => Caps::None,
        "small" => Caps::Small,
        "all" => Caps::All,
        _ => return None,
    })
}

fn align(text: &str) -> Option<Align> {
    Some(match text {
        "l" => Align::Left,
        "ctr" => Align::Center,
        "r" => Align::Right,
        "just" | "justLow" => Align::Justify,
        "dist" | "thaiDist" => Align::Distributed,
        _ => return None,
    })
}

pub(super) struct Reader<'a, 'c> {
    pub(super) source: TextSource<'a>,
    pub(super) context: &'c TextContext<'c>,
}

/// The text of a body, with every property worked out.
pub fn read_text(source: &TextSource<'_>, context: &TextContext<'_>) -> Result<Text, DrawingError> {
    let reader = Reader {
        source: *source,
        context,
    };
    let mut text = Text {
        body: BodyProperties::read(source)?,
        paragraphs: Vec::new(),
        looks: Vec::new(),
        bullets: Vec::new(),
        problems: Vec::new(),
    };
    for node in xml::elements(source.doc, source.body) {
        if xml::local(source.doc, node) == "p" {
            reader.paragraph(node, &mut text)?;
        }
    }
    // Warped text is drawn from its letters alone.
    let equations = text.looks.iter().flatten().any(|l| l.equation.is_some());
    if text.body.warp.is_some() && equations {
        text.problems
            .push("equations in WordArt: not drawn".to_owned());
    }
    Ok(text)
}

impl<'a> Reader<'a, '_> {
    fn paragraph(&self, node: NodeId, text: &mut Text) -> Result<(), DrawingError> {
        let doc = self.source.doc;
        let own = xml::child(doc, node, "pPr");
        let level = match own {
            Some(pr) => {
                xml::optional(doc, pr, "lvl", |t| t.parse::<u8>().ok().filter(|&l| l <= 8))?
            }
            None => None,
        }
        .unwrap_or(0);
        let chain = Chain::of(&self.source, own, level);
        let mut runs = Vec::new();
        let mut looks = Vec::new();
        for child in alternate_children(doc, node, &[]) {
            if kernkraft_math::is_math(doc, child) {
                self.equation(child, &chain, &mut runs, &mut looks, &mut text.problems)?;
                continue;
            }
            if !xml::in_drawing(doc, child) {
                continue;
            }
            let properties = xml::child(doc, child, "rPr").map(|n| (doc, n));
            let run = RunChain::of(properties, &chain);
            match xml::local(doc, child) {
                "r" => {
                    let written = self.written(child);
                    self.run(&run, child, &written, None, &mut runs, &mut looks)?;
                }
                "fld" => {
                    let kind = xml::attr(doc, child, "type").unwrap_or_default();
                    let written =
                        (self.context.fields)(kind).unwrap_or_else(|| self.written(child));
                    self.run(&run, child, &written, Some(kind), &mut runs, &mut looks)?;
                }
                "br" => self.run(&run, child, BREAK, None, &mut runs, &mut looks)?,
                _ => {}
            }
        }
        if runs.is_empty() {
            let end = xml::child(doc, node, "endParaRPr").map(|n| (doc, n));
            let run = RunChain::of(end, &chain);
            self.run(&run, node, "", None, &mut runs, &mut looks)?;
            if let Some(look) = looks.first_mut() {
                look.node = None;
            }
        }
        let (mut style, bullet) = self.style(&chain, level)?;
        if let Some(align) = equation::alone(&runs, &looks) {
            style.align = align;
        }
        text.paragraphs.push(Paragraph { runs, style });
        text.looks.push(looks);
        text.bullets.push(bullet);
        Ok(())
    }

    fn written(&self, run: NodeId) -> String {
        xml::child(self.source.doc, run, "t")
            .map(|t| self.source.doc.text(t))
            .unwrap_or_default()
    }

    fn run(
        &self,
        chain: &RunChain<'a>,
        node: NodeId,
        written: &str,
        field: Option<&str>,
        runs: &mut Vec<Run>,
        looks: &mut Vec<Look>,
    ) -> Result<(), DrawingError> {
        let none = |_: &StyleText| None;
        let size = self.size(chain)?;
        let language = self.language(chain)?;
        let kern = chain
            .attribute("kern", hundredths, none)?
            .unwrap_or(DEFAULT_KERN);
        let bold = self.boolean(chain, "b")?;
        let italic = self.boolean(chain, "i")?;
        let spacing = chain
            .attribute("spc", hundredths, none)?
            .unwrap_or_default();
        let baseline = self.baseline(chain)?;
        let link = self.link(chain)?;
        let look = self.look(chain, node, field, link)?;
        let theme = &self.context.theme.fonts;
        let tag = language.as_deref().and_then(script);
        let face = |element: &str,
                    otherwise: &str,
                    styled: bool|
         -> Result<Option<String>, DrawingError> {
            let written = chain
                .typeface(element, styled)?
                .unwrap_or_else(|| otherwise.to_owned());
            Ok(theme.resolve(&written, tag).map(str::to_owned))
        };
        let latin = face("latin", "+mn-lt", true)?.unwrap_or_default();
        for (kind, stretch) in stretches(written) {
            let family = match kind {
                Kind::Latin => None,
                Kind::EastAsian => face("ea", "+mn-ea", false)?,
                Kind::Complex => face("cs", "+mn-cs", false)?,
                Kind::Symbol => face("sym", "", false)?,
            };
            runs.push(Run {
                text: stretch.to_owned(),
                font: FontSpec {
                    family: family.unwrap_or_else(|| latin.clone()),
                    bold,
                    italic,
                },
                size,
                spacing,
                baseline,
                caps: chain.attribute("cap", caps, |_| None)?.unwrap_or_default(),
                language: language.clone(),
                kern: size >= kern,
                inline: None,
            });
            looks.push(look.clone());
        }
        Ok(())
    }

    /// `baseline` as a percentage of the run's size.
    pub(super) fn baseline(&self, chain: &RunChain<'a>) -> Result<f64, DrawingError> {
        Ok(chain
            .attribute("baseline", xml::percent, |_| None)?
            .map_or(0.0, |v| v * 100.0))
    }

    pub(super) fn size(&self, chain: &RunChain<'a>) -> Result<f64, DrawingError> {
        Ok(chain
            .attribute("sz", hundredths, |_| None)?
            .unwrap_or(DEFAULT_SIZE))
    }

    pub(super) fn language(&self, chain: &RunChain<'a>) -> Result<Option<String>, DrawingError> {
        chain.attribute("lang", |t| Some(t.to_owned()), |_| None)
    }

    /// The attribute `b` or `i`.
    pub(super) fn boolean(
        &self,
        chain: &RunChain<'a>,
        name: &'static str,
    ) -> Result<bool, DrawingError> {
        let styled = |s: &StyleText| if name == "b" { s.bold } else { s.italic };
        Ok(chain
            .attribute(name, xml::boolean, styled)?
            .unwrap_or_default())
    }

    /// The family the run's Latin letters are set in.
    pub(super) fn latin(
        &self,
        chain: &RunChain<'a>,
        language: Option<&str>,
    ) -> Result<String, DrawingError> {
        let written = chain
            .typeface("latin", true)?
            .unwrap_or_else(|| "+mn-lt".to_owned());
        let tag = language.and_then(script);
        Ok(self
            .context
            .theme
            .fonts
            .resolve(&written, tag)
            .map(str::to_owned)
            .unwrap_or_default())
    }

    /// A run's own link: it is not inherited.
    fn link(&self, chain: &RunChain<'a>) -> Result<Option<Link>, DrawingError> {
        let Some((doc, node)) = chain.child("hlinkClick") else {
            return Ok(None);
        };
        let relationship = RELATIONSHIPS
            .iter()
            .find_map(|ns| doc.attr(node, Some(ns), "id"))
            .unwrap_or_default();
        Ok(Some(Link {
            relationship: relationship.to_owned(),
            action: xml::attr(doc, node, "action").map(str::to_owned),
            tooltip: xml::attr(doc, node, "tooltip").map(str::to_owned),
        }))
    }

    pub(super) fn look(
        &self,
        chain: &RunChain<'a>,
        node: NodeId,
        field: Option<&str>,
        link: Option<Link>,
    ) -> Result<Look, DrawingError> {
        let mut fill = match chain.fill()? {
            Some(fill) => fill,
            None => Fill::Solid(Colour::themed("tx1")?),
        };
        let mut underline = chain.attribute("u", underline, |_| None)?;
        // PowerPoint shows a link in the theme's link colour and underlined.
        if link.is_some() {
            fill = Fill::Solid(Colour::themed("hlink")?);
            underline = underline.or(Some((Underline::Single, UnderlinePattern::Solid)));
        }
        let (underline, underline_pattern) = underline.unwrap_or_default();
        let effects = match chain.holder("effectLst") {
            Some((doc, properties)) => read_effects(doc, properties)?.unwrap_or_default(),
            None => Vec::new(),
        };
        Ok(Look {
            node: Some(node),
            fill,
            line: match chain.child("ln") {
                Some((doc, ln)) => Some(Line::read(doc, ln)?),
                None => None,
            },
            underline,
            underline_pattern,
            underline_fill: match chain.child("uFill") {
                Some((doc, fill)) => Fill::inside(doc, fill)?,
                None => None,
            },
            effects,
            strike: chain
                .attribute("strike", strike, |_| None)?
                .unwrap_or_default(),
            highlight: match chain.child("highlight") {
                Some((doc, h)) => Colour::inside(doc, h)?,
                None => None,
            },
            link,
            field: field.map(str::to_owned),
            equation: None,
        })
    }

    fn style(
        &self,
        chain: &Chain<'a>,
        level: u8,
    ) -> Result<(ParagraphStyle, BulletLook), DrawingError> {
        let plain = ParagraphStyle::default();
        let length = |name, otherwise| -> Result<f64, DrawingError> {
            Ok(chain.attribute(name, xml::points)?.unwrap_or(otherwise))
        };
        let margin = |name, least: f64| -> Result<f64, DrawingError> {
            let within =
                |t: &str| xml::points(t).filter(|points| (least..=MOST_MARGIN).contains(points));
            Ok(chain.attribute(name, within)?.unwrap_or(0.0))
        };
        let spacing = |name: &str, otherwise: Spacing| -> Result<Spacing, DrawingError> {
            let Some((doc, node)) = chain.child(&[name]) else {
                return Ok(otherwise);
            };
            if let Some(pct) = xml::child(doc, node, "spcPct") {
                return Ok(Spacing::Percent(
                    xml::needed(doc, pct, "val", xml::percent)? * 100.0,
                ));
            }
            let points = xml::required_child(doc, node, "spcPts")?;
            Ok(Spacing::Points(xml::needed(
                doc, points, "val", hundredths,
            )?))
        };
        let (bullet, look) = self.bullet(chain)?;
        let style = ParagraphStyle {
            align: chain.attribute("algn", align)?.unwrap_or_default(),
            rtl: chain.attribute("rtl", xml::boolean)?.unwrap_or_default(),
            before: spacing("spcBef", plain.before)?,
            after: spacing("spcAft", plain.after)?,
            line: spacing("lnSpc", plain.line)?,
            margin_left: margin("marL", 0.0)?,
            indent: margin("indent", -MOST_MARGIN)?,
            margin_right: margin("marR", 0.0)?,
            latin_break: chain
                .attribute("latinLnBrk", xml::boolean)?
                .unwrap_or_default(),
            hanging_punctuation: chain
                .attribute("hangingPunct", xml::boolean)?
                .unwrap_or_default(),
            tabs: self.tabs(chain)?,
            default_tab: length("defTabSz", plain.default_tab)?,
            bullet,
            level,
        };
        Ok((style, look))
    }

    fn tabs(&self, chain: &Chain<'a>) -> Result<Vec<Tab>, DrawingError> {
        let Some((doc, list)) = chain.child(&["tabLst"]) else {
            return Ok(Vec::new());
        };
        xml::elements(doc, list)
            .map(|tab| {
                Ok(Tab {
                    position: xml::needed(doc, tab, "pos", xml::points)?,
                    align: xml::optional(doc, tab, "algn", |t| {
                        Some(match t {
                            "l" => TabAlign::Left,
                            "ctr" => TabAlign::Center,
                            "r" => TabAlign::Right,
                            "dec" => TabAlign::Decimal,
                            _ => return None,
                        })
                    })?
                    .unwrap_or(TabAlign::Left),
                })
            })
            .collect()
    }

    fn bullet(&self, chain: &Chain<'a>) -> Result<(Option<Bullet>, BulletLook), DrawingError> {
        let mut look = BulletLook {
            colour: None,
            picture: None,
        };
        let Some((doc, node)) = chain.child(&["buNone", "buAutoNum", "buChar", "buBlip"]) else {
            return Ok((None, look));
        };
        let kind = match xml::local(doc, node) {
            // It is repeated on every paragraph, so its length is held.
            "buChar" => BulletKind::Character(
                xml::required(doc, node, "char")?
                    .chars()
                    .take(MOST_BULLET)
                    .collect(),
            ),
            "buAutoNum" => BulletKind::Number {
                scheme: xml::needed(doc, node, "type", NumberScheme::from_name)?,
                start_at: xml::optional(doc, node, "startAt", |t| {
                    t.parse().ok().filter(|n| START_AT.contains(n))
                })?
                .unwrap_or(1),
            },
            "buBlip" => {
                let blip = xml::required_child(doc, node, "blip")?;
                let id = RELATIONSHIPS
                    .iter()
                    .find_map(|ns| doc.attr(blip, Some(ns), "embed"))
                    .ok_or_else(|| xml::missing(doc, blip, "embed"))?;
                let picture = (self.context.pictures)(id)
                    .ok_or_else(|| DrawingError::MissingPicture(id.to_owned()))?;
                look.picture = Some(id.to_owned());
                BulletKind::Picture {
                    aspect: picture.width / picture.height,
                }
            }
            _ => return Ok((None, look)),
        };
        let font = match chain.child(&["buFontTx", "buFont"]) {
            Some((doc, font)) if xml::local(doc, font) == "buFont" => {
                let written = xml::required(doc, font, "typeface")?;
                self.context
                    .theme
                    .fonts
                    .resolve(written, None)
                    .map(|family| FontSpec {
                        family: family.to_owned(),
                        bold: false,
                        italic: false,
                    })
            }
            _ => None,
        };
        let size = match chain.child(&["buSzTx", "buSzPct", "buSzPts"]) {
            Some((doc, s)) if xml::local(doc, s) == "buSzPct" => {
                BulletSize::Percent(xml::needed(doc, s, "val", xml::percent)? * 100.0)
            }
            Some((doc, s)) if xml::local(doc, s) == "buSzPts" => {
                BulletSize::Points(xml::needed(doc, s, "val", hundredths)?)
            }
            _ => BulletSize::Text,
        };
        if let Some((doc, colour)) = chain.child(&["buClrTx", "buClr"]) {
            if xml::local(doc, colour) == "buClr" {
                look.colour = Colour::inside(doc, colour)?;
            }
        }
        Ok((Some(Bullet { kind, font, size }), look))
    }
}
