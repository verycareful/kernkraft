// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! A deck as opened: the presentation part and what it lists (ECMA-376
//! Part 1, 19.2).

use std::path::Path;
use std::sync::Arc;

use kernkraft_font::FontList;
use kernkraft_fs::Progress;
use kernkraft_opc::{Limits, NodeId, Package, PartName, Password, Relationship, Target, XmlDoc};
use kernkraft_typeset::eot;
use kernkraft_typeset::fonts::EmbeddedFont;

use crate::shapes;
use crate::xml;
use crate::PptxError;

/// The default budget for undo: a quarter of the default budget for drawn
/// slides. A step holds about what it changed, so this is tens of thousands
/// of steps of typing.
const HISTORY: usize = 1 << 28;

/// The default budget for decoded pictures and drawn slides: about twenty
/// 12-megapixel photos, on a device with 4 GB.
const MEMORY: usize = 1 << 30;

#[derive(Clone)]
pub struct OpenOptions {
    pub limits: Limits,
    /// The fonts installed on the device.
    pub fonts: Arc<FontList>,
    /// Bytes for decoded pictures and drawn slides together.
    pub memory: usize,
    /// Bytes for the steps of undo.
    pub history: usize,
    /// The time date fields show; the system's clock at opening where
    /// `None`.
    pub now: Option<jiff::civil::DateTime>,
    /// The system's short date pattern (`dd/MM/yyyy`), in which dates that
    /// follow the system are shown; the file's own form where `None`.
    pub short_date: Option<String>,
    /// The password of a protected deck.
    pub password: Option<Password>,
}

impl Default for OpenOptions {
    fn default() -> OpenOptions {
        OpenOptions {
            limits: Limits::default(),
            fonts: Arc::new(FontList::default()),
            memory: MEMORY,
            history: HISTORY,
            now: None,
            short_date: None,
            password: None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Deserialize)]
#[serde(transparent)]
pub struct SlideId(pub u32);

impl SlideId {
    /// The least id a master or layout takes. A slide's is below it
    /// (19.7.13).
    pub const FIRST_DESIGN: u32 = 0x8000_0000;

    /// Whether the id names a master or a layout, drawn and edited as a page
    /// of its own.
    pub fn is_design(self) -> bool {
        self.0 >= SlideId::FIRST_DESIGN
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SlideInfo {
    pub id: SlideId,
    /// The slide's title, empty where it has none.
    pub name: String,
    pub hidden: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Section {
    pub name: String,
    pub slides: Vec<SlideId>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Properties {
    pub title: Option<String>,
    pub subject: Option<String>,
    pub creator: Option<String>,
    pub keywords: Option<String>,
    pub modified: Option<String>,
}

/// Something of the deck that is not shown, or not as written.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Problem {
    pub slide: Option<SlideId>,
    pub what: String,
}

/// A part, parsed, with its relationships.
#[derive(Clone)]
pub(crate) struct Part {
    pub name: PartName,
    pub doc: XmlDoc,
    pub rels: Vec<Relationship>,
}

impl Part {
    /// The part a relationship id names.
    pub fn target(&self, id: &str) -> Option<&PartName> {
        match &self.rels.iter().find(|r| r.id == id)?.target {
            Target::Part(part) => Some(part),
            Target::External(_) | Target::Broken(_) => None,
        }
    }

    /// The part of the first relationship of a kind, named by the end of its
    /// type, the same in transitional and strict documents.
    pub fn of_kind(&self, kind: &str) -> Option<&PartName> {
        of_kind(&self.rels, kind)
    }
}

fn of_kind<'a>(rels: &'a [Relationship], kind: &str) -> Option<&'a PartName> {
    rels.iter()
        .filter(|r| r.kind.ends_with(kind))
        .find_map(|r| match &r.target {
            Target::Part(part) => Some(part),
            Target::External(_) | Target::Broken(_) => None,
        })
}

pub(crate) struct SlideEntry {
    pub info: SlideInfo,
    pub part: PartName,
}

pub(crate) struct Presentation {
    pub part: Part,
    pub width: f64,
    pub height: f64,
    pub first_number: u32,
    pub slides: Vec<SlideEntry>,
    pub sections: Vec<Section>,
    pub properties: Properties,
}

pub(crate) fn load(package: &Package, name: &PartName, limits: &Limits) -> Result<Part, PptxError> {
    let bytes = package.part(name)?;
    Ok(Part {
        name: name.clone(),
        doc: xml::parse(name, &bytes, limits)?,
        rels: package.relationships(Some(name))?,
    })
}

fn malformed(part: &PartName, why: &str) -> PptxError {
    PptxError::Malformed {
        part: part.as_str().to_owned(),
        why: why.to_owned(),
    }
}

/// Reads the presentation part, and of each slide what the list shows.
pub(crate) fn read(
    package: &Package,
    limits: &Limits,
    progress: &dyn Progress,
    problems: &mut Vec<Problem>,
) -> Result<Presentation, PptxError> {
    let root = package.relationships(None)?;
    let main = of_kind(&root, "/officeDocument").ok_or(PptxError::NotAPresentation)?;
    let content = package.content_type(main).unwrap_or_default();
    if !(content.contains("presentationml") || content.contains("ms-powerpoint"))
        || !content.ends_with("main+xml")
    {
        return Err(PptxError::NotAPresentation);
    }
    let part = load(package, main, limits)?;
    let doc = &part.doc;
    let top = doc.root();
    let size = xml::child(doc, top, "sldSz").ok_or_else(|| malformed(main, "it has no sldSz"))?;
    let length = |name| {
        xml::points(doc, size, name)
            .filter(|&v| v > 0.0)
            .ok_or_else(|| malformed(main, "sldSz has no size"))
    };
    let (width, height) = (length("cx")?, length("cy")?);
    let listed: Vec<NodeId> = xml::child(doc, top, "sldIdLst")
        .map(|list| {
            doc.children(list)
                .filter(|&c| xml::local(doc, c) == "sldId")
                .collect()
        })
        .unwrap_or_default();
    let mut slides = Vec::with_capacity(listed.len());
    for (done, node) in listed.iter().enumerate() {
        if progress.is_cancelled() {
            return Err(PptxError::Cancelled);
        }
        progress.report(done as u64, listed.len() as u64, "slides");
        let id = xml::number(doc, *node, "id")
            .map(SlideId)
            .ok_or_else(|| malformed(main, "a sldId has no id"))?;
        let target = xml::related(doc, *node, "id")
            .and_then(|r| part.target(r))
            .ok_or_else(|| malformed(main, "a slide is listed that is not there"))?;
        let mut info = SlideInfo {
            id,
            name: String::new(),
            hidden: false,
        };
        match load(package, target, limits) {
            Ok(slide) => {
                info.hidden = xml::flag(&slide.doc, slide.doc.root(), "show") == Some(false);
                info.name = title(&slide.doc);
            }
            Err(error) => problems.push(Problem {
                slide: Some(id),
                what: error.to_string(),
            }),
        }
        slides.push(SlideEntry {
            info,
            part: target.clone(),
        });
    }
    let first_number = xml::number(doc, top, "firstSlideNum").unwrap_or(1);
    let sections = sections(doc);
    let properties = properties(package, &root, limits)?;
    Ok(Presentation {
        width,
        height,
        first_number,
        slides,
        sections,
        properties,
        part,
    })
}

pub(crate) fn title(doc: &XmlDoc) -> String {
    let Some(tree) = shapes::tree(doc) else {
        return String::new();
    };
    shapes::children(doc, tree)
        .into_iter()
        .filter(|s| {
            s.placeholder
                .as_ref()
                .is_some_and(|p| p.kind == "title" || p.kind == "ctrTitle")
        })
        .find_map(|s| xml::child(doc, s.node, "txBody"))
        .map(|body| {
            shapes::plain_text(doc, body)
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ")
        })
        .unwrap_or_default()
}

/// The sections of the 2010 extension (MS-PPTX, sectionLst).
pub(crate) fn sections(doc: &XmlDoc) -> Vec<Section> {
    let found = |node: NodeId, name: &str| {
        doc.children(node)
            .filter(|&c| xml::local(doc, c) == name)
            .collect::<Vec<_>>()
    };
    let Some(extensions) = xml::child(doc, doc.root(), "extLst") else {
        return Vec::new();
    };
    found(extensions, "ext")
        .into_iter()
        .flat_map(|e| found(e, "sectionLst"))
        .flat_map(|l| found(l, "section"))
        .map(|section| Section {
            name: xml::attr(doc, section, "name")
                .unwrap_or_default()
                .to_owned(),
            slides: found(section, "sldIdLst")
                .into_iter()
                .flat_map(|l| found(l, "sldId"))
                .filter_map(|s| xml::number(doc, s, "id").map(SlideId))
                .collect(),
        })
        .collect()
}

/// The core properties (ECMA-376 Part 2, 8).
fn properties(
    package: &Package,
    root: &[Relationship],
    limits: &Limits,
) -> Result<Properties, PptxError> {
    let Some(name) = of_kind(root, "/metadata/core-properties") else {
        return Ok(Properties::default());
    };
    let doc = xml::parse(name, &package.part(name)?, limits)?;
    let value = |local: &str| {
        doc.children(doc.root())
            .find(|&c| xml::local(&doc, c) == local)
            .map(|c| doc.text(c))
            .filter(|t| !t.is_empty())
    };
    Ok(Properties {
        title: value("title"),
        subject: value("subject"),
        creator: value("creator"),
        keywords: value("keywords"),
        modified: value("modified"),
    })
}

/// The fonts the presentation carries (19.2.1.9), each an EOT font in a part
/// of its own.
/// The decoded embedded fonts of one deck, together: four of the largest a
/// single one may be.
const MOST_EMBEDDED: usize = 256 << 20;

pub(crate) fn embedded_fonts(
    package: &Package,
    presentation: &Presentation,
    limits: &Limits,
    problems: &mut Vec<Problem>,
) -> Vec<EmbeddedFont> {
    let part = &presentation.part;
    let doc = &part.doc;
    let Some(list) = xml::child(doc, doc.root(), "embeddedFontLst") else {
        return Vec::new();
    };
    let mut fonts = Vec::new();
    // Many entries may name one font part, and each is held decoded.
    let mut held = 0usize;
    for entry in doc.children(list) {
        let Some(family) =
            xml::child(doc, entry, "font").and_then(|f| xml::attr(doc, f, "typeface"))
        else {
            continue;
        };
        for (style, bold, italic) in [
            ("regular", false, false),
            ("bold", true, false),
            ("italic", false, true),
            ("boldItalic", true, true),
        ] {
            let Some(target) = xml::child(doc, entry, style)
                .and_then(|n| xml::related(doc, n, "id"))
                .and_then(|id| part.target(id))
            else {
                continue;
            };
            let data = package
                .part(target)
                .map_err(|e| e.to_string())
                .and_then(|bytes| {
                    if bytes.len() as u64 > limits.max_total {
                        return Err("it is too large".to_owned());
                    }
                    eot::decode(&bytes).map_err(|e| e.to_string())
                })
                .and_then(|data| {
                    held = held.saturating_add(data.len());
                    if held > MOST_EMBEDDED {
                        return Err("the embedded fonts together are too large".to_owned());
                    }
                    Ok(data)
                });
            match data {
                Ok(data) => fonts.push(EmbeddedFont {
                    family: family.to_owned(),
                    bold,
                    italic,
                    data,
                }),
                Err(why) => problems.push(Problem {
                    slide: None,
                    what: format!("the embedded font {family} cannot be read: {why}"),
                }),
            }
        }
    }
    fonts
}

/// Whether the file at `path` may not be written.
pub(crate) fn read_only(path: &Path) -> bool {
    std::fs::metadata(path).is_ok_and(|m| m.permissions().readonly())
}
