// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! The controls of a slide (`p:controls`, ECMA-376 Part 1, 19.3.2): labels,
//! command buttons and text boxes that macros use are read from their stored
//! form, drawn from it and written back. Any other control keeps the picture
//! the file stores for it.

mod forms;

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::sync::Arc;

use kernkraft_opc::cfb::{self, CompoundFile};
use kernkraft_opc::{Limits, NodeId, Package, PartName, XmlDoc};

use crate::deck::{self, Part};
use crate::shapes::{self, Shape};
use crate::{xml, Bounds, Deck, PptxError, SlideId};

/// The content type of a control's stored form.
pub(crate) const BINARY_TYPE: &str = "application/vnd.ms-office.activeX";
/// The stream of a control's storage that holds its properties.
const CONTENTS: &str = "contents";
/// The only way of storing a control that is read: a compound file of its own.
const STORED: &str = "persistStorage";

/// The namespace of the part that names a control's class.
const ACTIVEX: &str = "http://schemas.microsoft.com/office/2006/activeX";

const LABEL_CLASS: &str = "{978C9E23-D4B0-11CE-BF2D-00AA003F40D0}";
const BUTTON_CLASS: &str = "{D7053240-CE69-11CD-A777-00DD01143C57}";
const TEXT_BOX_CLASS: &str = "{8BD21D10-EC42-11CE-9E0D-00AA006002F3}";

/// Bits of `VariousPropertyBits` (MS-OFORMS section 2.5.101), and what each
/// kind has where it stores none.
const OPAQUE: u32 = 1 << 3;
const WORD_WRAP: u32 = 1 << 23;
const MULTI_LINE: u32 = 1 << 31;
const LABEL_BITS: u32 = 0x0080_001B;
const BUTTON_BITS: u32 = 0x0000_001B;
const TEXT_BOX_BITS: u32 = 0x2C80_081B;

/// Colours a system names (`0x80000000` and up), as Windows sets them.
const SYSTEM: u32 = 0x8000_0000;
const WINDOW: u32 = SYSTEM | 5;
const WINDOW_TEXT: u32 = SYSTEM | 8;
const BUTTON_FACE: u32 = SYSTEM | 15;
const BUTTON_TEXT: u32 = SYSTEM | 18;
const SYSTEM_COLOURS: [(u32, [u8; 3]); 10] = [
    (5, [255, 255, 255]),
    (6, [100, 100, 100]),
    (8, [0, 0, 0]),
    (13, [0, 120, 215]),
    (14, [255, 255, 255]),
    (15, [240, 240, 240]),
    (16, [160, 160, 160]),
    (17, [109, 109, 109]),
    (18, [0, 0, 0]),
    (20, [255, 255, 255]),
];

/// The font a control without one has, its height in twips.
const FONT_NAME: &str = "MS Sans Serif";
const FONT_HEIGHT: u32 = 160;
const TWIPS_PER_POINT: f64 = 20.0;
const BOLD: u32 = 1;
const ITALIC: u32 = 2;
const UNDERLINE: u32 = 4;
const BOLD_WEIGHT: u32 = 700;

/// Which of the controls Kern works with this is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub enum ControlKind {
    Label,
    CommandButton,
    TextBox,
}

/// How a control's text stands across it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub enum ControlAlign {
    Left,
    Right,
    Centre,
}

#[derive(Debug, Clone, PartialEq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ControlFont {
    pub name: String,
    /// In points.
    pub size: f64,
    pub bold: bool,
    pub italic: bool,
    pub underline: bool,
}

/// A label, command button or text box as it is stored.
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SlideControl {
    /// The id of the shape that holds it.
    pub shape: u32,
    /// The name macros call it by.
    pub name: String,
    pub kind: ControlKind,
    /// What a label or a button says; empty for a text box.
    pub caption: String,
    /// What a text box holds; empty for the others.
    pub text: String,
    /// The colours as stored (`OLE_COLOR`: `0x00BBGGRR`, or a system's).
    pub fore_colour: u32,
    pub back_colour: u32,
    /// Whether the background is painted.
    pub opaque: bool,
    pub wraps: bool,
    pub multi_line: bool,
    /// Whether it holds a picture, which is drawn only by the picture the
    /// file stores for the control.
    #[serde(skip)]
    pub pictured: bool,
    /// The box on the slide, as an object's details give it.
    pub bounds: Option<Bounds>,
    pub align: ControlAlign,
    pub font: ControlFont,
}

/// What of a control a change sets; `None` leaves it.
#[derive(Debug, Clone, Default, PartialEq, serde::Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ControlChange {
    #[serde(default)]
    pub caption: Option<String>,
    #[serde(default)]
    pub text: Option<String>,
    #[serde(default)]
    pub fore_colour: Option<u32>,
    #[serde(default)]
    pub back_colour: Option<u32>,
}

/// The red, green and blue of a stored colour.
pub fn control_colour(stored: u32) -> [u8; 3] {
    if stored & SYSTEM != 0 {
        let index = stored & !SYSTEM;
        return SYSTEM_COLOURS
            .iter()
            .find(|(at, _)| *at == index)
            .map_or([0, 0, 0], |&(_, colour)| colour);
    }
    let [red, green, blue, _] = stored.to_le_bytes();
    [red, green, blue]
}

/// One control of a slide: its element and the parts that hold it.
#[derive(Debug, Clone)]
pub(crate) struct Placed {
    /// The picture that stands for it, which also says where it is.
    pub picture: Shape,
    pub name: String,
    /// The part naming the class, and its relationship to the stored form.
    pub part: PartName,
    pub relationship: String,
    /// `None` where it is not one Kern works with.
    pub control: Option<SlideControl>,
}

/// Where a slide's control parts are read from.
#[derive(Clone, Copy)]
pub(crate) struct Source<'a> {
    pub package: &'a Package,
    pub edited: &'a BTreeMap<PartName, Arc<Part>>,
    pub limits: &'a Limits,
}

impl Source<'_> {
    fn part(&self, name: &PartName) -> Result<Arc<Part>, PptxError> {
        match self.edited.get(name) {
            Some(part) => Ok(part.clone()),
            None => Ok(Arc::new(deck::load(self.package, name, self.limits)?)),
        }
    }

    /// The controls of `slide`, back to front. One that cannot be followed to
    /// its parts is left out.
    pub fn controls(&self, slide: &Part) -> Vec<Placed> {
        let Some(list) = list(&slide.doc) else {
            return Vec::new();
        };
        elements(&slide.doc, list)
            .into_iter()
            .filter_map(|node| self.placed(slide, node))
            .collect()
    }

    fn placed(&self, slide: &Part, node: NodeId) -> Option<Placed> {
        let doc = &slide.doc;
        let picture = shapes::read(doc, xml::child(doc, node, "pic")?)?;
        let name = xml::attr(doc, node, "name")
            .filter(|n| !n.is_empty())
            .unwrap_or(&picture.name)
            .to_owned();
        let part = slide.target(xml::related(doc, node, "id")?)?.clone();
        let held = self.part(&part).ok()?;
        let root = held.doc.root();
        let relationship = xml::related(&held.doc, root, "id")?.to_owned();
        let control = self.control(&held, &relationship, picture.id, &name);
        Some(Placed {
            picture,
            name,
            part,
            relationship,
            control,
        })
    }

    fn control(
        &self,
        held: &Part,
        relationship: &str,
        shape: u32,
        name: &str,
    ) -> Option<SlideControl> {
        let root = held.doc.root();
        let said = |local: &str| held.doc.attr(root, Some(ACTIVEX), local);
        if said("persistence")? != STORED {
            return None;
        }
        let class = said("classid")?.to_ascii_uppercase();
        let kind = match class.as_str() {
            LABEL_CLASS => ControlKind::Label,
            BUTTON_CLASS => ControlKind::CommandButton,
            TEXT_BOX_CLASS => ControlKind::TextBox,
            _ => return None,
        };
        let stored = self.package.part(held.target(relationship)?).ok()?;
        let file = CompoundFile::read(stored.into_owned(), self.limits).ok()?;
        let contents = file.stream(&[CONTENTS]).ok()??;
        read(kind, &contents, shape, name)
    }
}

impl Deck {
    pub(crate) fn control_source(&self) -> Source<'_> {
        Source {
            package: &self.package,
            edited: &self.edited,
            limits: &self.options.limits,
        }
    }

    /// The labels, command buttons and text boxes of the slide, back to front.
    pub fn controls(&mut self, id: SlideId) -> Result<Vec<SlideControl>, PptxError> {
        let problems = RefCell::new(Vec::new());
        self.with_canvas(id, &problems, |canvas, part| canvas.slide_controls(part))
    }
}

/// The list of a slide's controls.
fn list(doc: &XmlDoc) -> Option<NodeId> {
    xml::path(doc, doc.root(), &["cSld", "controls"])
}

/// The `p:control` elements of the list, taking the alternative that carries
/// a picture.
fn elements(doc: &XmlDoc, list: NodeId) -> Vec<NodeId> {
    let mut found = Vec::new();
    for child in doc.children(list) {
        match xml::local(doc, child) {
            "control" => found.push(child),
            "AlternateContent" => {
                let with_picture = doc
                    .children(child)
                    .flat_map(|branch| doc.children(branch))
                    .find(|&c| {
                        xml::local(doc, c) == "control" && xml::child(doc, c, "pic").is_some()
                    });
                found.extend(with_picture);
            }
            _ => {}
        }
    }
    found
}

fn layout(kind: ControlKind) -> &'static forms::Shape {
    match kind {
        ControlKind::Label => &forms::LABEL,
        ControlKind::CommandButton => &forms::BUTTON,
        ControlKind::TextBox => &forms::MORPH,
    }
}

/// The bits holding each property in a kind's block, and how many stored
/// pictures follow it.
struct Bits {
    flags: u8,
    back: u8,
    fore: u8,
    words: u8,
    pictures: &'static [u8],
}

fn bits(kind: ControlKind) -> Bits {
    match kind {
        ControlKind::Label => Bits {
            flags: 2,
            back: 1,
            fore: 0,
            words: 3,
            pictures: &[10, 12],
        },
        ControlKind::CommandButton => Bits {
            flags: 2,
            back: 1,
            fore: 0,
            words: 3,
            pictures: &[7, 10],
        },
        ControlKind::TextBox => Bits {
            flags: 0,
            back: 1,
            fore: 2,
            words: 22,
            pictures: &[27, 28],
        },
    }
}

fn read(kind: ControlKind, contents: &[u8], shape: u32, name: &str) -> Option<SlideControl> {
    let (block, after) = forms::read(layout(kind), contents)?;
    let bits = bits(kind);
    let number = |bit: u8, otherwise: u32| block.numbers.get(&bit).copied().unwrap_or(otherwise);
    let (usual_flags, usual_fore, usual_back, usual_align) = match kind {
        ControlKind::Label => (LABEL_BITS, BUTTON_TEXT, BUTTON_FACE, ControlAlign::Left),
        ControlKind::CommandButton => (BUTTON_BITS, BUTTON_TEXT, BUTTON_FACE, ControlAlign::Centre),
        ControlKind::TextBox => (TEXT_BOX_BITS, WINDOW_TEXT, WINDOW, ControlAlign::Left),
    };
    let flags = number(bits.flags, usual_flags);
    let pictures = bits.pictures.iter().filter(|&&bit| block.has(bit)).count();
    let font = forms::font(after, pictures).unwrap_or_default();
    let said = |bit: u8, otherwise: u32| font.numbers.get(&bit).copied().unwrap_or(otherwise);
    let effects = said(1, 0);
    let words = block.texts.get(&bits.words).cloned().unwrap_or_default();
    let (caption, text) = match kind {
        ControlKind::TextBox => (String::new(), words),
        _ => (words, String::new()),
    };
    Some(SlideControl {
        shape,
        name: name.to_owned(),
        kind,
        caption,
        text,
        fore_colour: number(bits.fore, usual_fore),
        back_colour: number(bits.back, usual_back),
        opaque: flags & OPAQUE != 0,
        wraps: flags & WORD_WRAP != 0,
        multi_line: kind == ControlKind::TextBox && flags & MULTI_LINE != 0,
        pictured: pictures > 0,
        bounds: None,
        align: match font.numbers.get(&6) {
            Some(1) => ControlAlign::Left,
            Some(2) => ControlAlign::Right,
            Some(3) => ControlAlign::Centre,
            _ => usual_align,
        },
        font: ControlFont {
            name: font
                .texts
                .get(&0)
                .cloned()
                .unwrap_or_else(|| FONT_NAME.to_owned()),
            size: f64::from(said(2, FONT_HEIGHT)) / TWIPS_PER_POINT,
            bold: effects & BOLD != 0 || said(7, 0) >= BOLD_WEIGHT,
            italic: effects & ITALIC != 0,
            underline: effects & UNDERLINE != 0,
        },
    })
}

/// The stored form `bytes` of a control of `kind` with `change` made to it.
pub(crate) fn changed(
    kind: ControlKind,
    bytes: Vec<u8>,
    change: &ControlChange,
    limits: &Limits,
) -> Result<Vec<u8>, PptxError> {
    let refused = |why: &str| PptxError::Unsupported(why.to_owned());
    let file = CompoundFile::read(bytes, limits)?;
    let contents = file
        .stream(&[CONTENTS])?
        .ok_or_else(|| refused("a control that stores no properties"))?;
    let (mut block, after) = forms::read(layout(kind), &contents)
        .ok_or_else(|| refused("a control whose properties are not read"))?;
    let bits = bits(kind);
    let words = match (kind, &change.caption, &change.text) {
        (ControlKind::TextBox, None, text) => text,
        (ControlKind::Label | ControlKind::CommandButton, caption, None) => caption,
        _ => {
            return Err(PptxError::BadValue(
                "a text box holds text, and a label or a button a caption".to_owned(),
            ))
        }
    };
    if let Some(words) = words {
        block.set_text(bits.words, words);
    }
    if let Some(colour) = change.fore_colour {
        block.set_number(bits.fore, colour);
    }
    if let Some(colour) = change.back_colour {
        block.set_number(bits.back, colour);
    }
    let mut written = forms::write(layout(kind), &block)
        .ok_or_else(|| PptxError::BadValue("more text than a control holds".to_owned()))?;
    written.extend_from_slice(after);
    Ok(cfb::replace(&file, CONTENTS, written)?)
}
