// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Changing SmartArt on a slide (ECMA-376 Part 1, 21.4). The data part is
//! edited, and the drawing PowerPoint keeps of the diagram (MS-ODRAWXML) is
//! laid out again from the definition and stored as a new part, so that undo
//! finds the old one where it was.

use kernkraft_diagram::edit::{self, Definitions, Draft, Item, Place};
use kernkraft_diagram::library::{self, Category, KernLayout};
use kernkraft_diagram::looks::{self, ColourSet, QuickStyle};
use kernkraft_diagram::LayoutDefinition;
use kernkraft_drawing::Frame;
use kernkraft_opc::{Name, NodeId, PartName, Target, XmlDoc};
use serde::Serialize;

use super::{Changed, Drafts, EditSession};
use crate::deck::{Part, SlideId};
use crate::draw::DiagramParts;
use crate::shapes::{self, ShapeKind};
use crate::xml;
use crate::{Deck, PptxError};

/// The relationship type of a stored drawing (MS-ODRAWXML).
const DRAWING_KIND: &str = "http://schemas.microsoft.com/office/2007/relationships/diagramDrawing";
const DRAWING_CONTENT: &str = "application/vnd.ms-office.drawingml.diagramDrawing+xml";
const DRAWING_NAME: &str = "/ppt/diagrams/drawing1.xml";
/// The namespaces of a diagram's frame, transitional and strict.
const DIAGRAM: [&str; 2] = [
    "http://schemas.openxmlformats.org/drawingml/2006/diagram",
    "http://purl.oclc.org/ooxml/drawingml/diagram",
];
/// What the colour sets and styles Kern writes are named by.
const OWN: &str = "urn:kern:";

/// One of a diagram's four parts.
struct Kind {
    /// The attribute of `relIds` that names it.
    attribute: &'static str,
    relationship: &'static str,
    content: &'static str,
    name: &'static str,
}

const DATA: Kind = Kind {
    attribute: "dm",
    relationship: "diagramData",
    content: "application/vnd.openxmlformats-officedocument.drawingml.diagramData+xml",
    name: "/ppt/diagrams/data1.xml",
};
const LAYOUT: Kind = Kind {
    attribute: "lo",
    relationship: "diagramLayout",
    content: "application/vnd.openxmlformats-officedocument.drawingml.diagramLayout+xml",
    name: "/ppt/diagrams/layout1.xml",
};
const STYLE: Kind = Kind {
    attribute: "qs",
    relationship: "diagramQuickStyle",
    content: "application/vnd.openxmlformats-officedocument.drawingml.diagramStyle+xml",
    name: "/ppt/diagrams/quickStyle1.xml",
};
const COLOURS: Kind = Kind {
    attribute: "cs",
    relationship: "diagramColors",
    content: "application/vnd.openxmlformats-officedocument.drawingml.diagramColors+xml",
    name: "/ppt/diagrams/colors1.xml",
};
/// The category a data model names for Kern's styles.
const STYLE_CATEGORY: &str = "simple";

/// A layout a new diagram can take, or one can be changed to.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GalleryLayout {
    pub id: String,
    pub name: &'static str,
    pub category: Category,
}

/// A colour set or quick style.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GalleryLook {
    pub id: String,
    pub name: &'static str,
}

/// Kern's layouts, colour sets and quick styles, as an app offers them.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DiagramGallery {
    pub layouts: Vec<GalleryLayout>,
    pub colours: Vec<GalleryLook>,
    pub styles: Vec<GalleryLook>,
}

pub fn diagram_gallery() -> DiagramGallery {
    let look = |id: String, name| GalleryLook { id, name };
    DiagramGallery {
        layouts: library::LAYOUTS
            .iter()
            .map(|l| GalleryLayout {
                id: l.id(),
                name: l.name,
                category: l.category,
            })
            .collect(),
        colours: looks::COLOUR_SETS
            .iter()
            .map(|c| look(c.id(), c.name))
            .collect(),
        styles: looks::STYLES.iter().map(|s| look(s.id(), s.name)).collect(),
    }
}

fn own_layout(id: &str) -> Result<&'static KernLayout, PptxError> {
    library::find(id).ok_or_else(|| PptxError::BadValue(format!("diagram layout {id}")))
}

fn own_colours(id: &str) -> Result<&'static ColourSet, PptxError> {
    looks::colour_set(id).ok_or_else(|| PptxError::BadValue(format!("diagram colours {id}")))
}

fn own_style(id: &str) -> Result<&'static QuickStyle, PptxError> {
    looks::quick_style(id).ok_or_else(|| PptxError::BadValue(format!("diagram style {id}")))
}

/// The items a new diagram of a kind starts with.
fn sample(category: Category) -> Vec<Draft> {
    let item = |number: usize| Draft {
        text: format!("Item {number}"),
        children: Vec::new(),
    };
    match category {
        Category::Hierarchy => vec![Draft {
            children: vec![item(2), item(3)],
            ..item(1)
        }],
        Category::Matrix => (1..=4).map(item).collect(),
        _ => (1..=3).map(item).collect(),
    }
}

/// A new diagram's parts, ready for its frame on a slide.
pub(super) struct MadeDiagram {
    /// The relationship ids of its data, layout, style and colours.
    ids: [String; 4],
}

impl MadeDiagram {
    /// The relationship id of the data part.
    pub(super) fn data_id(&self) -> &str {
        &self.ids[0]
    }

    /// The frame's XML, with no place yet.
    pub(super) fn frame(&self, id: u32, name: &str, strict: bool) -> String {
        let diagram = DIAGRAM[usize::from(strict)];
        let [data, layout, style, colours] = &self.ids;
        format!(
            "<p:graphicFrame><p:nvGraphicFramePr><p:cNvPr id=\"{id}\" name=\"{name}\"/>\
             <p:cNvGraphicFramePr/><p:nvPr/></p:nvGraphicFramePr><p:xfrm/><a:graphic>\
             <a:graphicData uri=\"{diagram}\"><dgm:relIds xmlns:dgm=\"{diagram}\" r:dm=\"{data}\" \
             r:lo=\"{layout}\" r:qs=\"{style}\" r:cs=\"{colours}\"/></a:graphicData></a:graphic></p:graphicFrame>"
        )
    }
}

/// An edit of one diagram. Items are named by the ids [`EditSession::diagram`]
/// gives.
#[derive(Debug, Clone, serde::Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum DiagramOp {
    /// A new item after, before or below `near`, or last of the top items.
    AddPoint {
        near: Option<String>,
        place: Place,
        text: String,
    },
    /// Takes an item out; its own items take its place.
    RemovePoint {
        point: String,
    },
    /// Moves an item up a level, after the one it was below.
    Promote {
        point: String,
    },
    /// Moves an item down a level, below the one before it.
    Demote {
        point: String,
    },
    /// Moves an item `by` places among those beside it.
    MovePoint {
        point: String,
        by: i32,
    },
    SetText {
        point: String,
        text: String,
    },
    /// Gives an item of a picture layout its picture: a PNG, JPEG, GIF, BMP
    /// or TIFF, kept as it is.
    #[serde(skip)]
    SetPicture {
        point: String,
        data: std::sync::Arc<[u8]>,
    },
    /// Turns the diagram from left to right to right to left, or back.
    Reverse,
    /// Draws it with another of Kern's layouts.
    SetLayout {
        layout: String,
    },
    /// Colours it with another of Kern's colour sets.
    SetColours {
        colours: String,
    },
    /// Gives it another of Kern's quick styles.
    SetStyle {
        style: String,
    },
    /// Turns the diagram into a group of the shapes it shows.
    ToShapes,
    /// Turns a shape's paragraphs into a diagram of Kern's layout `layout`,
    /// their levels as the items' levels.
    FromText {
        layout: String,
    },
}

impl DiagramOp {
    pub(super) fn name(&self) -> &'static str {
        match self {
            DiagramOp::AddPoint { .. } => "addDiagramItem",
            DiagramOp::RemovePoint { .. } => "removeDiagramItem",
            DiagramOp::Promote { .. } => "promoteDiagramItem",
            DiagramOp::Demote { .. } => "demoteDiagramItem",
            DiagramOp::MovePoint { .. } => "moveDiagramItem",
            DiagramOp::SetText { .. } => "diagramText",
            DiagramOp::Reverse => "reverseDiagram",
            DiagramOp::SetPicture { .. } => "diagramPicture",
            DiagramOp::SetLayout { .. } => "diagramLayout",
            DiagramOp::SetColours { .. } => "diagramColours",
            DiagramOp::SetStyle { .. } => "diagramStyle",
            DiagramOp::ToShapes => "diagramToShapes",
            DiagramOp::FromText { .. } => "textToDiagram",
        }
    }
}

/// A diagram as its text pane and menus show it.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DiagramData {
    /// The `uniqueId` of the layout definition.
    pub layout: String,
    pub colours: Option<String>,
    pub style: Option<String>,
    /// Whether it runs right to left.
    pub reversed: bool,
    pub items: Vec<Item>,
}

/// The parts of one diagram on a slide.
pub(super) struct OnSlide {
    pub top: u32,
    pub size: Frame,
    pub data: PartName,
    pub layout: PartName,
    pub style: Option<PartName>,
    pub colours: Option<PartName>,
}

/// The `relIds` element of the diagram frame `shape`.
fn rel_ids(doc: &XmlDoc, shape: u32) -> Result<NodeId, PptxError> {
    let tree = shapes::tree(doc).ok_or(PptxError::NoShape(shape))?;
    let (node, _) = shapes::find_shown(doc, tree, shape).ok_or(PptxError::NoShape(shape))?;
    xml::a_child(doc, node, "graphic")
        .and_then(|g| xml::a_child(doc, g, "graphicData"))
        .and_then(|d| doc.children(d).find(|&c| xml::local(doc, c) == "relIds"))
        .ok_or_else(|| PptxError::Unsupported("a shape that is not a diagram".to_owned()))
}

/// The diagram the frame `shape` of `slide` shows.
pub(super) fn diagram_of(slide: &Part, shape: u32) -> Result<OnSlide, PptxError> {
    let doc = &slide.doc;
    let tree = shapes::tree(doc).ok_or(PptxError::NoShape(shape))?;
    let (node, top) = shapes::find_shown(doc, tree, shape).ok_or(PptxError::NoShape(shape))?;
    let not = || PptxError::Unsupported("a shape that is not a diagram".to_owned());
    let ids = rel_ids(doc, shape)?;
    let target = |name: &str| {
        xml::related(doc, ids, name)
            .and_then(|id| slide.target(id))
            .cloned()
    };
    let size = xml::child(doc, node, "xfrm")
        .and_then(|x| shapes::frame(doc, x))
        .ok_or_else(|| PptxError::Unsupported("a diagram with no size".to_owned()))?;
    Ok(OnSlide {
        top,
        size,
        data: target("dm").ok_or_else(not)?,
        layout: target("lo")
            .ok_or_else(|| PptxError::Unsupported("a diagram with no layout".to_owned()))?,
        style: target("qs"),
        colours: target("cs"),
    })
}

pub(super) fn refused(error: kernkraft_diagram::DiagramError) -> PptxError {
    PptxError::Unsupported(format!("SmartArt: {error}"))
}

/// The diagrams of a slide with the size of each, those in groups included.
pub(super) fn sizes(slide: &Part) -> Vec<(u32, (f64, f64))> {
    fn walk(slide: &Part, tree: NodeId, out: &mut Vec<(u32, (f64, f64))>) {
        for shape in shapes::children(&slide.doc, tree) {
            match shape.kind {
                ShapeKind::Group => walk(slide, shape.node, out),
                ShapeKind::Frame => {
                    if let Ok(on) = diagram_of(slide, shape.id) {
                        out.push((shape.id, (on.size.rect.width, on.size.rect.height)));
                    }
                }
                _ => {}
            }
        }
    }
    let mut out = Vec::new();
    if let Some(tree) = shapes::tree(&slide.doc) {
        walk(slide, tree, &mut out);
    }
    out
}

impl EditSession {
    /// Lays out anew each diagram of `slide` whose size is no longer that in
    /// `before`. One that cannot be laid out keeps its drawing, which is
    /// reported.
    pub(super) fn redraw_resized(
        &mut self,
        drafts: &mut Drafts,
        slide: SlideId,
        before: &[(u32, (f64, f64))],
    ) -> Result<(), PptxError> {
        for (shape, size) in sizes(self.drafted(drafts, slide)?) {
            if before.iter().any(|&(id, was)| id == shape && was != size) {
                match self.redraw_diagram(drafts, slide, shape) {
                    Err(PptxError::Unsupported(why)) => self.deck.report(slide, why),
                    other => other?,
                }
            }
        }
        Ok(())
    }

    /// The layout definition of `name`.
    fn definition(&self, name: &PartName) -> Result<LayoutDefinition, PptxError> {
        LayoutDefinition::read(&self.deck.part(name)?.doc).map_err(refused)
    }

    /// The items and looks of the diagram `shape` of `slide`.
    pub fn diagram(&self, slide: SlideId, shape: u32) -> Result<DiagramData, PptxError> {
        let part = self.deck.part(self.deck.slide_part(slide)?)?;
        let on = diagram_of(&part, shape)?;
        let data = self.deck.part(&on.data)?;
        let layout = self.definition(&on.layout)?;
        let named = edit::definitions(&data.doc).map_err(refused)?;
        Ok(DiagramData {
            layout: layout.id.clone(),
            colours: named.colours.map(|c| c.0),
            style: named.style.map(|s| s.0),
            reversed: edit::is_reversed(&data.doc, layout.root_name()).map_err(refused)?,
            items: edit::outline(&data.doc).map_err(refused)?,
        })
    }

    pub(super) fn draft_diagram(
        &mut self,
        slide: SlideId,
        shape: u32,
        op: &DiagramOp,
        drafts: &mut Drafts,
        changed: &mut Changed,
    ) -> Result<(), PptxError> {
        match op {
            DiagramOp::ToShapes => return self.turn_into_shapes(drafts, changed, slide, shape),
            DiagramOp::FromText { layout } => {
                return self.make_from_text(drafts, changed, slide, shape, own_layout(layout)?);
            }
            _ => {}
        }
        let on = diagram_of(self.drafted(drafts, slide)?, shape)?;
        match op {
            DiagramOp::SetLayout { layout } => {
                self.set_layout(drafts, slide, shape, own_layout(layout)?)?;
            }
            DiagramOp::SetColours { colours } => {
                self.set_colours(drafts, slide, shape, own_colours(colours)?)?;
            }
            DiagramOp::SetStyle { style } => {
                self.set_style(drafts, slide, shape, own_style(style)?)?;
            }
            DiagramOp::SetPicture { point, data } => {
                self.set_item_picture(drafts, &on, point, data)?;
            }
            _ => {
                self.change_data(drafts, &on, op)?;
                // An edit that changes nothing leaves the stored drawing alone.
                let (before, draft) = drafts
                    .parts
                    .get(&on.data)
                    .ok_or_else(|| PptxError::Unsupported(on.data.as_str().to_owned()))?;
                if before.doc.to_bytes() == draft.doc.to_bytes() {
                    return Ok(());
                }
            }
        }
        self.redraw_diagram(drafts, slide, shape)?;
        changed.layer(slide, Deck::layer_of(on.top));
        Ok(())
    }

    /// Keeps the picture, relates the data part to it and puts it on the
    /// item.
    fn set_item_picture(
        &mut self,
        drafts: &mut Drafts,
        on: &OnSlide,
        point: &str,
        picture: &[u8],
    ) -> Result<(), PptxError> {
        let layout = self.deck.part(&on.layout)?;
        let Some(node) = edit::picture_nodes(&layout.doc).into_iter().next() else {
            return Err(PptxError::Unsupported(
                "a layout with no place for pictures".to_owned(),
            ));
        };
        let media = self.keep_picture(picture)?;
        let data = self.draft_part(drafts, &on.data)?;
        let base = super::RELATIONSHIPS[usize::from(xml::is_strict(&data.doc))];
        let id = super::relate(data, format!("{base}/image"), Target::Part(media));
        let mut new_id = super::guid;
        edit::set_picture(&mut data.doc, point, &node, &id, &mut new_id).map_err(refused)
    }

    /// Does an edit of the data part's items.
    fn change_data(
        &mut self,
        drafts: &mut Drafts,
        on: &OnSlide,
        op: &DiagramOp,
    ) -> Result<(), PptxError> {
        let layout = self.definition(&on.layout)?;
        let data = &mut self.draft_part(drafts, &on.data)?.doc;
        let mut new_id = super::guid;
        let made = match op {
            DiagramOp::AddPoint { near, place, text } => {
                edit::add(data, near.as_deref(), *place, text, &mut new_id).map(|_| ())
            }
            DiagramOp::RemovePoint { point } => edit::remove(data, point),
            DiagramOp::Promote { point } => edit::promote(data, point),
            DiagramOp::Demote { point } => edit::demote(data, point),
            DiagramOp::MovePoint { point, by } => edit::move_by(data, point, *by),
            DiagramOp::SetText { point, text } => edit::set_text(data, point, text),
            DiagramOp::Reverse => {
                edit::is_reversed(data, layout.root_name()).and_then(|reversed| {
                    edit::set_reversed(data, !reversed, layout.root_name(), &layout.id, &mut new_id)
                })
            }
            DiagramOp::SetLayout { .. }
            | DiagramOp::SetPicture { .. }
            | DiagramOp::SetColours { .. }
            | DiagramOp::SetStyle { .. }
            | DiagramOp::ToShapes
            | DiagramOp::FromText { .. } => Ok(()),
        };
        made.map_err(refused)
    }

    /// Writes `bytes` as a new part of a diagram and relates the slide's
    /// draft to it, giving the relationship's id.
    fn new_part(
        &mut self,
        drafts: &mut Drafts,
        slide: SlideId,
        kind: &Kind,
        bytes: Vec<u8>,
    ) -> Result<(PartName, String), PptxError> {
        let name = self.deck.free_name(kind.name)?;
        self.deck
            .package
            .set_part(name.clone(), kind.content, bytes)?;
        let draft = self.drafted(drafts, slide)?;
        let base = super::RELATIONSHIPS[usize::from(xml::is_strict(&draft.doc))];
        let relationship = format!("{base}/{}", kind.relationship);
        let id = super::relate(draft, relationship, Target::Part(name.clone()));
        Ok((name, id))
    }

    /// Makes the frame `shape` name a new part holding `bytes`.
    fn replace_part(
        &mut self,
        drafts: &mut Drafts,
        slide: SlideId,
        shape: u32,
        kind: &Kind,
        bytes: Vec<u8>,
    ) -> Result<(), PptxError> {
        let (_, id) = self.new_part(drafts, slide, kind, bytes)?;
        let draft = self.drafted(drafts, slide)?;
        let strict = xml::is_strict(&draft.doc);
        let namespace = super::RELATIONSHIPS[usize::from(strict)];
        let ids = rel_ids(&draft.doc, shape)?;
        draft.doc.set_attr(
            ids,
            Name {
                namespace: Some(namespace),
                prefix: "r",
                local: kind.attribute,
            },
            &id,
        )?;
        Ok(())
    }

    fn name_definitions(
        &mut self,
        drafts: &mut Drafts,
        data: &PartName,
        named: &Definitions,
    ) -> Result<(), PptxError> {
        let data = &mut self.draft_part(drafts, data)?.doc;
        edit::set_definitions(data, named).map_err(refused)
    }

    fn set_colours(
        &mut self,
        drafts: &mut Drafts,
        slide: SlideId,
        shape: u32,
        set: &ColourSet,
    ) -> Result<(), PptxError> {
        let on = diagram_of(self.drafted(drafts, slide)?, shape)?;
        let layout = self.deck.part(&on.layout)?;
        let strict = xml::is_strict(&self.drafted(drafts, slide)?.doc);
        let bytes = looks::colours_for(set, &layout.doc, strict);
        self.replace_part(drafts, slide, shape, &COLOURS, bytes)?;
        let named = Definitions {
            colours: Some((set.id(), set.key.to_owned())),
            ..Definitions::default()
        };
        self.name_definitions(drafts, &on.data, &named)
    }

    fn set_style(
        &mut self,
        drafts: &mut Drafts,
        slide: SlideId,
        shape: u32,
        style: &QuickStyle,
    ) -> Result<(), PptxError> {
        let on = diagram_of(self.drafted(drafts, slide)?, shape)?;
        let layout = self.deck.part(&on.layout)?;
        let strict = xml::is_strict(&self.drafted(drafts, slide)?.doc);
        let bytes = looks::style_for(style, &layout.doc, strict);
        self.replace_part(drafts, slide, shape, &STYLE, bytes)?;
        let named = Definitions {
            style: Some((style.id(), STYLE_CATEGORY.to_owned())),
            ..Definitions::default()
        };
        self.name_definitions(drafts, &on.data, &named)
    }

    fn set_layout(
        &mut self,
        drafts: &mut Drafts,
        slide: SlideId,
        shape: u32,
        chosen: &KernLayout,
    ) -> Result<(), PptxError> {
        let on = diagram_of(self.drafted(drafts, slide)?, shape)?;
        let old = self.definition(&on.layout)?;
        let strict = xml::is_strict(&self.drafted(drafts, slide)?.doc);
        self.replace_part(drafts, slide, shape, &LAYOUT, chosen.definition(strict))?;
        let layout = self.definition(&diagram_of(self.drafted(drafts, slide)?, shape)?.layout)?;
        // What the user changed of the old layout's shapes belongs to them;
        // the direction stays.
        let data = &mut self.draft_part(drafts, &on.data)?.doc;
        let reversed = edit::is_reversed(data, old.root_name()).map_err(refused)?;
        edit::drop_presentation(data).map_err(refused)?;
        let mut new_id = super::guid;
        edit::set_reversed(data, reversed, layout.root_name(), &layout.id, &mut new_id)
            .map_err(refused)?;
        let named = edit::definitions(data).map_err(refused)?;
        edit::set_definitions(
            data,
            &Definitions {
                layout: Some((chosen.id(), chosen.category.name().to_owned())),
                ..Definitions::default()
            },
        )
        .map_err(refused)?;
        // Kern's colours and styles are written for one layout's labels.
        let own = |named: &Option<(String, String)>| {
            named
                .as_ref()
                .filter(|n| n.0.starts_with(OWN))
                .map(|n| n.0.clone())
        };
        if let Some(colours) = own(&named.colours) {
            self.set_colours(drafts, slide, shape, own_colours(&colours)?)?;
        }
        if let Some(style) = own(&named.style) {
            self.set_style(drafts, slide, shape, own_style(&style)?)?;
        }
        Ok(())
    }

    /// Adds the parts of a new diagram of `chosen` holding `items`, related
    /// to the slide's draft, without its frame or its drawing.
    pub(super) fn new_diagram(
        &mut self,
        drafts: &mut Drafts,
        slide: SlideId,
        chosen: &KernLayout,
        items: &[Draft],
    ) -> Result<MadeDiagram, PptxError> {
        let strict = xml::is_strict(&self.drafted(drafts, slide)?.doc);
        let (colours, style) = (&looks::COLOUR_SETS[0], &looks::STYLES[0]);
        let named = Definitions {
            layout: Some((chosen.id(), chosen.category.name().to_owned())),
            style: Some((style.id(), STYLE_CATEGORY.to_owned())),
            colours: Some((colours.id(), colours.key.to_owned())),
        };
        let mut new_id = super::guid;
        let data = edit::new_data(items, &named, strict, &mut new_id).map_err(refused)?;
        let definition = chosen.definition(strict);
        let read = XmlDoc::parse(definition.clone().into(), &self.deck.options.limits)?;
        let style = looks::style_for(style, &read, strict);
        let colours = looks::colours_for(colours, &read, strict);
        let parts = [
            (&DATA, data),
            (&LAYOUT, definition),
            (&STYLE, style),
            (&COLOURS, colours),
        ];
        let mut ids: [String; 4] = Default::default();
        for (slot, (kind, bytes)) in ids.iter_mut().zip(parts) {
            *slot = self.new_part(drafts, slide, kind, bytes)?.1;
        }
        Ok(MadeDiagram { ids })
    }

    /// The parts of a new diagram as an app inserts one, with sample items.
    pub(super) fn sample_diagram(
        &mut self,
        drafts: &mut Drafts,
        slide: SlideId,
        layout: &str,
    ) -> Result<MadeDiagram, PptxError> {
        let chosen = own_layout(layout)?;
        self.new_diagram(drafts, slide, chosen, &sample(chosen.category))
    }

    /// Whether a data part of `slide` other than `own` names the drawing `id`.
    fn drawing_is_anothers(
        &mut self,
        drafts: &mut Drafts,
        slide: SlideId,
        own: &PartName,
        id: &str,
    ) -> Result<bool, PptxError> {
        let others: Vec<PartName> = self
            .drafted(drafts, slide)?
            .rels
            .iter()
            .filter(|r| r.kind.ends_with("/diagramData"))
            .filter_map(|r| match &r.target {
                Target::Part(name) if name != own => Some(name.clone()),
                _ => None,
            })
            .collect();
        for name in others {
            let data = self.draft_part(drafts, &name)?;
            if edit::drawing(&data.doc) == Some(id) {
                return Ok(true);
            }
        }
        Ok(false)
    }

    /// Lays the diagram `shape` of `slide` out as its drafts stand and makes
    /// that its stored drawing.
    pub(super) fn redraw_diagram(
        &mut self,
        drafts: &mut Drafts,
        slide: SlideId,
        shape: u32,
    ) -> Result<(), PptxError> {
        let on = diagram_of(self.drafted(drafts, slide)?, shape)?;
        let model = Part::clone(self.draft_part(drafts, &on.data)?);
        let parts = DiagramParts {
            layout: &on.layout,
            style: on.style.as_ref(),
            colours: on.colours.as_ref(),
        };
        let drawn = self
            .deck
            .lay_out_diagram(slide, &model, &parts, on.size)?
            .map_err(refused)?;
        let named = edit::drawing(&model.doc).map(str::to_owned);
        let old = named.as_deref().and_then(|id| {
            let slide = self.drafted(drafts, slide).ok()?;
            slide.target(id).cloned()
        });
        let like = old.as_ref().map_or(DRAWING_NAME, PartName::as_str);
        let new = self.deck.free_name(like)?;
        self.deck
            .package
            .set_part(new.clone(), DRAWING_CONTENT, drawn.doc.to_bytes())?;
        self.deck
            .package
            .set_relationships(Some(&new), &drawn.rels)?;
        // The id is taken over only where it is a drawing no other diagram of
        // the slide calls its own.
        let named = match named {
            Some(id) if !self.drawing_is_anothers(drafts, slide, &on.data, &id)? => Some(id),
            _ => None,
        };
        let draft = self.drafted(drafts, slide)?;
        let kept = named.filter(|id| {
            draft
                .rels
                .iter()
                .any(|r| &r.id == id && r.kind == DRAWING_KIND)
        });
        match kept {
            Some(id) => {
                for relationship in draft.rels.iter_mut().filter(|r| r.id == id) {
                    relationship.target = Target::Part(new.clone());
                }
            }
            None => {
                let id = super::relate(draft, DRAWING_KIND.to_owned(), Target::Part(new));
                let data = self.draft_part(drafts, &on.data)?;
                edit::set_drawing(&mut data.doc, &id).map_err(refused)?;
            }
        }
        Ok(())
    }
}
