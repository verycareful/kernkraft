// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! A drawing's shapes as PresentationML (ECMA-376 Part 1, 19.3).

use std::collections::{BTreeMap, BTreeSet};

use kernkraft_opc::Limits;

use crate::document::Document;
use crate::drawing::{flag, Box4, Properties, Shape};
use crate::links::Interaction;
use crate::metro;
use crate::record::Record;
use crate::style::{ParagraphStyle, TextStyle};
use crate::text::{text_type, TextBody};
use crate::write::geometry::{self, PICTURE_FRAME, TEXT_BOX};
use crate::write::links::Links;
use crate::write::look::{self, prop};
use crate::write::pictures::{self, Picture};
use crate::write::placeholder::{self, PlaceholderKind};
use crate::write::table;
use crate::write::text::list_levels;
use crate::write::text::{paragraphs, Fields, TextLinkElement, Writing};
use crate::write::xml::{emu, escape};
use crate::write::PlaceUsed;
use crate::PptError;

/// Property ids of a shape (MS-ODRAW section 2.3).
const ROTATION: u16 = 0x0004;
pub(super) const TEXT_LEFT: u16 = 0x0081;
pub(super) const TEXT_TOP: u16 = 0x0082;
pub(super) const TEXT_RIGHT: u16 = 0x0083;
pub(super) const TEXT_BOTTOM: u16 = 0x0084;
const WRAP: u16 = 0x0085;
const ANCHOR: u16 = 0x0087;
const TEXT_FLOW: u16 = 0x0088;
const TEXT_FLAGS: u16 = 0x00BF;
const FIT_SHAPE_TO_TEXT: u32 = 0x02;
const CROP_TOP: u16 = 0x0100;
const CROP_BOTTOM: u16 = 0x0101;
const CROP_LEFT: u16 = 0x0102;
const CROP_RIGHT: u16 = 0x0103;
const PICTURE: u16 = 0x0104;
const PICTURE_TRANSPARENT: u16 = 0x0107;
const PICTURE_CONTRAST: u16 = 0x0108;
const PICTURE_BRIGHTNESS: u16 = 0x0109;
const WORDART_TEXT: u16 = 0x00C0;
const MASTER_SHAPE: u16 = 0x0301;
const NAME: u16 = 0x0380;
const DESCRIPTION: u16 = 0x0381;
const SHAPE_FLAGS: u16 = 0x03BF;
const HIDDEN: u32 = 0x02;

/// The character that ends a paragraph.
const PARAGRAPH_BREAK: u16 = 0x000D;

/// 16.16 fixed point.
const FIXED_ONE: i64 = 0x1_0000;

/// Where a relationship leads.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Aim {
    /// A part of the package, by name.
    Part(String),
    /// An address outside it.
    Outside(String),
}

/// The relationships of a part being written, `rId1` first.
#[derive(Default)]
pub(crate) struct Relations(pub Vec<(&'static str, Aim)>);

impl Relations {
    /// The id of the relationship of `kind` to the part `target`.
    pub fn add(&mut self, kind: &'static str, target: &str) -> String {
        self.found(kind, Aim::Part(target.to_owned()))
    }

    /// The id of the relationship to an address outside the package.
    pub fn add_outside(&mut self, address: &str) -> String {
        self.found("hyperlink", Aim::Outside(address.to_owned()))
    }

    fn found(&mut self, kind: &'static str, aim: Aim) -> String {
        let at = self
            .0
            .iter()
            .position(|(k, a)| *k == kind && *a == aim)
            .unwrap_or_else(|| {
                self.0.push((kind, aim));
                self.0.len() - 1
            });
        format!("rId{}", at + 1)
    }
}

/// The pictures of the blip store, read once each and named as parts.
pub(crate) struct Gallery<'a> {
    entries: &'a [Record<'a>],
    stream: &'a [u8],
    read: BTreeMap<usize, Option<String>>,
    pub parts: Vec<(String, Picture)>,
}

impl<'a> Gallery<'a> {
    pub fn new(entries: &'a [Record<'a>], stream: &'a [u8]) -> Gallery<'a> {
        Gallery {
            entries,
            stream,
            read: BTreeMap::new(),
            parts: Vec::new(),
        }
    }

    /// The part of picture `number`, counted from one.
    fn part(&mut self, number: u32) -> Result<Option<String>, PptError> {
        let Some(at) = usize::try_from(number).ok().and_then(|n| n.checked_sub(1)) else {
            return Ok(None);
        };
        if let Some(found) = self.read.get(&at) {
            return Ok(found.clone());
        }
        let found = match self.entries.get(at) {
            Some(entry) => pictures::picture(entry, self.stream)?,
            None => None,
        };
        let name = found.map(|picture| {
            let name = format!(
                "/ppt/media/image{}.{}",
                self.parts.len() + 1,
                picture.extension
            );
            self.parts.push((name.clone(), picture));
            name
        });
        self.read.insert(at, name.clone());
        Ok(name)
    }
}

/// Where the shapes being written stand.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Role {
    Master,
    /// A layout made of a title master.
    Layout,
    Slide,
    NotesMaster,
    Notes,
}

impl Role {
    /// Whether the page is one that others take their look from.
    pub fn is_master(self) -> bool {
        matches!(self, Role::Master | Role::NotesMaster)
    }

    fn is_notes(self) -> bool {
        matches!(self, Role::NotesMaster | Role::Notes)
    }
}

pub(crate) struct Writer<'a, 'g, 'p> {
    pub document: &'a Document<'a>,
    pub role: Role,
    /// The master's styles by text type, each level complete.
    pub styles: &'a [TextStyle; text_type::COUNT],
    /// The presentation's default text, which "other" text outside
    /// placeholders takes.
    pub loose: &'a TextStyle,
    /// The master's shapes by id, which a shape may take its look from.
    pub masters: &'a BTreeMap<u32, Properties>,
    /// The text of the slide's placeholders in the slide list.
    pub outline: &'a [Vec<Record<'a>>],
    pub outline_numbering: &'a BTreeMap<usize, Vec<ParagraphStyle>>,
    pub fields: Fields,
    pub gallery: &'g mut Gallery<'p>,
    pub links: &'g mut Links<'p>,
    pub limits: &'p Limits,
    pub relations: Relations,
    pub lost: Vec<String>,
    /// The next index a body placeholder of this page takes.
    pub next_index: u32,
    /// The placeholders written.
    pub used: Vec<PlaceUsed>,
    /// The ids the page's shapes have taken.
    pub ids: BTreeSet<u32>,
    /// Each shape's id in the page by its id in the file.
    pub renamed: BTreeMap<u32, u32>,
    /// The paragraph lengths of each shape's text, breaks included.
    pub paragraphs: BTreeMap<u32, Vec<u32>>,
}

/// The placing of a shape in EMU: offset, extent, rotation and mirroring.
struct Transform {
    off: (i64, i64),
    ext: (i64, i64),
    rotation: i64,
    flip: (bool, bool),
}

impl Transform {
    fn attributes(&self) -> String {
        let mut out = String::new();
        if self.rotation != 0 {
            out += &format!(" rot=\"{}\"", self.rotation);
        }
        if self.flip.0 {
            out += " flipH=\"1\"";
        }
        if self.flip.1 {
            out += " flipV=\"1\"";
        }
        out
    }

    fn element(&self, inner: &str) -> String {
        format!(
            "<a:xfrm{}><a:off x=\"{}\" y=\"{}\"/><a:ext cx=\"{}\" cy=\"{}\"/>{inner}</a:xfrm>",
            self.attributes(),
            self.off.0,
            self.off.1,
            self.ext.0,
            self.ext.1
        )
    }
}

/// The offset and extent of a shape in EMU.
pub(super) fn placed(shape: &Shape, at: Box4) -> ((i64, i64), (i64, i64)) {
    let transform = transform(shape, at);
    (transform.off, transform.ext)
}

/// The rotation in degrees, in [0, 360).
fn degrees(p: &Properties) -> f64 {
    let fixed = p.signed(ROTATION).unwrap_or(0);
    (f64::from(fixed) / FIXED_ONE as f64).rem_euclid(360.0)
}

fn transform(shape: &Shape, at: Box4) -> Transform {
    let [left, top, right, bottom] = at;
    let mut x = emu(left);
    let mut y = emu(top);
    let mut width = (emu(right) - x).max(0);
    let mut height = (emu(bottom) - y).max(0);
    let turn = degrees(&shape.properties);
    // A shape turned nearer a quarter turn than a half keeps the box of its
    // turned self: its own is that box turned back.
    if (45.0..135.0).contains(&turn) || (225.0..315.0).contains(&turn) {
        let shift = (width - height) / 2;
        x += shift;
        y -= shift;
        std::mem::swap(&mut width, &mut height);
    }
    // A shape mirrored one way is turned the other way round in the deck.
    let mirrored = shape.is(flag::FLIP_H) != shape.is(flag::FLIP_V);
    let drawn = if mirrored {
        (360.0 - turn).rem_euclid(360.0)
    } else {
        turn
    };
    Transform {
        off: (x, y),
        ext: (width, height),
        rotation: (drawn * 60_000.0).round() as i64,
        flip: (
            shape.is(flag::FLIP_H),
            shape.is(flag::FLIP_V) != geometry::upside_down(shape.kind),
        ),
    }
}

/// A UTF-16 string property without its closing null.
fn string(p: &Properties, id: u16) -> Option<String> {
    let units: Vec<u16> = p
        .data(id)?
        .as_chunks::<2>()
        .0
        .iter()
        .map(|c| u16::from_le_bytes(*c))
        .take_while(|&u| u != 0)
        .collect();
    Some(String::from_utf16_lossy(&units))
}

/// A WordArt string: UTF-16, closed by a zero unit ([MS-ODRAW] 2.3.22.1).
fn wordart(data: &[u8]) -> TextBody {
    TextBody {
        kind: text_type::OTHER,
        chars: data
            .as_chunks::<2>()
            .0
            .iter()
            .map(|&pair| u16::from_le_bytes(pair))
            .take_while(|&unit| unit != 0)
            .collect(),
        ..TextBody::default()
    }
}

fn default_name(shape: &Shape) -> String {
    let base = if table::is_table(shape) {
        "Table"
    } else if shape.is(flag::GROUP) {
        "Group"
    } else {
        match shape.kind {
            PICTURE_FRAME => "Picture",
            TEXT_BOX => "TextBox",
            3 => "Oval",
            20 => "Line",
            _ => "Rectangle",
        }
    };
    // PowerPoint numbers a shape from its id within its drawing.
    format!("{base} {}", (shape.id & 0x3FF).saturating_sub(1))
}

/// `p:cNvPr` of a shape, holding `children`.
fn properties_of(shape: &Shape, id: u32, children: &str) -> String {
    let p = &shape.properties;
    let name = string(p, NAME).unwrap_or_else(|| default_name(shape));
    let description = string(p, DESCRIPTION)
        .map(|d| format!(" descr=\"{}\"", escape(&d)))
        .unwrap_or_default();
    let hidden = if p.flag(SHAPE_FLAGS, HIDDEN) == Some(true) {
        " hidden=\"1\""
    } else {
        ""
    };
    let open = format!(
        "<p:cNvPr id=\"{id}\" name=\"{}\"{description}{hidden}",
        escape(&name)
    );
    if children.is_empty() {
        format!("{open}/>")
    } else {
        format!("{open}>{children}</p:cNvPr>")
    }
}

impl<'a> Writer<'a, '_, '_> {
    /// `p:cNvPr` of a shape, which keeps its drawing's id where it is free
    /// on the page; 1 is the tree's own.
    pub(super) fn identity(&mut self, shape: &Shape) -> String {
        let id = Some(shape.id)
            .filter(|&id| id > 1 && !self.ids.contains(&id))
            .unwrap_or_else(|| {
                let next = self
                    .ids
                    .iter()
                    .next_back()
                    .map_or(Some(2), |l| l.checked_add(1));
                // With the last number taken, the lowest free one.
                next.or_else(|| (2..u32::MAX).find(|id| !self.ids.contains(id)))
                    .unwrap_or(u32::MAX)
            });
        self.ids.insert(id);
        self.renamed.insert(shape.id, id);
        let mut links = String::new();
        for (tag, interaction) in [
            ("a:hlinkClick", &shape.click),
            ("a:hlinkHover", &shape.hover),
        ] {
            if let Some(interaction) = interaction {
                links += &self.link(tag, interaction);
            }
        }
        properties_of(shape, id, &links)
    }

    fn link(&mut self, tag: &str, interaction: &Interaction) -> String {
        match self.links.element(tag, interaction, &mut self.relations) {
            Ok(element) => element,
            Err(what) => {
                self.lost.push(what.to_owned());
                String::new()
            }
        }
    }

    /// The shapes of a tree, from the back.
    pub fn tree(&mut self, shapes: &[Shape<'a>]) -> Result<String, PptError> {
        let mut out = String::new();
        for shape in shapes {
            out += &self.shape(shape, false)?;
        }
        Ok(out)
    }

    fn shape(&mut self, shape: &Shape<'a>, grouped: bool) -> Result<String, PptError> {
        let place = if grouped {
            shape.child_anchor
        } else {
            shape.anchor
        };
        if table::is_table(shape) {
            if let Some(frame) = self.table(shape, place)? {
                return Ok(frame);
            }
        }
        if shape.is(flag::GROUP) {
            return self.group(shape, place);
        }
        let held = shape.placeholder.and_then(|p| {
            if self.role.is_notes() {
                placeholder::notes_kind(p.kind)
            } else {
                placeholder::kind(p.kind)
            }
        });
        let properties = self.complete(shape, held.is_some());
        let placed = place.map(|at| transform(shape, at));
        let body = self.body(shape)?;
        let has_text = body.as_ref().is_some_and(|b| !b.chars.is_empty());
        if properties.get(PICTURE).is_some() && !has_text {
            return self.picture(shape, held, &properties, placed);
        }
        if geometry::is_line(shape.kind) && !has_text && held.is_none() {
            return Ok(self.connector(shape, &properties, placed));
        }
        self.sp(shape, held, &properties, placed, body)
    }

    fn group(&mut self, shape: &Shape<'a>, place: Option<Box4>) -> Result<String, PptError> {
        let mut children = String::new();
        for child in &shape.children {
            children += &self.shape(child, true)?;
        }
        let coordinates = shape.coordinates.unwrap_or_default();
        let inner = {
            let [l, t, r, b] = coordinates;
            format!(
                "<a:chOff x=\"{}\" y=\"{}\"/><a:chExt cx=\"{}\" cy=\"{}\"/>",
                emu(l),
                emu(t),
                (emu(r) - emu(l)).max(0),
                (emu(b) - emu(t)).max(0)
            )
        };
        let placed = transform(shape, place.unwrap_or(coordinates)).element(&inner);
        Ok(format!(
            "<p:grpSp><p:nvGrpSpPr>{}<p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr><p:grpSpPr>{placed}</p:grpSpPr>{children}</p:grpSp>",
            self.identity(shape)
        ))
    }

    /// A shape's properties over those it takes them from. A placeholder
    /// takes its look from the placeholder under it in the deck, so only its
    /// own count.
    pub(super) fn complete(&self, shape: &Shape, held: bool) -> Properties {
        if held && !self.role.is_master() {
            return shape.properties.clone();
        }
        let mut under = self.document.shape_defaults.clone();
        if let Some(master) = shape
            .properties
            .get(MASTER_SHAPE)
            .and_then(|id| self.masters.get(&id))
        {
            under = master.over(&under);
        }
        shape.properties.over(&under)
    }

    /// The text of a shape, from its textbox or the slide list.
    pub(super) fn body(&mut self, shape: &Shape<'a>) -> Result<Option<TextBody>, PptError> {
        let Some(textbox) = shape.textbox else {
            return Ok(None);
        };
        let mut body = TextBody::read(textbox.children())?;
        let mut numbering = &shape.numbering;
        if let Some(index) = body.outline {
            let records = self
                .outline
                .get(index)
                .ok_or(PptError::Malformed("an outline reference has no text"))?;
            let ruler = body.ruler.take();
            body = TextBody::read(records.iter().map(|&r| Ok(r)))?;
            body.ruler = ruler.or(body.ruler);
            numbering = self.outline_numbering.get(&index).unwrap_or(numbering);
        }
        body.number(numbering);
        Ok(Some(body))
    }

    /// The picture a fill or a frame draws, as a relationship of the part.
    fn embed(&mut self, number: u32) -> Result<Option<String>, PptError> {
        let part = self.gallery.part(number)?;
        Ok(part.map(|part| self.relations.add("image", &part)))
    }

    /// The fill of a shape, embedding its picture where it has one.
    pub fn fill(&mut self, p: &Properties) -> Result<String, PptError> {
        let blip = match p.get(prop::FILL_BLIP) {
            Some(number) if matches!(p.get(prop::FILL_TYPE), Some(2 | 3)) => self.embed(number)?,
            _ => None,
        };
        // A picture that is missing, or in a form a deck cannot hold.
        if blip.is_none() && matches!(p.get(prop::FILL_TYPE), Some(2 | 3)) {
            self.lost
                .push("a picture fill, drawn in its foreground colour".to_owned());
        }
        if p.get(prop::FILL_TYPE) == Some(1) {
            self.lost
                .push("a pattern fill, drawn in its foreground colour".to_owned());
        }
        Ok(look::fill(p, &|_| blip.clone()))
    }

    fn picture(
        &mut self,
        shape: &Shape<'a>,
        held: Option<PlaceholderKind>,
        p: &Properties,
        placed: Option<Transform>,
    ) -> Result<String, PptError> {
        let number = p.get(PICTURE).unwrap_or(0);
        let Some(id) = self.embed(number)? else {
            self.lost
                .push("a picture in a form a deck cannot hold".to_owned());
            return self.sp(shape, held, p, placed, None);
        };
        // Cropping is a 16.16 fraction of the picture from each side.
        let crop = |id: u16| i64::from(p.signed(id).unwrap_or(0)) * 100_000 / FIXED_ONE;
        let edges = [
            ("l", crop(CROP_LEFT)),
            ("t", crop(CROP_TOP)),
            ("r", crop(CROP_RIGHT)),
            ("b", crop(CROP_BOTTOM)),
        ];
        let cropped: String = edges
            .iter()
            .filter(|(_, v)| *v != 0)
            .map(|(n, v)| format!(" {n}=\"{v}\""))
            .collect();
        let source = if cropped.is_empty() {
            String::new()
        } else {
            format!("<a:srcRect{cropped}/>")
        };
        if [PICTURE_TRANSPARENT, PICTURE_CONTRAST, PICTURE_BRIGHTNESS]
            .iter()
            .any(|&i| p.get(i).is_some())
        {
            self.lost
                .push("a picture's colour changes, shown as it is".to_owned());
        }
        let geometry = self.geometry(shape.kind, p, &placed);
        let fill = self.fill(&without_default_fill(shape, p))?;
        let line = look::line(&without_default_line(shape, p), false);
        let xfrm = placed.map(|t| t.element("")).unwrap_or_default();
        let ph = held.map_or_else(String::new, |held| self.place(held, text_type::OTHER));
        Ok(format!(
            "<p:pic><p:nvPicPr>{}<p:cNvPicPr><a:picLocks noChangeAspect=\"1\"/></p:cNvPicPr><p:nvPr>{ph}</p:nvPr></p:nvPicPr>\
             <p:blipFill><a:blip r:embed=\"{id}\"/>{source}<a:stretch><a:fillRect/></a:stretch></p:blipFill>\
             <p:spPr>{xfrm}{geometry}{fill}{line}{}</p:spPr></p:pic>",
            self.identity(shape),
            look::shadow(p)
        ))
    }

    fn geometry(&mut self, kind: u16, p: &Properties, placed: &Option<Transform>) -> String {
        let kind = if kind == PICTURE_FRAME { 1 } else { kind };
        let (width, height) = placed
            .as_ref()
            .map_or((1, 1), |t| (t.ext.0.max(1), t.ext.1.max(1)));
        geometry::geometry(kind, p, width as f64, height as f64, &mut self.lost)
    }

    fn connector(
        &mut self,
        shape: &Shape<'a>,
        p: &Properties,
        placed: Option<Transform>,
    ) -> String {
        let geometry = self.geometry(shape.kind, p, &placed);
        let xfrm = placed.map(|t| t.element("")).unwrap_or_default();
        let identity = self.identity(shape);
        format!(
            "<p:cxnSp><p:nvCxnSpPr>{}<p:cNvCxnSpPr/><p:nvPr/></p:nvCxnSpPr><p:spPr>{xfrm}{geometry}{}{}</p:spPr></p:cxnSp>",
            identity,
            look::line(p, true),
            look::shadow(p)
        )
    }

    fn sp(
        &mut self,
        shape: &Shape<'a>,
        held: Option<PlaceholderKind>,
        p: &Properties,
        placed: Option<Transform>,
        body: Option<TextBody>,
    ) -> Result<String, PptError> {
        // WordArt's words are a property of the shape, not its text.
        let body = match p.data(WORDART_TEXT) {
            Some(data) => {
                self.lost.push("WordArt, kept as plain text".to_owned());
                body.filter(|b| !b.chars.is_empty())
                    .or_else(|| Some(wordart(data)))
            }
            None => body,
        };
        let own = held.is_some() && !self.role.is_master();
        let shows = |id: u16| !own || p.get(id).is_some();
        let geometry = if own && shape.kind == 1 && p.data(0x0145).is_none() {
            String::new()
        } else {
            self.geometry(shape.kind, p, &placed)
        };
        // A picture shape with words keeps both: the picture fills it.
        let picture = match p.get(PICTURE) {
            Some(number) => self.embed(number)?,
            None => None,
        };
        let fill = if let Some(id) = picture {
            format!("<a:blipFill><a:blip r:embed=\"{id}\"/><a:stretch><a:fillRect/></a:stretch></a:blipFill>")
        } else if shows(prop::FILL_FLAGS) || shows(prop::FILL_COLOUR) {
            self.fill(p)?
        } else {
            String::new()
        };
        let line = if shows(prop::LINE_FLAGS) || shows(prop::LINE_COLOUR) {
            look::line(p, geometry::is_line(shape.kind))
        } else {
            String::new()
        };
        let xfrm = placed.map(|t| t.element("")).unwrap_or_default();
        let (nv, ph) = match held {
            Some(held) => {
                let text = body.as_ref().map_or(text_type::OTHER, |b| b.kind);
                let ph = self.place(held, text);
                (
                    "<p:cNvSpPr><a:spLocks noGrp=\"1\"/></p:cNvSpPr>".to_owned(),
                    ph,
                )
            }
            None => {
                let text_box = if shape.kind == TEXT_BOX {
                    " txBox=\"1\""
                } else {
                    ""
                };
                (format!("<p:cNvSpPr{text_box}/>"), String::new())
            }
        };
        let lengths: Option<Vec<u32>> = body.as_ref().map(|body| {
            body.chars
                .split(|&c| c == PARAGRAPH_BREAK)
                .map(|p| u32::try_from(p.len() + 1).unwrap_or(u32::MAX))
                .collect()
        });
        let body = body.map(|body| self.with_copy(shape, body));
        let text = self.text_body(p, held, body)?;
        let identity = self.identity(shape);
        if let (Some(lengths), Some(&id)) = (lengths, self.renamed.get(&shape.id)) {
            self.paragraphs.insert(id, lengths);
        }
        Ok(format!(
            "<p:sp><p:nvSpPr>{identity}{nv}<p:nvPr>{ph}</p:nvPr></p:nvSpPr><p:spPr>{xfrm}{geometry}{fill}{line}{}</p:spPr>{text}</p:sp>",
            look::shadow(p)
        ))
    }

    /// `body` with what the shape's own newer copy adds to it.
    /// The `p:ph` of a shape that stands in a place, noted as used.
    fn place(&mut self, held: PlaceholderKind, text: u32) -> String {
        let index = match held.index {
            Some(index) => index,
            None if held.counted => {
                let index = self.next_index;
                self.next_index += 1;
                index
            }
            None => 0,
        };
        self.used.push(PlaceUsed {
            placement: held,
            index,
            text,
        });
        held.element(index)
    }

    fn with_copy(&mut self, shape: &Shape<'a>, mut body: TextBody) -> TextBody {
        if let Some(blob) = shape.properties.data(metro::METRO_BLOB) {
            match metro::read(blob, &body, self.limits) {
                Ok(kept) => body.copy = kept,
                Err(metro::Unreadable) => self.lost.push(
                    "the indents and letter spacing of a shape's newer copy, which cannot be read"
                        .to_owned(),
                ),
            }
        }
        body
    }

    /// The `p:txBody` of a shape, or nothing for one that holds no text and
    /// is no placeholder.
    fn text_body(
        &mut self,
        p: &Properties,
        held: Option<PlaceholderKind>,
        body: Option<TextBody>,
    ) -> Result<String, PptError> {
        let Some(body) = body else {
            return Ok(if held.is_some() {
                "<p:txBody><a:bodyPr/><a:lstStyle/><a:p/></p:txBody>".to_owned()
            } else {
                String::new()
            });
        };
        let (style, text) = self.text_content(held, body)?;
        let properties = body_properties(p, held.is_some() && !self.role.is_master());
        Ok(format!(
            "<p:txBody>{properties}<a:lstStyle>{style}</a:lstStyle>{text}</p:txBody>"
        ))
    }

    /// The list style and paragraphs of a text in its place.
    pub(super) fn text_content(
        &mut self,
        held: Option<PlaceholderKind>,
        body: TextBody,
    ) -> Result<(String, String), PptError> {
        let kind = usize::try_from(body.kind)
            .ok()
            .filter(|&k| k < text_type::COUNT)
            .ok_or(PptError::Malformed("a text is of no known type"))?;
        // What the place the text lands gives it: a placeholder's chain, or
        // the presentation's default text.
        // All of a notes page inherits the notes style.
        let notes = self.role.is_notes();
        let flatten = match held {
            _ if notes => body.kind != text_type::NOTES,
            Some(held) => !held.gives(body.kind),
            None => body.kind != text_type::OTHER,
        };
        let links: Vec<TextLinkElement> = body
            .links
            .iter()
            .map(|link| {
                let tag = if link.hover {
                    "a:hlinkMouseOver"
                } else {
                    "a:hlinkClick"
                };
                TextLinkElement {
                    begin: link.begin,
                    end: link.end,
                    hover: link.hover,
                    element: self.link(tag, &link.interaction),
                }
            })
            .collect();
        let writing = Writing {
            fonts: &self.document.fonts,
            links: &links,
            inherited: if !notes && held.is_none() && body.kind == text_type::OTHER {
                self.loose
            } else {
                &self.styles[kind]
            },
            flatten,
            fields: &self.fields,
        };
        let text = paragraphs(&body, &writing);
        // A layout's centred and smaller bodies differ from the master's
        // styles, so it says them.
        let style = match (self.role, held) {
            (Role::Layout, Some(_))
                if !matches!(
                    body.kind,
                    text_type::TITLE | text_type::BODY | text_type::OTHER
                ) =>
            {
                list_levels(&self.styles[kind], &self.document.fonts)
            }
            _ => String::new(),
        };
        Ok((style, text))
    }
}

/// Whether a picture frame's fill and line, which the drawing group defaults
/// would turn on, are its own.
fn own(shape: &Shape, p: &Properties, flags: u16, bit: u32) -> Properties {
    let mut out = p.clone();
    if shape.properties.flag(flags, bit) != Some(true) {
        out.set_off(flags, bit);
    }
    out
}

fn without_default_fill(shape: &Shape, p: &Properties) -> Properties {
    own(shape, p, prop::FILL_FLAGS, 0x10)
}

fn without_default_line(shape: &Shape, p: &Properties) -> Properties {
    own(shape, p, prop::LINE_FLAGS, 0x08)
}

/// Which way a text runs, where not across (`MSOTXFL`, MS-ODRAW section
/// 2.4.5).
pub(super) fn vertical(p: &Properties) -> Option<&'static str> {
    match p.get(TEXT_FLOW) {
        Some(1) => Some("eaVert"),
        Some(2) => Some("vert270"),
        Some(3) => Some("vert"),
        Some(5) => Some("wordArtVert"),
        _ => None,
    }
}

/// Where a text stands in its box and whether it is centred across
/// (`MSOANCHOR`, MS-ODRAW section 2.4.6): top, middle, bottom, then the same
/// centred.
pub(super) fn anchoring(p: &Properties) -> (&'static str, bool) {
    let anchor = p.get(ANCHOR).unwrap_or(0);
    let place = match anchor % 3 {
        1 => "ctr",
        2 => "b",
        _ => "t",
    };
    (place, (3..6).contains(&anchor))
}

/// `a:bodyPr`: all of a shape's text box settings, or for a placeholder that
/// takes them from the one under it only those it sets.
pub(crate) fn body_properties(p: &Properties, own_only: bool) -> String {
    let mut attributes = String::new();
    let shown = |id: u16| !own_only || p.get(id).is_some();
    if shown(WRAP) {
        let wrap = if p.get(WRAP) == Some(2) {
            "none"
        } else {
            "square"
        };
        attributes += &format!(" wrap=\"{wrap}\"");
    }
    // The insets' defaults (MS-ODRAW sections 2.3.21.2 to 2.3.21.5).
    for (name, id, default) in [
        ("lIns", TEXT_LEFT, 91_440),
        ("tIns", TEXT_TOP, 45_720),
        ("rIns", TEXT_RIGHT, 91_440),
        ("bIns", TEXT_BOTTOM, 45_720),
    ] {
        if shown(id) {
            attributes += &format!(" {name}=\"{}\"", p.signed(id).unwrap_or(default));
        }
    }
    if let Some(vertical) = vertical(p).filter(|_| shown(TEXT_FLOW)) {
        attributes += &format!(" vert=\"{vertical}\"");
    }
    if shown(ANCHOR) {
        let (place, centred) = anchoring(p);
        let centred = u8::from(centred);
        attributes += &format!(" anchor=\"{place}\" anchorCtr=\"{centred}\"");
    }
    let fit = if p.flag(TEXT_FLAGS, FIT_SHAPE_TO_TEXT) == Some(true) {
        "<a:spAutoFit/>"
    } else {
        ""
    };
    format!("<a:bodyPr{attributes}>{fit}</a:bodyPr>")
}
