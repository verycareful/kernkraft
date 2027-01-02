// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Slide masters, their layouts and their themes (ECMA-376 Part 1, 19.3.1.42,
//! 19.3.1.39 and 20.1.6). A master or layout is a page of its own, named by
//! its id in the list that holds it, and takes the operations a slide's
//! objects and text take; this is what they take besides.

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

use kernkraft_drawing::Theme;
use kernkraft_fs::NoProgress;
use kernkraft_opc::{NodeId, Package, PartName, Relationship, Target, XmlDoc};

use crate::deck::{load, Part, SlideId};
use crate::shapes;
use crate::xml;
use crate::{new, Deck, PptxError};

use super::slides::{before, escape, graft, greatest_id, top_shapes};
use super::{relate, Changed, Drafts, EditSession, RELATIONSHIPS};

const KINDS: &str = "application/vnd.openxmlformats-officedocument.presentationml";
const THEME_TYPE: &str = "application/vnd.openxmlformats-officedocument.theme+xml";
/// The least id a master or a layout takes (19.7.14 and 19.7.16).
const LEAST: u32 = SlideId::FIRST_DESIGN;
/// The names a colour scheme gives its colours, in its order.
const SLOTS: [&str; 12] = [
    "dk1", "lt1", "dk2", "lt2", "accent1", "accent2", "accent3", "accent4", "accent5", "accent6",
    "hlink", "folHlink",
];
/// The placeholder types a master holds; a layout also holds the others.
const ON_MASTERS: [&str; 5] = ["title", "body", "dt", "ftr", "sldNum"];
const ON_LAYOUTS: [&str; 11] = [
    "title", "body", "obj", "pic", "chart", "tbl", "dgm", "media", "dt", "ftr", "sldNum",
];
/// EMU in a point.
const EMU: f64 = 12_700.0;

/// A change to the masters, layouts and themes. Each names a page by its id.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
#[serde(tag = "type", rename_all = "camelCase", deny_unknown_fields)]
pub enum DesignOp {
    /// Colours of a master's theme, as `RRGGBB` by their scheme names.
    SetColours {
        master: u32,
        colours: BTreeMap<String, String>,
    },
    /// The heading and the text face of a master's theme.
    SetFonts {
        master: u32,
        #[serde(default)]
        heading: Option<String>,
        #[serde(default)]
        body: Option<String>,
    },
    /// Gives a master one of the themes of [`crate::themes`].
    ApplyTheme {
        master: u32,
        name: String,
    },
    /// Gives a master the theme of a presentation, template or theme file.
    ApplyThemeFile {
        master: u32,
        path: PathBuf,
    },
    /// A new layout of a master: a copy of `like`, else one with a title.
    AddLayout {
        master: u32,
        name: String,
        #[serde(default)]
        like: Option<u32>,
    },
    /// A copy of a master, its theme and its layouts.
    AddMaster {
        like: u32,
    },
    /// Takes away a layout no slide uses, or a master whose layouts none
    /// does.
    Delete {
        page: u32,
    },
    Rename {
        page: u32,
        name: String,
    },
    /// A placeholder on a master or layout, in the slide's points.
    AddPlaceholder {
        page: u32,
        kind: String,
        x: f64,
        y: f64,
        width: f64,
        height: f64,
    },
}

/// A placeholder index past the `highest` in use, from the 13 that new ones
/// start at. A file may use the highest number there is.
fn free_index(highest: u32) -> u32 {
    highest.max(12).checked_add(1).unwrap_or(13)
}

impl DesignOp {
    pub(super) fn name(&self) -> &'static str {
        match self {
            DesignOp::SetColours { .. } => "themeColours",
            DesignOp::SetFonts { .. } => "themeFonts",
            DesignOp::ApplyTheme { .. } | DesignOp::ApplyThemeFile { .. } => "applyTheme",
            DesignOp::AddLayout { .. } => "addLayout",
            DesignOp::AddMaster { .. } => "addMaster",
            DesignOp::Delete { .. } => "deleteLayout",
            DesignOp::Rename { .. } => "renameLayout",
            DesignOp::AddPlaceholder { .. } => "addPlaceholder",
        }
    }
}

/// A master, its theme and its layouts.
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MasterPage {
    /// The id that names it in operations and draws it.
    pub page: u32,
    pub name: String,
    pub colours: BTreeMap<&'static str, String>,
    pub heading: String,
    pub body: String,
    pub layouts: Vec<LayoutPage>,
}

#[derive(Debug, Clone, PartialEq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LayoutPage {
    pub page: u32,
    /// How [`crate::SlideOp::Add`] names it.
    pub layout: String,
    pub name: String,
    pub kind: String,
    /// The slides over it.
    pub slides: Vec<u32>,
}

/// The entries of a list under the root: each id, where it has one, and the
/// part it names.
fn entries(part: &Part, list: &str) -> Vec<(NodeId, Option<u32>, PartName)> {
    let doc = &part.doc;
    xml::child(doc, doc.root(), list)
        .map(|list| {
            doc.children(list)
                .filter_map(|node| {
                    let name = part.target(xml::related(doc, node, "id")?)?.clone();
                    Some((node, xml::number(doc, node, "id"), name))
                })
                .collect()
        })
        .unwrap_or_default()
}

fn name_of(doc: &XmlDoc) -> String {
    xml::child(doc, doc.root(), "cSld")
        .and_then(|c| xml::attr(doc, c, "name"))
        .unwrap_or_default()
        .to_owned()
}

/// The scheme element `name` of a theme.
fn scheme(doc: &XmlDoc, name: &str) -> Option<NodeId> {
    xml::a_child(doc, xml::a_child(doc, doc.root(), "themeElements")?, name)
}

/// A colour of a scheme as `RRGGBB`, the way a system colour last stood.
fn colour(doc: &XmlDoc, slot: &str) -> Option<String> {
    let held = xml::a_child(doc, scheme(doc, "clrScheme")?, slot)?;
    let held = doc.children(held).next()?;
    xml::attr(doc, held, "lastClr")
        .or_else(|| xml::attr(doc, held, "val"))
        .map(str::to_owned)
}

fn face(doc: &XmlDoc, font: &str) -> Option<NodeId> {
    xml::a_child(
        doc,
        xml::a_child(doc, scheme(doc, "fontScheme")?, font)?,
        "latin",
    )
}

/// Puts `made` in the place of the child `name` of `parent`, as `made` says.
fn swap(
    doc: &mut XmlDoc,
    parent: NodeId,
    name: &str,
    made: impl FnOnce(&mut XmlDoc, usize) -> Result<(), PptxError>,
) -> Result<(), PptxError> {
    let old = xml::a_child(doc, parent, name)
        .ok_or_else(|| PptxError::Unsupported(format!("a theme without {name}")))?;
    let at = doc
        .children(parent)
        .position(|c| c == old)
        .unwrap_or_default();
    made(doc, at)?;
    doc.remove(old)?;
    Ok(())
}

/// What a theme file or a deck gives to apply.
struct Given {
    theme: Part,
    /// The master's colour map, where a deck gave it.
    map: Option<Vec<(String, String)>>,
}

impl Deck {
    /// Every master with its layouts, in the presentation's order.
    pub fn design(&self) -> Result<Vec<MasterPage>, PptxError> {
        let presentation = &self.presentation.part;
        let mut used: BTreeMap<PartName, Vec<u32>> = BTreeMap::new();
        for slide in self.slides().map(|s| s.id).collect::<Vec<_>>() {
            let part = self.part(self.slide_part(slide)?)?;
            if let Some(layout) = part.of_kind("/slideLayout") {
                used.entry(layout.clone()).or_default().push(slide.0);
            }
        }
        let mut out = Vec::new();
        for (_, page, name) in entries(presentation, "sldMasterIdLst") {
            let Some(page) = page else {
                continue;
            };
            let master = self.part(&name)?;
            let theme = master.of_kind("/theme").map(|t| self.part(t)).transpose()?;
            let doc = theme.as_ref().map(|t| &t.doc);
            let mut layouts = Vec::new();
            for (_, page, name) in entries(&master, "sldLayoutIdLst") {
                let Some(page) = page else {
                    continue;
                };
                let layout = self.part(&name)?;
                layouts.push(LayoutPage {
                    page,
                    layout: name.as_str().to_owned(),
                    name: name_of(&layout.doc),
                    kind: xml::attr(&layout.doc, layout.doc.root(), "type")
                        .unwrap_or("cust")
                        .to_owned(),
                    slides: used.get(&name).cloned().unwrap_or_default(),
                });
            }
            let typeface = |font| {
                doc.and_then(|d| face(d, font).and_then(|f| xml::attr(d, f, "typeface")))
                    .unwrap_or_default()
                    .to_owned()
            };
            out.push(MasterPage {
                page,
                name: doc
                    .and_then(|d| xml::attr(d, d.root(), "name"))
                    .unwrap_or_default()
                    .to_owned(),
                colours: SLOTS
                    .iter()
                    .filter_map(|&slot| Some((slot, colour(doc?, slot)?)))
                    .collect(),
                heading: typeface("majorFont"),
                body: typeface("minorFont"),
                layouts,
            });
        }
        Ok(out)
    }

    /// The parts of the masters and layouts by their ids, `true` for a
    /// master.
    pub(crate) fn design_index(&self) -> BTreeMap<u32, (PartName, bool)> {
        let mut out = BTreeMap::new();
        for (_, id, name) in entries(&self.presentation.part, "sldMasterIdLst") {
            let Ok(master) = self.part(&name) else {
                continue;
            };
            if let Some(id) = id.filter(|&id| id >= LEAST) {
                out.insert(id, (name, true));
            }
            for (_, id, name) in entries(&master, "sldLayoutIdLst") {
                if let Some(id) = id.filter(|&id| id >= LEAST) {
                    out.insert(id, (name, false));
                }
            }
        }
        out
    }

    /// Every slide, master and layout, with its part.
    pub(crate) fn pages(&self) -> impl Iterator<Item = (SlideId, &PartName)> {
        let slides = self
            .presentation
            .slides
            .iter()
            .map(|s| (s.info.id, &s.part));
        let design = self
            .design
            .iter()
            .map(|(&id, (part, _))| (SlideId(id), part));
        slides.chain(design)
    }

    /// The pages drawn over `parts`: the masters and layouts that are one of
    /// them or take after one, and the slides over those.
    pub(crate) fn pages_over(&self, parts: &BTreeSet<PartName>) -> Vec<SlideId> {
        let mut layouts = BTreeSet::new();
        let mut out = Vec::new();
        for (&id, (name, is_master)) in &self.design {
            let Ok(part) = self.part(name) else {
                continue;
            };
            let master = if *is_master {
                Some(part.clone())
            } else {
                part.of_kind("/slideMaster").and_then(|m| self.part(m).ok())
            };
            let taken = parts.contains(name)
                || master.is_some_and(|m| {
                    parts.contains(&m.name)
                        || m.of_kind("/theme").is_some_and(|t| parts.contains(t))
                });
            if taken {
                out.push(SlideId(id));
                if !is_master {
                    layouts.insert(name.clone());
                }
            }
        }
        if layouts.is_empty() {
            return out;
        }
        for slide in self.slides() {
            let over = self
                .slide_part(slide.id)
                .and_then(|p| self.part(p))
                .is_ok_and(|p| {
                    p.of_kind("/slideLayout")
                        .is_some_and(|l| layouts.contains(l))
                });
            if over {
                out.push(slide.id);
            }
        }
        out
    }
}

impl EditSession {
    fn page(&self, id: u32, master: Option<bool>) -> Result<PartName, PptxError> {
        match self.deck.design.get(&id) {
            Some((name, is_master)) if master.is_none_or(|wanted| wanted == *is_master) => {
                Ok(name.clone())
            }
            _ => Err(PptxError::NoSlide(id)),
        }
    }

    fn theme_of(&self, master: u32) -> Result<PartName, PptxError> {
        let master = self.deck.part(&self.page(master, Some(true))?)?;
        master
            .of_kind("/theme")
            .cloned()
            .ok_or_else(|| PptxError::Unsupported("a master without a theme".to_owned()))
    }

    /// An id no master or layout has.
    fn next_page(&self, drafts: &Drafts) -> u32 {
        let held = self.deck.design.keys().copied();
        let drafted = drafts.parts.values().flat_map(|(_, part)| {
            ["sldMasterIdLst", "sldLayoutIdLst"]
                .into_iter()
                .flat_map(|list| entries(part, list))
                .filter_map(|(_, id, _)| id)
        });
        held.chain(drafted)
            .max()
            .map_or(LEAST, |id| id.saturating_add(1))
    }

    fn relationship_kind(&self, kind: &str) -> String {
        let strict = xml::is_strict(&self.deck.presentation.part.doc);
        format!("{}/{kind}", RELATIONSHIPS[usize::from(strict)])
    }

    /// Puts a new part in the package, under the first free name like
    /// `like`.
    fn new_design_part(
        &mut self,
        like: &str,
        content_type: &str,
        bytes: Vec<u8>,
        rels: &[Relationship],
    ) -> Result<PartName, PptxError> {
        let name = self.deck.free_name(like)?;
        self.deck
            .package
            .set_part(name.clone(), content_type, bytes)?;
        self.deck.package.set_relationships(Some(&name), rels)?;
        Ok(name)
    }

    /// Adds a layout to the list of a master's draft.
    fn list_layout(
        &mut self,
        drafts: &mut Drafts,
        master: &PartName,
        layout: PartName,
    ) -> Result<(), PptxError> {
        let id = self.next_page(drafts);
        let kind = self.relationship_kind("slideLayout");
        let part = self.draft_part(drafts, master)?;
        let rel = relate(part, kind, Target::Part(layout));
        let doc = &mut part.doc;
        let top = doc.root();
        let list = match xml::child(doc, top, "sldLayoutIdLst") {
            Some(list) => list,
            None => {
                let at = before(
                    doc,
                    top,
                    &["transition", "timing", "hf", "txStyles", "extLst"],
                );
                graft(doc, top, at, "<p:sldLayoutIdLst/>")?[0]
            }
        };
        let at = doc.children(list).count();
        graft(
            doc,
            list,
            at,
            &format!("<p:sldLayoutId id=\"{id}\" r:id=\"{rel}\"/>"),
        )?;
        Ok(())
    }

    fn add_layout(
        &mut self,
        drafts: &mut Drafts,
        master: u32,
        name: &str,
        like: Option<u32>,
    ) -> Result<(), PptxError> {
        let master = self.page(master, Some(true))?;
        let (bytes, rels) = match like {
            Some(like) => {
                let like = self.deck.part(&self.page(like, Some(false))?)?;
                let mut part = Part::clone(&like);
                let kind = self.relationship_kind("slideMaster");
                part.rels.retain(|r| !r.kind.ends_with("/slideMaster"));
                relate(&mut part, kind, Target::Part(master.clone()));
                set_name(&mut part.doc, name)?;
                // A copy is a layout of the user's, of no built-in kind.
                let top = part.doc.root();
                part.doc.remove_attr(top, None, "type");
                part.doc.set_attr(top, plain("userDrawn"), "1")?;
                (part.doc.to_bytes(), part.rels)
            }
            None => {
                let strict = xml::is_strict(&self.deck.presentation.part.doc);
                let from = self.deck.part(&master)?;
                let held: String = top_shapes(&from.doc)
                    .iter()
                    .filter_map(|s| {
                        let ph = s.placeholder.as_ref()?;
                        ["title", "dt", "ftr", "sldNum"]
                            .contains(&ph.kind.as_str())
                            .then(|| {
                                format!(
                                    "<p:sp><p:nvSpPr><p:cNvPr id=\"{}\" name=\"{}\"/><p:cNvSpPr><a:spLocks noGrp=\"1\"/></p:cNvSpPr>\
                                     <p:nvPr><p:ph type=\"{}\"{}/></p:nvPr></p:nvSpPr><p:spPr/><p:txBody><a:bodyPr/><a:lstStyle/><a:p/></p:txBody></p:sp>",
                                    s.id,
                                    escape(&s.name),
                                    escape(&ph.kind),
                                    if ph.kind == "title" {
                                        String::new()
                                    } else {
                                        format!(" sz=\"quarter\" idx=\"{}\"", ph.index)
                                    },
                                )
                            })
                    })
                    .collect();
                let text = format!(
                    "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n<p:sldLayout {} preserve=\"1\" userDrawn=\"1\"><p:cSld name=\"{}\"><p:spTree><p:nvGrpSpPr><p:cNvPr id=\"1\" name=\"\"/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr><p:grpSpPr/>{held}</p:spTree></p:cSld><p:clrMapOvr><a:masterClrMapping/></p:clrMapOvr></p:sldLayout>",
                    super::slides::namespaces(strict),
                    escape(name)
                );
                let rel = Relationship {
                    id: "rId1".to_owned(),
                    kind: self.relationship_kind("slideMaster"),
                    target: Target::Part(master.clone()),
                };
                (text.into_bytes(), vec![rel])
            }
        };
        let layout = self.new_design_part(
            "/ppt/slideLayouts/slideLayout1.xml",
            &format!("{KINDS}.slideLayout+xml"),
            bytes,
            &rels,
        )?;
        self.list_layout(drafts, &master, layout)
    }

    fn add_master(&mut self, drafts: &mut Drafts, like: u32) -> Result<(), PptxError> {
        let from = self.deck.part(&self.page(like, Some(true))?)?;
        let theme = self.deck.part(&self.theme_of(like)?)?;
        let theme = self.new_design_part(
            "/ppt/theme/theme1.xml",
            THEME_TYPE,
            theme.doc.to_bytes(),
            &theme.rels,
        )?;
        // The master's copy first stands with no layouts: they need its name.
        let mut master = Part::clone(&from);
        for r in &mut master.rels {
            if r.kind.ends_with("/theme") {
                r.target = Target::Part(theme.clone());
            }
        }
        let name = self.new_design_part(
            "/ppt/slideMasters/slideMaster1.xml",
            &format!("{KINDS}.slideMaster+xml"),
            master.doc.to_bytes(),
            &master.rels,
        )?;
        let mut copies = Vec::new();
        for (node, _, layout) in entries(&from, "sldLayoutIdLst") {
            let mut part = Part::clone(&*self.deck.part(&layout)?);
            for r in &mut part.rels {
                if r.kind.ends_with("/slideMaster") {
                    r.target = Target::Part(name.clone());
                }
            }
            let copy = self.new_design_part(
                "/ppt/slideLayouts/slideLayout1.xml",
                &format!("{KINDS}.slideLayout+xml"),
                part.doc.to_bytes(),
                &part.rels,
            )?;
            let rel = xml::related(&from.doc, node, "id")
                .unwrap_or_default()
                .to_owned();
            copies.push((rel, copy));
        }
        for r in &mut master.rels {
            if let Some((_, copy)) = copies.iter().find(|(id, _)| *id == r.id) {
                r.target = Target::Part(copy.clone());
            }
        }
        // Ids are one space for masters and layouts.
        let mut next = self.next_page(drafts);
        let own = next;
        let listed: Vec<NodeId> = entries(&master, "sldLayoutIdLst")
            .into_iter()
            .map(|(node, ..)| node)
            .collect();
        for node in listed {
            next = next.saturating_add(1);
            master.doc.set_attr(node, plain("id"), &next.to_string())?;
        }
        self.deck.package.set_part(
            name.clone(),
            &format!("{KINDS}.slideMaster+xml"),
            master.doc.to_bytes(),
        )?;
        self.deck
            .package
            .set_relationships(Some(&name), &master.rels)?;

        let presentation = self.deck.presentation.part.name.clone();
        let kind = self.relationship_kind("slideMaster");
        let part = self.draft_part(drafts, &presentation)?;
        let rel = relate(part, kind, Target::Part(name));
        let doc = &mut part.doc;
        let list = xml::child(doc, doc.root(), "sldMasterIdLst").ok_or(PptxError::BadPosition)?;
        let at = doc.children(list).count();
        graft(
            doc,
            list,
            at,
            &format!("<p:sldMasterId id=\"{own}\" r:id=\"{rel}\"/>"),
        )?;
        Ok(())
    }

    /// Refuses a layout that slides stand over.
    fn unused(&self, layout: &PartName) -> Result<(), PptxError> {
        for slide in self.deck.slides() {
            let part = self.deck.part(self.deck.slide_part(slide.id)?)?;
            if part.of_kind("/slideLayout") == Some(layout) {
                return Err(PptxError::BadValue(
                    "a layout that slides use stays".to_owned(),
                ));
            }
        }
        Ok(())
    }

    fn delete_page(&mut self, drafts: &mut Drafts, page: u32) -> Result<(), PptxError> {
        let name = self.page(page, None)?;
        let part = self.deck.part(&name)?;
        let is_master = self.deck.design.get(&page).is_some_and(|(_, m)| *m);
        let (holder, list) = if is_master {
            for (_, _, layout) in entries(&part, "sldLayoutIdLst") {
                self.unused(&layout)?;
            }
            (self.deck.presentation.part.name.clone(), "sldMasterIdLst")
        } else {
            self.unused(&name)?;
            let master = part.of_kind("/slideMaster").ok_or(PptxError::BadPosition)?;
            (master.clone(), "sldLayoutIdLst")
        };
        let held = self.deck.part(&holder)?;
        let listed = entries(&held, list);
        if listed.len() < 2 {
            return Err(PptxError::BadValue(
                "the last layout or master stays".to_owned(),
            ));
        }
        let draft = self.draft_part(drafts, &holder)?;
        for (node, _, target) in entries(draft, list) {
            if target == name {
                draft.doc.remove(node)?;
            }
        }
        draft
            .rels
            .retain(|r| !matches!(&r.target, Target::Part(p) if *p == name));
        if is_master {
            // The presentation's own theme is one of a master that stays.
            let gone = part.of_kind("/theme").cloned();
            let stays = listed
                .iter()
                .find(|(_, _, other)| *other != name)
                .and_then(|(_, _, other)| self.deck.part(other).ok())
                .and_then(|m| m.of_kind("/theme").cloned());
            let draft = self.draft_part(drafts, &holder)?;
            if let (Some(gone), Some(stays)) = (gone, stays) {
                for r in &mut draft.rels {
                    if r.kind.ends_with("/theme") && r.target == Target::Part(gone.clone()) {
                        r.target = Target::Part(stays.clone());
                    }
                }
            }
        }
        Ok(())
    }

    fn rename(&mut self, drafts: &mut Drafts, page: u32, name: &str) -> Result<(), PptxError> {
        let part = self.page(page, None)?;
        let is_master = self.deck.design.get(&page).is_some_and(|(_, m)| *m);
        if is_master {
            // A master goes by its theme's name.
            let theme = self.theme_of(page)?;
            let doc = &mut self.draft_part(drafts, &theme)?.doc;
            let top = doc.root();
            doc.set_attr(top, plain("name"), name)?;
            return Ok(());
        }
        set_name(&mut self.draft_part(drafts, &part)?.doc, name)
    }

    fn add_placeholder(
        &mut self,
        drafts: &mut Drafts,
        page: u32,
        kind: &str,
        place: [f64; 4],
    ) -> Result<(), PptxError> {
        let name = self.page(page, None)?;
        let is_master = self.deck.design.get(&page).is_some_and(|(_, m)| *m);
        let held: &[&str] = if is_master { &ON_MASTERS } else { &ON_LAYOUTS };
        if !held.contains(&kind) {
            return Err(PptxError::BadValue(format!("placeholder type {kind}")));
        }
        let fits = place.iter().all(|v| v.is_finite() && v.abs() < 100_000.0)
            && place[2] > 0.0
            && place[3] > 0.0;
        if !fits {
            return Err(PptxError::BadValue("a placeholder's place".to_owned()));
        }
        // Indices tell placeholders apart through the master and its
        // layouts, so a new one is past them all.
        let part = self.deck.part(&name)?;
        let master = if is_master {
            name.clone()
        } else {
            part.of_kind("/slideMaster")
                .ok_or(PptxError::BadPosition)?
                .clone()
        };
        let master = self.deck.part(&master)?;
        let layouts = entries(&master, "sldLayoutIdLst")
            .into_iter()
            .filter_map(|(_, _, l)| self.deck.part(&l).ok());
        let highest = std::iter::once(master.clone())
            .chain(layouts)
            .flat_map(|p| top_shapes(&p.doc))
            .filter_map(|s| s.placeholder.map(|p| p.index))
            .max()
            .unwrap_or(0);
        let one = matches!(kind, "title" | "dt" | "ftr" | "sldNum");
        if one
            && top_shapes(&part.doc)
                .iter()
                .any(|s| s.placeholder.as_ref().is_some_and(|p| p.kind == kind))
        {
            return Err(PptxError::BadValue(format!("a second {kind} placeholder")));
        }
        let (called, prompt) = match kind {
            "title" => ("Title", "Click to edit title style"),
            "body" => ("Text Placeholder", "Click to edit text styles"),
            "pic" => ("Picture Placeholder", "Picture"),
            "chart" => ("Chart Placeholder", "Chart"),
            "tbl" => ("Table Placeholder", "Table"),
            "dgm" => ("SmartArt Placeholder", "SmartArt"),
            "media" => ("Media Placeholder", "Media"),
            "dt" => ("Date Placeholder", ""),
            "ftr" => ("Footer Placeholder", ""),
            "sldNum" => ("Slide Number Placeholder", ""),
            _ => ("Content Placeholder", "Click to edit text styles"),
        };
        let attributes = match kind {
            "title" => " type=\"title\"".to_owned(),
            // Content is the type by default.
            "obj" => format!(" idx=\"{}\"", free_index(highest)),
            _ => format!(" type=\"{kind}\" idx=\"{}\"", free_index(highest)),
        };
        let run = if prompt.is_empty() {
            String::new()
        } else {
            format!("<a:r><a:t>{prompt}</a:t></a:r>")
        };
        let [x, y, width, height] = place.map(|v| (v * EMU).round() as i64);
        let doc = &mut self.draft_part(drafts, &name)?.doc;
        let id = greatest_id(doc).saturating_add(1);
        let tree = shapes::tree(doc).ok_or(PptxError::BadPosition)?;
        let at = before(doc, tree, &["extLst"]);
        graft(
            doc,
            tree,
            at,
            &format!(
                "<p:sp><p:nvSpPr><p:cNvPr id=\"{id}\" name=\"{called} {id}\"/><p:cNvSpPr><a:spLocks noGrp=\"1\"/></p:cNvSpPr>\
                 <p:nvPr><p:ph{attributes}/></p:nvPr></p:nvSpPr><p:spPr><a:xfrm><a:off x=\"{x}\" y=\"{y}\"/><a:ext cx=\"{width}\" cy=\"{height}\"/></a:xfrm></p:spPr>\
                 <p:txBody><a:bodyPr/><a:lstStyle/><a:p>{run}</a:p></p:txBody></p:sp>"
            ),
        )?;
        Ok(())
    }

    fn theme_colours(
        &mut self,
        drafts: &mut Drafts,
        master: u32,
        colours: &BTreeMap<String, String>,
    ) -> Result<(), PptxError> {
        for (slot, rgb) in colours {
            let hex = rgb.len() == 6 && rgb.bytes().all(|b| b.is_ascii_hexdigit());
            if !SLOTS.contains(&slot.as_str()) || !hex {
                return Err(PptxError::BadValue(format!("theme colour {slot} {rgb}")));
            }
        }
        let theme = self.theme_of(master)?;
        let doc = &mut self.draft_part(drafts, &theme)?.doc;
        let held = scheme(doc, "clrScheme")
            .ok_or_else(|| PptxError::Unsupported("a theme without colours".to_owned()))?;
        for (slot, rgb) in colours {
            let text = format!(
                "<a:{slot}><a:srgbClr val=\"{}\"/></a:{slot}>",
                rgb.to_ascii_uppercase()
            );
            swap(doc, held, slot, |doc, at| {
                graft(doc, held, at, &text).map(|_| ())
            })?;
        }
        Ok(())
    }

    fn theme_fonts(
        &mut self,
        drafts: &mut Drafts,
        master: u32,
        faces: [(&str, Option<&str>); 2],
    ) -> Result<(), PptxError> {
        let theme = self.theme_of(master)?;
        let doc = &mut self.draft_part(drafts, &theme)?.doc;
        for (font, typeface) in faces {
            let Some(typeface) = typeface else {
                continue;
            };
            if typeface.is_empty() || typeface.chars().any(char::is_control) {
                return Err(PptxError::BadValue("a font name".to_owned()));
            }
            let held = face(doc, font)
                .ok_or_else(|| PptxError::Unsupported("a theme without fonts".to_owned()))?;
            for gone in ["panose", "pitchFamily", "charset"] {
                doc.remove_attr(held, None, gone);
            }
            doc.set_attr(held, plain("typeface"), typeface)?;
        }
        Ok(())
    }

    /// Puts a theme's colours, fonts and formats in a master's theme.
    fn apply_given(
        &mut self,
        drafts: &mut Drafts,
        master: u32,
        given: &Given,
    ) -> Result<(), PptxError> {
        let from = &given.theme.doc;
        // What is given must read as a theme before any of it is taken.
        Theme::read(from)?;
        let theme = self.theme_of(master)?;
        let doc = &mut self.draft_part(drafts, &theme)?.doc;
        let elements = xml::a_child(doc, doc.root(), "themeElements")
            .ok_or_else(|| PptxError::Unsupported("a theme without elements".to_owned()))?;
        // What is copied takes the namespaces of the theme it goes into.
        let rewritten = xml::in_form(from, xml::is_strict(doc))?;
        let from = rewritten.as_ref().unwrap_or(from);
        let mut schemes = vec!["clrScheme", "fontScheme"];
        // Formats may name pictures of the theme they come from.
        let pictured = !given.theme.rels.is_empty();
        if !pictured {
            schemes.push("fmtScheme");
        }
        for name in schemes {
            let node = scheme(from, name)
                .ok_or_else(|| PptxError::BadValue(format!("a theme without {name}")))?;
            swap(doc, elements, name, |doc, at| {
                let copy = doc.import(from, node);
                Ok(doc.insert(elements, at, copy)?)
            })?;
        }
        if let Some(name) = xml::attr(from, from.root(), "name") {
            let name = name.to_owned();
            let top = doc.root();
            doc.set_attr(top, plain("name"), &name)?;
        }
        if let Some(map) = &given.map {
            let name = self.page(master, Some(true))?;
            let doc = &mut self.draft_part(drafts, &name)?.doc;
            if let Some(held) = xml::child(doc, doc.root(), "clrMap") {
                for (key, value) in map {
                    if let Some(key) = new::MAP_NAMES.iter().find(|n| *n == key) {
                        if !SLOTS.contains(&value.as_str()) {
                            return Err(PptxError::BadValue(format!("a colour map to {value}")));
                        }
                        doc.set_attr(held, plain(key), value)?;
                    }
                }
            }
        }
        if pictured {
            let first = self.deck.slides().next().map(|s| s.id);
            if let Some(slide) = first {
                self.deck.report(
                    slide,
                    "the applied theme's fills and lines use pictures and were left out".to_owned(),
                );
            }
        }
        Ok(())
    }

    fn own_theme(&self, name: &str) -> Result<Given, PptxError> {
        let theme = new::themes()
            .iter()
            .find(|t| t.name == name)
            .ok_or_else(|| PptxError::BadValue(format!("theme {name}")))?;
        let part = PartName::new("/ppt/theme/theme1.xml")?;
        let doc = xml::parse(
            &part,
            new::theme_part(theme).as_bytes(),
            &self.deck.options.limits,
        )?;
        Ok(Given {
            theme: Part {
                name: part,
                doc,
                rels: Vec::new(),
            },
            map: Some(
                new::colour_map(theme.dark)
                    .into_iter()
                    .map(|(k, v)| (k.to_owned(), v.to_owned()))
                    .collect(),
            ),
        })
    }

    fn file_theme(&self, path: &std::path::Path) -> Result<Given, PptxError> {
        let limits = &self.deck.options.limits;
        let package = Package::open(path, limits, &NoProgress)?;
        let target = |rels: &[Relationship], kind: &str| {
            rels.iter()
                .filter(|r| r.kind.ends_with(kind))
                .find_map(|r| match &r.target {
                    Target::Part(p) => Some(p.clone()),
                    Target::External(_) | Target::Broken(_) => None,
                })
        };
        let none = || PptxError::BadValue("the file holds no theme".to_owned());
        let root = package.relationships(None)?;
        let main = target(&root, "/officeDocument").ok_or_else(none)?;
        let main = load(&package, &main, limits)?;
        // A deck's first master says the theme; a theme file names it from
        // its theme manager.
        let master = target(&main.rels, "/slideMaster")
            .map(|name| load(&package, &name, limits))
            .transpose()?;
        let (theme, map) = match &master {
            Some(master) => {
                let map = xml::child(&master.doc, master.doc.root(), "clrMap").map(|held| {
                    new::MAP_NAMES
                        .iter()
                        .filter_map(|&n| {
                            Some((n.to_owned(), xml::attr(&master.doc, held, n)?.to_owned()))
                        })
                        .collect()
                });
                (target(&master.rels, "/theme"), map)
            }
            None => (target(&main.rels, "/theme"), None),
        };
        Ok(Given {
            theme: load(&package, &theme.ok_or_else(none)?, limits)?,
            map,
        })
    }

    pub(super) fn draft_design(
        &mut self,
        op: &DesignOp,
        drafts: &mut Drafts,
        changed: &mut Changed,
    ) -> Result<(), PptxError> {
        changed.design = true;
        match op {
            DesignOp::SetColours { master, colours } => {
                self.theme_colours(drafts, *master, colours)
            }
            DesignOp::SetFonts {
                master,
                heading,
                body,
            } => self.theme_fonts(
                drafts,
                *master,
                [
                    ("majorFont", heading.as_deref()),
                    ("minorFont", body.as_deref()),
                ],
            ),
            DesignOp::ApplyTheme { master, name } => {
                let given = self.own_theme(name)?;
                self.apply_given(drafts, *master, &given)
            }
            DesignOp::ApplyThemeFile { master, path } => {
                let given = self.file_theme(path)?;
                self.apply_given(drafts, *master, &given)
            }
            DesignOp::AddLayout { master, name, like } => {
                self.add_layout(drafts, *master, name, *like)
            }
            DesignOp::AddMaster { like } => self.add_master(drafts, *like),
            DesignOp::Delete { page } => self.delete_page(drafts, *page),
            DesignOp::Rename { page, name } => self.rename(drafts, *page, name),
            DesignOp::AddPlaceholder {
                page,
                kind,
                x,
                y,
                width,
                height,
            } => self.add_placeholder(drafts, *page, kind, [*x, *y, *width, *height]),
        }
    }
}

fn plain(local: &str) -> kernkraft_opc::Name<'_> {
    kernkraft_opc::Name {
        namespace: None,
        prefix: "",
        local,
    }
}

fn set_name(doc: &mut XmlDoc, name: &str) -> Result<(), PptxError> {
    if name.chars().any(char::is_control) {
        return Err(PptxError::BadValue("a name".to_owned()));
    }
    let held = xml::child(doc, doc.root(), "cSld").ok_or(PptxError::BadPosition)?;
    doc.set_attr(held, plain("name"), name)?;
    Ok(())
}
