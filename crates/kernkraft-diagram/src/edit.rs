// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Changing a diagram's data model (ECMA-376 Part 1, 21.4.3): its items as a
//! text pane shows them, and the operations on them.
//!
//! The items are the data points, joined into a tree by the `parOf`
//! connections, in each parent's order (`srcOrd`). A connection carries the
//! two transition points of the item it leads to, so moving the connection
//! moves them with it. Presentation points are the layout's: those of a point
//! that goes are dropped, and all of them when the layout changes.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use kernkraft_opc::{Limits, Name, NodeId, XmlDoc};

use crate::xml;
use crate::DiagramError;

pub(crate) const DIAGRAM_NS: [&str; 2] = [
    "http://schemas.openxmlformats.org/drawingml/2006/diagram",
    "http://purl.oclc.org/ooxml/drawingml/diagram",
];
pub(crate) const DRAWING_NS: [&str; 2] = [
    "http://schemas.openxmlformats.org/drawingml/2006/main",
    "http://purl.oclc.org/ooxml/drawingml/main",
];
/// Deeper than any real diagram's items nest.
const MOST_DEPTH: usize = 96;
/// A line break inside an item, as slide text writes it (`a:br`).
const BREAK: char = '\u{000B}';
const RELATIONSHIP_NS: [&str; 2] = [
    "http://schemas.openxmlformats.org/officeDocument/2006/relationships",
    "http://purl.oclc.org/ooxml/officeDocument/relationships",
];

/// One item of a diagram, as its text pane shows it.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Item {
    pub id: String,
    /// The paragraphs, `\n` between them and U+000B for a line break.
    pub text: String,
    /// An assistant of the item above (21.4.7.51, `asst`).
    pub assistant: bool,
    pub children: Vec<Item>,
}

/// Where a new item goes, from another.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Place {
    After,
    Before,
    /// The last of the other item's own items.
    Below,
}

/// The definitions a data model says it is drawn with, each with its
/// category.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Definitions {
    pub layout: Option<(String, String)>,
    pub style: Option<(String, String)>,
    pub colours: Option<(String, String)>,
}

/// An item of a new data model.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Draft {
    pub text: String,
    pub children: Vec<Draft>,
}

fn plain(local: &str) -> Name<'_> {
    Name {
        namespace: None,
        prefix: "",
        local,
    }
}

fn set(doc: &mut XmlDoc, node: NodeId, name: &str, value: &str) -> Result<(), DiagramError> {
    Ok(doc.set_attr(node, plain(name), value)?)
}

fn strict(doc: &XmlDoc) -> usize {
    usize::from(doc.name(doc.root()).namespace == Some(DIAGRAM_NS[1]))
}

/// Parses `inner` under an element that declares the diagram's and the
/// drawing's prefixes, and moves what it holds to the end of `parent`, giving
/// the elements moved.
fn append(doc: &mut XmlDoc, parent: NodeId, inner: &str) -> Result<Vec<NodeId>, DiagramError> {
    let form = strict(doc);
    let wrapped = format!(
        "<dgm:w xmlns:dgm=\"{}\" xmlns:a=\"{}\">{inner}</dgm:w>",
        DIAGRAM_NS[form], DRAWING_NS[form]
    );
    let parsed = XmlDoc::parse(Arc::from(wrapped.into_bytes()), &Limits::default())?;
    let found: Vec<NodeId> = parsed.children(parsed.root()).collect();
    let mut out = Vec::with_capacity(found.len());
    for node in found {
        // The schema has `extLst` last, and a point's `spPr` before its `t`.
        let properties = xml::local(&parsed, node) == "spPr";
        let copied = doc.import(&parsed, node);
        let at = doc
            .children(parent)
            .position(|c| {
                let next = xml::local(doc, c);
                next == "extLst" || (properties && next == "t")
            })
            .unwrap_or_else(|| doc.children(parent).count());
        doc.insert(parent, at, copied)?;
        out.push(copied);
    }
    Ok(out)
}

fn escaped(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

/// The data model's point list, and its connection list, made where absent.
fn lists(doc: &mut XmlDoc) -> Result<(NodeId, NodeId), DiagramError> {
    let top = doc.root();
    if xml::local(doc, top) != "dataModel" {
        return Err(DiagramError::NotA("data model"));
    }
    let points = xml::child(doc, top, "ptLst").ok_or(DiagramError::NotA("data model"))?;
    if let Some(found) = xml::child(doc, top, "cxnLst") {
        return Ok((points, found));
    }
    // `cxnLst` stands right after `ptLst` (21.4.3.1).
    let made = append(doc, top, "<dgm:cxnLst/>")?[0];
    let after = doc.children(top).position(|c| c == points).unwrap_or(0) + 1;
    doc.move_to(made, top, after)?;
    Ok((points, made))
}

/// A connection with no type, or `parOf`, makes an item of another.
fn is_parent_of(doc: &XmlDoc, connection: NodeId) -> bool {
    matches!(xml::attr(doc, connection, "type"), None | Some("parOf"))
}

fn attribute(doc: &XmlDoc, node: NodeId, name: &str) -> String {
    xml::attr(doc, node, name).unwrap_or_default().to_owned()
}

/// The tree of a data model's items.
struct Tree {
    points: NodeId,
    connections: NodeId,
    /// The point elements by `modelId`.
    by_id: HashMap<String, NodeId>,
    /// The document point's id.
    root: String,
    /// Each parent's connections, in order.
    children: HashMap<String, Vec<NodeId>>,
    /// Each item's parent and the connection to it.
    above: HashMap<String, (String, NodeId)>,
}

impl Tree {
    fn read(doc: &mut XmlDoc) -> Result<Tree, DiagramError> {
        let (points, connections) = lists(doc)?;
        let mut by_id = HashMap::new();
        let mut root = None;
        for node in xml::children(doc, points, "pt") {
            let id = attribute(doc, node, "modelId");
            if xml::attr(doc, node, "type") == Some("doc") {
                root.get_or_insert_with(|| id.clone());
            }
            by_id.insert(id, node);
        }
        let root = root.ok_or(DiagramError::NotA("data model"))?;
        let mut ordered: HashMap<String, Vec<(u64, NodeId)>> = HashMap::new();
        let mut above = HashMap::new();
        for node in xml::children(doc, connections, "cxn") {
            if !is_parent_of(doc, node) {
                continue;
            }
            let source = attribute(doc, node, "srcId");
            let destination = attribute(doc, node, "destId");
            for id in [&source, &destination] {
                if !by_id.contains_key(id) {
                    return Err(DiagramError::NoPoint(id.clone()));
                }
            }
            if destination == root || above.insert(destination, (source.clone(), node)).is_some() {
                return Err(DiagramError::NotA("tree of points"));
            }
            let order = xml::attr(doc, node, "srcOrd").and_then(|v| v.parse().ok());
            ordered
                .entry(source)
                .or_default()
                .push((order.unwrap_or(0), node));
        }
        let children = ordered
            .into_iter()
            .map(|(parent, mut list)| {
                list.sort_by_key(|&(order, _)| order);
                (parent, list.into_iter().map(|(_, c)| c).collect())
            })
            .collect();
        Ok(Tree {
            points,
            connections,
            by_id,
            root,
            children,
            above,
        })
    }

    /// The point of the item `id`: not the document, a transition or a
    /// presentation point.
    fn item(&self, doc: &XmlDoc, id: &str) -> Result<NodeId, DiagramError> {
        self.by_id
            .get(id)
            .copied()
            .filter(|&p| matches!(xml::attr(doc, p, "type"), None | Some("node" | "asst")))
            .filter(|_| self.above.contains_key(id))
            .ok_or_else(|| DiagramError::NoPoint(id.to_owned()))
    }

    /// The parent of the item `id`, the connection to it and its place there.
    fn placed(&self, id: &str) -> Result<(String, NodeId, usize), DiagramError> {
        let (parent, connection) = self
            .above
            .get(id)
            .cloned()
            .ok_or_else(|| DiagramError::NoPoint(id.to_owned()))?;
        let at = self
            .list(&parent)
            .iter()
            .position(|&c| c == connection)
            .ok_or_else(|| DiagramError::NoPoint(id.to_owned()))?;
        Ok((parent, connection, at))
    }

    fn list(&self, parent: &str) -> &[NodeId] {
        self.children.get(parent).map_or(&[], Vec::as_slice)
    }

    /// Makes `list` the connections of `parent`, in order.
    fn put(
        &mut self,
        doc: &mut XmlDoc,
        parent: &str,
        list: Vec<NodeId>,
    ) -> Result<(), DiagramError> {
        for (order, &connection) in list.iter().enumerate() {
            set(doc, connection, "srcId", parent)?;
            set(doc, connection, "srcOrd", &order.to_string())?;
            let item = attribute(doc, connection, "destId");
            self.above.insert(item, (parent.to_owned(), connection));
        }
        self.children.insert(parent.to_owned(), list);
        Ok(())
    }
}

/// The words of one paragraph.
fn words(doc: &XmlDoc, paragraph: NodeId) -> String {
    let mut out = String::new();
    for part in doc.children(paragraph) {
        match xml::local(doc, part) {
            "br" => out.push(BREAK),
            "r" | "fld" => {
                if let Some(text) = xml::child(doc, part, "t") {
                    out.push_str(&doc.text(text));
                }
            }
            _ => {}
        }
    }
    out
}

fn text_of(doc: &XmlDoc, point: NodeId) -> String {
    let Some(body) = xml::child(doc, point, "t") else {
        return String::new();
    };
    let paragraphs: Vec<String> = xml::children(doc, body, "p")
        .map(|p| words(doc, p))
        .collect();
    paragraphs.join("\n")
}

fn items(doc: &XmlDoc, tree: &Tree, parent: &str, depth: usize) -> Vec<Item> {
    if depth > MOST_DEPTH {
        return Vec::new();
    }
    tree.list(parent)
        .iter()
        .filter_map(|&connection| {
            let id = attribute(doc, connection, "destId");
            let point = *tree.by_id.get(&id)?;
            Some(Item {
                text: text_of(doc, point),
                assistant: xml::attr(doc, point, "type") == Some("asst"),
                children: items(doc, tree, &id, depth + 1),
                id,
            })
        })
        .collect()
}

/// The diagram's items in order, each with those below it.
pub fn outline(data: &XmlDoc) -> Result<Vec<Item>, DiagramError> {
    // Reading may add an empty connection list, which the copy takes.
    let mut copy = data.clone();
    let tree = Tree::read(&mut copy)?;
    Ok(items(&copy, &tree, &tree.root, 0))
}

/// The runs of `text`, a break for each U+000B.
fn runs_xml(text: &str) -> String {
    let lines: Vec<String> = text
        .split(BREAK)
        .map(|line| {
            if line.is_empty() {
                String::new()
            } else {
                format!("<a:r><a:t>{}</a:t></a:r>", escaped(line))
            }
        })
        .collect();
    lines.join("<a:br/>")
}

fn body_xml(text: &str) -> String {
    let paragraphs: String = text
        .split('\n')
        .map(|line| match line {
            "" => "<a:p><a:endParaRPr/></a:p>".to_owned(),
            line => format!("<a:p>{}</a:p>", runs_xml(line)),
        })
        .collect();
    format!("<dgm:t><a:bodyPr/><a:lstStyle/>{paragraphs}</dgm:t>")
}

/// A point: an item where `kind` is empty, or else a transition of the
/// connection `connection`.
fn point_xml(id: &str, kind: &str, connection: &str, text: &str) -> String {
    let kind = match kind {
        "" => String::new(),
        kind => format!(" type=\"{kind}\" cxnId=\"{}\"", escaped(connection)),
    };
    format!(
        "<dgm:pt modelId=\"{}\"{kind}><dgm:prSet/><dgm:spPr/>{}</dgm:pt>",
        escaped(id),
        body_xml(text)
    )
}

/// The points and the connection that make one item under `parent`.
struct Made {
    id: String,
    points: String,
    connection: String,
}

fn made(parent: &str, order: usize, text: &str, new_id: &mut dyn FnMut() -> String) -> Made {
    let (id, connection) = (new_id(), new_id());
    let (from, to) = (new_id(), new_id());
    let points = point_xml(&id, "", "", text)
        + &point_xml(&from, "parTrans", &connection, "")
        + &point_xml(&to, "sibTrans", &connection, "");
    let connection = format!(
        "<dgm:cxn modelId=\"{}\" srcId=\"{}\" destId=\"{}\" srcOrd=\"{order}\" destOrd=\"0\" \
         parTransId=\"{}\" sibTransId=\"{}\"/>",
        escaped(&connection),
        escaped(parent),
        escaped(&id),
        escaped(&from),
        escaped(&to)
    );
    Made {
        id,
        points,
        connection,
    }
}

/// Adds an item with `text`: after, before or below the item `near`, or last
/// among the top items where `near` is `None`. Gives the new item's id.
pub fn add(
    data: &mut XmlDoc,
    near: Option<&str>,
    place: Place,
    text: &str,
    new_id: &mut dyn FnMut() -> String,
) -> Result<String, DiagramError> {
    let mut tree = Tree::read(data)?;
    let (parent, at) = match near {
        None => (tree.root.clone(), tree.list(&tree.root).len()),
        Some(near) => {
            tree.item(data, near)?;
            let (parent, _, at) = tree.placed(near)?;
            match place {
                Place::Before => (parent, at),
                Place::After => (parent, at + 1),
                Place::Below => (near.to_owned(), tree.list(near).len()),
            }
        }
    };
    let new = made(&parent, at, text, new_id);
    append(data, tree.points, &new.points)?;
    let connection = append(data, tree.connections, &new.connection)?[0];
    let mut list = tree.list(&parent).to_vec();
    list.insert(at, connection);
    tree.put(data, &parent, list)?;
    Ok(new.id)
}

/// Takes out the points `gone`, the presentation points made for them and
/// every connection that touches one of either.
fn drop_points(
    data: &mut XmlDoc,
    tree: &Tree,
    mut gone: HashSet<String>,
) -> Result<(), DiagramError> {
    let presented: Vec<String> = tree
        .by_id
        .iter()
        .filter(|(_, &point)| {
            xml::child(data, point, "prSet")
                .and_then(|s| xml::attr(data, s, "presAssocID"))
                .is_some_and(|of| gone.contains(of))
        })
        .map(|(id, _)| id.clone())
        .collect();
    gone.extend(presented);
    for id in &gone {
        if let Some(&point) = tree.by_id.get(id) {
            data.remove(point)?;
        }
    }
    let touching: Vec<NodeId> = xml::children(data, tree.connections, "cxn")
        .filter(|&c| {
            ["srcId", "destId"]
                .into_iter()
                .any(|end| xml::attr(data, c, end).is_some_and(|id| gone.contains(id)))
        })
        .collect();
    for connection in touching {
        data.remove(connection)?;
    }
    Ok(())
}

/// Takes the item `id` out. Its own items take its place.
pub fn remove(data: &mut XmlDoc, id: &str) -> Result<(), DiagramError> {
    let mut tree = Tree::read(data)?;
    tree.item(data, id)?;
    let (parent, connection, at) = tree.placed(id)?;
    let lifted = tree.list(id).to_vec();
    let mut list = tree.list(&parent).to_vec();
    list.splice(at..=at, lifted);
    let mut gone: HashSet<String> = ["parTransId", "sibTransId"]
        .into_iter()
        .filter_map(|end| xml::attr(data, connection, end).map(str::to_owned))
        .collect();
    gone.insert(id.to_owned());
    // The connection to the item goes first, so that its lifted items are not
    // taken for connections that touch it.
    data.remove(connection)?;
    tree.put(data, &parent, list)?;
    tree.children.remove(id);
    drop_points(data, &tree, gone)
}

/// Moves the item `id`, with its own items, up a level: after the item it was
/// below. The items that followed it become the last of its own, so that the
/// list reads in the same order.
pub fn promote(data: &mut XmlDoc, id: &str) -> Result<(), DiagramError> {
    let mut tree = Tree::read(data)?;
    tree.item(data, id)?;
    let (parent, connection, at) = tree.placed(id)?;
    if parent == tree.root {
        return Err(DiagramError::Refused(
            "the item is at the top level already",
        ));
    }
    let (above, _, parent_at) = tree.placed(&parent)?;
    let mut siblings = tree.list(&parent).to_vec();
    let following: Vec<NodeId> = siblings.split_off(at + 1);
    siblings.truncate(at);
    let mut own = tree.list(id).to_vec();
    own.extend(following);
    tree.put(data, id, own)?;
    tree.put(data, &parent, siblings)?;
    let mut list = tree.list(&above).to_vec();
    list.insert(parent_at + 1, connection);
    tree.put(data, &above, list)
}

/// Moves the item `id`, with its own items, down a level: the last of those
/// of the item before it.
pub fn demote(data: &mut XmlDoc, id: &str) -> Result<(), DiagramError> {
    let mut tree = Tree::read(data)?;
    tree.item(data, id)?;
    let (parent, connection, at) = tree.placed(id)?;
    let before = at.checked_sub(1).ok_or(DiagramError::Refused(
        "the first item of a level has no item to go below",
    ))?;
    let mut siblings = tree.list(&parent).to_vec();
    let under = attribute(data, siblings[before], "destId");
    siblings.remove(at);
    tree.put(data, &parent, siblings)?;
    let mut own = tree.list(&under).to_vec();
    own.push(connection);
    tree.put(data, &under, own)
}

/// Moves the item `id` by `by` places among those beside it, stopping at
/// either end.
pub fn move_by(data: &mut XmlDoc, id: &str, by: i32) -> Result<(), DiagramError> {
    let mut tree = Tree::read(data)?;
    tree.item(data, id)?;
    let (parent, connection, at) = tree.placed(id)?;
    let mut list = tree.list(&parent).to_vec();
    let steps = usize::try_from(by.unsigned_abs()).unwrap_or(usize::MAX);
    let to = if by < 0 {
        at.saturating_sub(steps)
    } else {
        at.saturating_add(steps).min(list.len() - 1)
    };
    if to == at {
        return Ok(());
    }
    list.remove(at);
    list.insert(to, connection);
    tree.put(data, &parent, list)
}

/// The run properties elements of a paragraph's runs and fields, with the
/// text each holds; a break counts as one U+000B.
fn stretches(doc: &XmlDoc, paragraph: NodeId) -> Vec<(NodeId, usize)> {
    doc.children(paragraph)
        .filter_map(|part| match xml::local(doc, part) {
            "br" => Some((part, 1)),
            "r" | "fld" => {
                let text = xml::child(doc, part, "t").map_or_else(String::new, |t| doc.text(t));
                Some((part, text.chars().count()))
            }
            _ => None,
        })
        .collect()
}

/// Makes the words of `paragraph` read `to`, changing only the runs where the
/// old and the new words differ, so that the rest keeps its look.
fn retype(data: &mut XmlDoc, paragraph: NodeId, to: &str) -> Result<(), DiagramError> {
    let from: Vec<char> = words(data, paragraph).chars().collect();
    let to: Vec<char> = to.chars().collect();
    if from == to {
        return Ok(());
    }
    let same_start = from.iter().zip(&to).take_while(|(a, b)| a == b).count();
    let same_end = from[same_start..]
        .iter()
        .rev()
        .zip(to[same_start..].iter().rev())
        .take_while(|(a, b)| a == b)
        .count();
    let (cut_from, cut_to) = (same_start, from.len() - same_end);
    let typed: String = to[same_start..to.len() - same_end].iter().collect();
    let parts = stretches(data, paragraph);
    // The new words go to the run they are typed in: the one that holds the
    // first letter replaced, or else the one before the place.
    let mut taker = None;
    let mut start = 0;
    for &(part, length) in &parts {
        let end = start + length;
        let holds = if cut_from < cut_to {
            start <= cut_from && cut_from < end
        } else {
            start < cut_from && cut_from <= end
        };
        if holds && xml::local(data, part) != "br" {
            taker = Some(part);
        }
        start = end;
    }
    let is_run = |data: &XmlDoc, part: NodeId| matches!(xml::local(data, part), "r" | "fld");
    let taker = taker.or_else(|| parts.iter().map(|p| p.0).find(|&p| is_run(data, p)));
    let mut start = 0;
    for (part, length) in parts {
        let end = start + length;
        let overlaps = start < cut_to && cut_from < end;
        if is_run(data, part) && (overlaps || taker == Some(part)) {
            let held: Vec<char> = from[start..end].to_vec();
            let low = cut_from.clamp(start, end) - start;
            let high = cut_to.clamp(start, end) - start;
            let mut new: String = held[..low].iter().collect();
            if taker == Some(part) {
                new.push_str(&typed);
            }
            new.extend(&held[high..]);
            let text = xml::child(data, part, "t").ok_or(DiagramError::NotA("data model"))?;
            if new.is_empty() {
                data.remove(part)?;
            } else if !new.contains(BREAK) {
                data.set_text(text, &new)?;
            } else {
                // A typed line break splits the run; each piece keeps the
                // run's properties.
                let at = data
                    .children(paragraph)
                    .position(|c| c == part)
                    .unwrap_or(0);
                for (piece, line) in new.split(BREAK).enumerate() {
                    if piece > 0 {
                        let added = append(data, paragraph, "<a:br/>")?[0];
                        data.move_to(added, paragraph, at + piece * 2 - 1)?;
                    }
                    let copy = data.import(&data.clone(), part);
                    data.insert(paragraph, at + piece * 2, copy)?;
                    let held =
                        xml::child(data, copy, "t").ok_or(DiagramError::NotA("data model"))?;
                    data.set_text(held, line)?;
                }
                data.remove(part)?;
            }
        } else if overlaps {
            data.remove(part)?;
        }
        start = end;
    }
    if taker.is_none() && !typed.is_empty() {
        // The paragraph had no run: the new one goes before the end mark.
        let added = append(data, paragraph, &runs_xml(&typed))?;
        let end = data
            .children(paragraph)
            .position(|c| xml::local(data, c) == "endParaRPr");
        if let Some(end) = end {
            for (offset, node) in added.into_iter().enumerate() {
                data.move_to(node, paragraph, end + offset)?;
            }
        }
    }
    Ok(())
}

/// Sets the words of the item `id`, keeping the look of what does not change.
pub fn set_text(data: &mut XmlDoc, id: &str, text: &str) -> Result<(), DiagramError> {
    let tree = Tree::read(data)?;
    let point = tree.item(data, id)?;
    if text_of(data, point) == text {
        return Ok(());
    }
    let body = match xml::child(data, point, "t") {
        Some(body) => body,
        None => append(data, point, "<dgm:t><a:bodyPr/><a:lstStyle/><a:p/></dgm:t>")?[0],
    };
    let old: Vec<NodeId> = xml::children(data, body, "p").collect();
    let lines: Vec<&str> = text.split('\n').collect();
    for (at, line) in lines.iter().enumerate() {
        let paragraph = match old.get(at) {
            Some(&paragraph) => paragraph,
            // A new paragraph takes the look of the last one.
            None => match old.last() {
                Some(&last) => {
                    let copy = data.import(&data.clone(), last);
                    let end = data.children(body).count();
                    data.insert(body, end, copy)?;
                    copy
                }
                None => append(data, body, "<a:p/>")?[0],
            },
        };
        retype(data, paragraph, line)?;
    }
    for &paragraph in old.iter().skip(lines.len()) {
        data.remove(paragraph)?;
    }
    Ok(())
}

/// Gives the item `id` the paragraphs `paragraphs` of `from`, without their
/// sizes, levels and indents, which the layout sets.
pub fn set_paragraphs(
    data: &mut XmlDoc,
    id: &str,
    from: &XmlDoc,
    paragraphs: &[NodeId],
) -> Result<(), DiagramError> {
    let tree = Tree::read(data)?;
    let point = tree.item(data, id)?;
    let body = xml::child(data, point, "t").ok_or(DiagramError::NotA("data model"))?;
    let old: Vec<NodeId> = xml::children(data, body, "p").collect();
    for paragraph in old {
        data.remove(paragraph)?;
    }
    for &paragraph in paragraphs {
        let copy = data.import(from, paragraph);
        let end = data.children(body).count();
        data.insert(body, end, copy)?;
        if let Some(properties) = xml::child(data, copy, "pPr") {
            for name in ["lvl", "marL", "indent"] {
                data.remove_attr(properties, None, name);
            }
        }
        let parts: Vec<NodeId> = data.children(copy).collect();
        for part in parts {
            let run = match xml::local(data, part) {
                "r" | "fld" | "br" => xml::child(data, part, "rPr"),
                "endParaRPr" => Some(part),
                _ => None,
            };
            if let Some(run) = run {
                data.remove_attr(run, None, "sz");
            }
        }
    }
    Ok(())
}

/// The document point.
fn document(data: &XmlDoc) -> Result<NodeId, DiagramError> {
    let list = xml::child(data, data.root(), "ptLst").ok_or(DiagramError::NotA("data model"))?;
    let found =
        xml::children(data, list, "pt").find(|&p| xml::attr(data, p, "type") == Some("doc"));
    found.ok_or(DiagramError::NotA("data model"))
}

/// The document point's `prSet`, made where absent.
fn document_set(data: &mut XmlDoc) -> Result<NodeId, DiagramError> {
    let point = document(data)?;
    if let Some(found) = xml::child(data, point, "prSet") {
        return Ok(found);
    }
    let made = append(data, point, "<dgm:prSet/>")?[0];
    data.move_to(made, point, 0)?;
    Ok(made)
}

/// The definitions the data model names.
pub fn definitions(data: &XmlDoc) -> Result<Definitions, DiagramError> {
    let point = document(data)?;
    let set = xml::child(data, point, "prSet");
    let pair = |id: &str, category: &str| {
        let set = set?;
        Some((
            xml::attr(data, set, id)?.to_owned(),
            attribute(data, set, category),
        ))
    };
    Ok(Definitions {
        layout: pair("loTypeId", "loCatId"),
        style: pair("qsTypeId", "qsCatId"),
        colours: pair("csTypeId", "csCatId"),
    })
}

/// Names the definitions given as those the diagram is drawn with.
pub fn set_definitions(data: &mut XmlDoc, named: &Definitions) -> Result<(), DiagramError> {
    let node = document_set(data)?;
    for (pair, id, category) in [
        (&named.layout, "loTypeId", "loCatId"),
        (&named.style, "qsTypeId", "qsCatId"),
        (&named.colours, "csTypeId", "csCatId"),
    ] {
        if let Some((value, of)) = pair {
            set(data, node, id, value)?;
            set(data, node, category, of)?;
        }
    }
    Ok(())
}

/// The presentation point of the whole diagram, which holds its variables:
/// that of the document point named `root`, the layout's outermost node.
fn whole(data: &XmlDoc, root: &str) -> Result<Option<NodeId>, DiagramError> {
    let document = attribute(data, document(data)?, "modelId");
    let list = xml::child(data, data.root(), "ptLst").ok_or(DiagramError::NotA("data model"))?;
    let found = xml::children(data, list, "pt").find(|&p| {
        xml::child(data, p, "prSet").is_some_and(|s| {
            xml::attr(data, s, "presAssocID") == Some(document.as_str())
                && xml::attr(data, s, "presName") == Some(root)
        })
    });
    Ok(found)
}

/// Whether the diagram runs right to left (the variable `dir`, 21.4.6.4).
pub fn is_reversed(data: &XmlDoc, root: &str) -> Result<bool, DiagramError> {
    let value = whole(data, root)?
        .and_then(|p| xml::child(data, p, "prSet"))
        .and_then(|s| xml::child(data, s, "presLayoutVars"))
        .and_then(|v| xml::child(data, v, "dir"))
        .and_then(|d| xml::attr(data, d, "val"));
    Ok(value == Some("rev"))
}

/// Sets the direction of the diagram, whose layout is `layout` with the
/// outermost node `root`.
pub fn set_reversed(
    data: &mut XmlDoc,
    reversed: bool,
    root: &str,
    layout: &str,
    new_id: &mut dyn FnMut() -> String,
) -> Result<(), DiagramError> {
    if is_reversed(data, root)? == reversed {
        return Ok(());
    }
    let value = if reversed { "rev" } else { "norm" };
    let point = match whole(data, root)? {
        Some(point) => point,
        None => {
            let (list, connections) = lists(data)?;
            let document = attribute(data, document(data)?, "modelId");
            let id = new_id();
            let point = append(
                data,
                list,
                &format!(
                    "<dgm:pt modelId=\"{}\" type=\"pres\"><dgm:prSet presAssocID=\"{}\" presName=\"{}\" \
                     presStyleCnt=\"0\"/><dgm:spPr/></dgm:pt>",
                    escaped(&id),
                    escaped(&document),
                    escaped(root)
                ),
            )?[0];
            append(
                data,
                connections,
                &format!(
                    "<dgm:cxn modelId=\"{}\" type=\"presOf\" srcId=\"{}\" destId=\"{}\" srcOrd=\"0\" \
                     destOrd=\"0\" presId=\"{}\"/>",
                    escaped(&new_id()),
                    escaped(&document),
                    escaped(&id),
                    escaped(layout)
                ),
            )?;
            point
        }
    };
    let set_node = xml::child(data, point, "prSet").ok_or(DiagramError::NotA("data model"))?;
    let variables = match xml::child(data, set_node, "presLayoutVars") {
        Some(found) => found,
        None => append(data, set_node, "<dgm:presLayoutVars/>")?[0],
    };
    let direction = match xml::child(data, variables, "dir") {
        Some(found) => found,
        None => {
            // `dir` is fifth of the variables (21.4.6).
            let made = append(data, variables, "<dgm:dir/>")?[0];
            let before = data
                .children(variables)
                .take_while(|&c| {
                    matches!(
                        xml::local(data, c),
                        "orgChart" | "chMax" | "chPref" | "bulletEnabled"
                    )
                })
                .count();
            data.move_to(made, variables, before)?;
            made
        }
    };
    set(data, direction, "val", value)
}

/// The names of the layout nodes of a definition that hold an item's
/// picture: those whose shape is a picture placeholder (`blipPhldr`).
pub fn picture_nodes(layout: &XmlDoc) -> Vec<String> {
    let mut names = Vec::new();
    let mut open = vec![layout.root()];
    while let Some(node) = open.pop() {
        for child in layout.children(node) {
            if xml::local(layout, child) == "shape"
                && matches!(xml::attr(layout, child, "blipPhldr"), Some("1" | "true"))
                && xml::local(layout, node) == "layoutNode"
            {
                if let Some(name) = xml::attr(layout, node, "name") {
                    names.push(name.to_owned());
                }
            }
            open.push(child);
        }
    }
    names
}

/// Gives the item `item` the picture the data part relates as `relationship`,
/// on the presentation point of its layout node `name`, made where there is
/// none.
pub fn set_picture(
    data: &mut XmlDoc,
    item: &str,
    name: &str,
    relationship: &str,
    new_id: &mut dyn FnMut() -> String,
) -> Result<(), DiagramError> {
    let (list, _) = lists(data)?;
    let points: Vec<NodeId> = data.children(list).collect();
    let is_item = |&p: &NodeId| {
        xml::attr(data, p, "modelId") == Some(item)
            && matches!(xml::attr(data, p, "type"), None | Some("node" | "asst"))
    };
    if !points.iter().any(is_item) {
        return Err(DiagramError::NotA("item"));
    }
    let presents = points.iter().copied().find(|&p| {
        xml::attr(data, p, "type") == Some("pres")
            && xml::child(data, p, "prSet").is_some_and(|s| {
                xml::attr(data, s, "presAssocID") == Some(item)
                    && xml::attr(data, s, "presName") == Some(name)
            })
    });
    let point = match presents {
        Some(point) => point,
        None => append(
            data,
            list,
            &format!(
                "<dgm:pt modelId=\"{}\" type=\"pres\"><dgm:prSet presAssocID=\"{}\" presName=\"{}\"/>\
                 <dgm:spPr/></dgm:pt>",
                escaped(&new_id()),
                escaped(item),
                escaped(name)
            ),
        )?[0],
    };
    let properties = match xml::child(data, point, "spPr") {
        Some(found) => found,
        None => append(data, point, "<dgm:spPr/>")?[0],
    };
    let fills = ["noFill", "solidFill", "gradFill", "blipFill", "pattFill"];
    let old: Vec<NodeId> = data
        .children(properties)
        .filter(|&c| fills.contains(&xml::local(data, c)))
        .collect();
    for fill in old {
        data.remove(fill)?;
    }
    let relationships = RELATIONSHIP_NS[strict(data)];
    let fill = append(
        data,
        properties,
        &format!(
            "<a:blipFill><a:blip xmlns:r=\"{relationships}\" r:embed=\"{}\"/>\
             <a:stretch><a:fillRect/></a:stretch></a:blipFill>",
            escaped(relationship)
        ),
    )?[0];
    // The fill stands after the outline's geometry and before its line.
    let place = data
        .children(properties)
        .filter(|&c| c != fill)
        .take_while(|&c| matches!(xml::local(data, c), "xfrm" | "custGeom" | "prstGeom"))
        .count();
    data.move_to(fill, properties, place)?;
    Ok(())
}

const EXTENSION: &str = "http://schemas.microsoft.com/office/drawing/2008/diagram";

fn drawing_ext(data: &XmlDoc) -> Option<NodeId> {
    let list = xml::child(data, data.root(), "extLst")?;
    let found = xml::children(data, list, "ext").find_map(|e| xml::child(data, e, "dataModelExt"));
    found
}

/// The relationship, from whatever holds the diagram, by which the data
/// model names the drawing stored of it (MS-ODRAWXML, `dataModelExt`).
pub fn drawing(data: &XmlDoc) -> Option<&str> {
    xml::attr(data, drawing_ext(data)?, "relId")
}

/// Names the stored drawing by the relationship `relationship`.
pub fn set_drawing(data: &mut XmlDoc, relationship: &str) -> Result<(), DiagramError> {
    if let Some(found) = drawing_ext(data) {
        return set(data, found, "relId", relationship);
    }
    let top = data.root();
    let list = match xml::child(data, top, "extLst") {
        Some(found) => found,
        None => append(data, top, "<dgm:extLst/>")?[0],
    };
    append(
        data,
        list,
        &format!(
            "<a:ext uri=\"{EXTENSION}\"><dsp:dataModelExt xmlns:dsp=\"{EXTENSION}\" relId=\"{}\" \
             minVer=\"{}\"/></a:ext>",
            escaped(relationship),
            DIAGRAM_NS[0]
        ),
    )?;
    Ok(())
}

/// Drops every presentation point, as when the layout changes: each belongs
/// to a node of the layout the diagram had.
pub fn drop_presentation(data: &mut XmlDoc) -> Result<(), DiagramError> {
    let tree = Tree::read(data)?;
    let gone: HashSet<String> = tree
        .by_id
        .iter()
        .filter(|(_, &p)| xml::attr(data, p, "type") == Some("pres"))
        .map(|(id, _)| id.clone())
        .collect();
    drop_points(data, &tree, gone)
}

fn draft_xml(
    items: &[Draft],
    parent: &str,
    new_id: &mut dyn FnMut() -> String,
    points: &mut String,
    connections: &mut String,
    depth: usize,
) -> Result<(), DiagramError> {
    if depth > MOST_DEPTH {
        return Err(DiagramError::TooLarge(MOST_DEPTH));
    }
    for (order, item) in items.iter().enumerate() {
        let new = made(parent, order, &item.text, new_id);
        points.push_str(&new.points);
        connections.push_str(&new.connection);
        draft_xml(
            &item.children,
            &new.id,
            new_id,
            points,
            connections,
            depth + 1,
        )?;
    }
    Ok(())
}

/// A new data model part holding `items`, drawn with `named`.
pub fn new_data(
    items: &[Draft],
    named: &Definitions,
    strict: bool,
    new_id: &mut dyn FnMut() -> String,
) -> Result<Vec<u8>, DiagramError> {
    let document = new_id();
    let mut points = format!(
        "<dgm:pt modelId=\"{}\" type=\"doc\"><dgm:prSet/><dgm:spPr/>{}</dgm:pt>",
        escaped(&document),
        body_xml("")
    );
    let mut connections = String::new();
    draft_xml(items, &document, new_id, &mut points, &mut connections, 0)?;
    let form = usize::from(strict);
    let part = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\
         <dgm:dataModel xmlns:dgm=\"{}\" xmlns:a=\"{}\"><dgm:ptLst>{points}</dgm:ptLst>\
         <dgm:cxnLst>{connections}</dgm:cxnLst><dgm:bg/><dgm:whole/></dgm:dataModel>",
        DIAGRAM_NS[form], DRAWING_NS[form]
    );
    let mut doc = XmlDoc::parse(Arc::from(part.into_bytes()), &Limits::default())?;
    set_definitions(&mut doc, named)?;
    Ok(doc.to_bytes())
}
