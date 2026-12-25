// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! The paragraphs of a text body as they are edited (ECMA-376 Part 1,
//! 21.1.2). A place is a paragraph and a byte of the text it shows: each run's
//! text, a field's value and, for a line break, one `U+000B`, as the text is
//! set, so that a place in the XML is a place in the layout.

use kernkraft_opc::{Name, NodeId, XmlDoc};

use crate::xml;
use crate::PptxError;

use super::TextPosition;

/// The character a line break within a paragraph is typed and shown as.
pub(super) const BREAK: char = '\u{b}';

/// The order of the children of `rPr` and its likes (21.1.2.3.9).
const RUN_ORDER: [&[&str]; 11] = [
    &["ln"],
    &[
        "noFill",
        "solidFill",
        "gradFill",
        "blipFill",
        "pattFill",
        "grpFill",
    ],
    &["effectLst", "effectDag"],
    &["highlight"],
    &["uLnTx", "uLn"],
    &["uFillTx", "uFill"],
    &["latin"],
    &["ea"],
    &["cs"],
    &["sym"],
    &["hlinkClick"],
];
/// What follows [`RUN_ORDER`], split to keep the array's groups readable.
const RUN_ORDER_END: [&str; 3] = ["hlinkMouseOver", "rtl", "extLst"];

/// The order of the children of `pPr` (21.1.2.2.7).
pub(super) const PARAGRAPH_ORDER: [&[&str]; 10] = [
    &["lnSpc"],
    &["spcBef"],
    &["spcAft"],
    &["buClrTx", "buClr"],
    &["buSzTx", "buSzPct", "buSzPts"],
    &["buFontTx", "buFont"],
    &["buNone", "buAutoNum", "buChar", "buBlip"],
    &["tabLst"],
    &["defRPr"],
    &["extLst"],
];

pub(super) fn run_order() -> Vec<&'static [&'static str]> {
    let mut order = RUN_ORDER.to_vec();
    order.extend(RUN_ORDER_END.iter().map(std::slice::from_ref));
    order
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum ItemKind {
    Run,
    Break,
    Field,
    /// An equation, which shows as one object character.
    Math,
}

/// A run, field or line break, and where its text starts and ends.
#[derive(Debug, Clone, Copy)]
pub(super) struct Item {
    pub node: NodeId,
    pub kind: ItemKind,
    pub start: usize,
    pub end: usize,
}

/// A body being edited. The namespace and prefix are those its own DrawingML
/// elements are written with.
pub(super) struct Body<'a> {
    pub doc: &'a mut XmlDoc,
    pub node: NodeId,
    pub drawing: String,
    pub prefix: String,
    /// The value a field of this type shows, as the text is set.
    pub fields: &'a dyn Fn(&str) -> Option<String>,
}

/// The elements inside `node`, in order.
pub(super) fn elements(doc: &XmlDoc, node: NodeId) -> Vec<NodeId> {
    doc.children(node).collect()
}

/// Where `node` stands among the elements of `parent`.
pub(super) fn index_of(doc: &XmlDoc, parent: NodeId, node: NodeId) -> usize {
    doc.children(parent).take_while(|&c| c != node).count()
}

/// A copy of `node`, not yet anywhere.
pub(super) fn copy(doc: &mut XmlDoc, node: NodeId) -> NodeId {
    let source = doc.clone();
    doc.import(&source, node)
}

impl Body<'_> {
    pub fn drawing_child(&self, node: NodeId, local: &str) -> Option<NodeId> {
        xml::a_child(self.doc, node, local)
    }

    /// A new DrawingML element, not yet anywhere.
    pub fn create(&mut self, local: &str) -> Result<NodeId, PptxError> {
        Ok(self.doc.create_element(Name {
            namespace: Some(&self.drawing),
            prefix: &self.prefix,
            local,
        })?)
    }

    pub fn set(&mut self, node: NodeId, name: &str, value: &str) -> Result<(), PptxError> {
        let name = Name {
            namespace: None,
            prefix: "",
            local: name,
        };
        Ok(self.doc.set_attr(node, name, value)?)
    }

    pub fn append(&mut self, parent: NodeId, child: NodeId) -> Result<(), PptxError> {
        let at = self.doc.children(parent).count();
        Ok(self.doc.insert(parent, at, child)?)
    }

    /// Puts `child` into `parent` in the place `order` gives it, taking the
    /// place of any element of its group.
    pub fn place(
        &mut self,
        parent: NodeId,
        order: &[&[&str]],
        local: &str,
        child: Option<NodeId>,
    ) -> Result<(), PptxError> {
        let rank = |name: &str| order.iter().position(|group| group.contains(&name));
        let Some(wanted) = rank(local) else {
            return Err(PptxError::BadValue(format!("{local} has no place")));
        };
        for old in elements(self.doc, parent) {
            if rank(xml::local(self.doc, old)) == Some(wanted) {
                self.doc.remove(old)?;
            }
        }
        if let Some(child) = child {
            let at = self
                .doc
                .children(parent)
                .take_while(|&c| rank(xml::local(self.doc, c)).is_none_or(|r| r < wanted))
                .count();
            self.doc.insert(parent, at, child)?;
        }
        Ok(())
    }

    pub fn paragraphs(&self) -> Vec<NodeId> {
        self.doc
            .children(self.node)
            .filter(|&c| is_a(self.doc, c, "p"))
            .collect()
    }

    pub fn paragraph(&self, index: usize) -> Result<NodeId, PptxError> {
        self.paragraphs()
            .get(index)
            .copied()
            .ok_or(PptxError::BadPosition)
    }

    /// The text an item shows.
    pub fn text_of(&self, node: NodeId) -> String {
        let written = || {
            self.drawing_child(node, "t")
                .map(|t| self.doc.text(t))
                .unwrap_or_default()
        };
        if is_equation(self.doc, node) {
            return kernkraft_typeset::paragraph::OBJECT.to_string();
        }
        match xml::local(self.doc, node) {
            "br" => BREAK.to_string(),
            "fld" => {
                let kind = xml::attr(self.doc, node, "type").unwrap_or_default();
                (self.fields)(kind).unwrap_or_else(written)
            }
            _ => written(),
        }
    }

    pub fn items(&self, paragraph: NodeId) -> Vec<Item> {
        let mut at = 0;
        let mut items = Vec::new();
        for node in self.doc.children(paragraph) {
            let kind = if is_a(self.doc, node, "r") {
                ItemKind::Run
            } else if is_a(self.doc, node, "br") {
                ItemKind::Break
            } else if is_a(self.doc, node, "fld") {
                ItemKind::Field
            } else if is_equation(self.doc, node) {
                ItemKind::Math
            } else {
                continue;
            };
            let end = at + self.text_of(node).len();
            items.push(Item {
                node,
                kind,
                start: at,
                end,
            });
            at = end;
        }
        items
    }

    /// The text a paragraph shows.
    pub fn text(&self, paragraph: NodeId) -> String {
        self.items(paragraph)
            .iter()
            .map(|item| self.text_of(item.node))
            .collect()
    }

    /// That `position` is one the text has, between two characters.
    pub fn check(&self, position: TextPosition) -> Result<NodeId, PptxError> {
        let paragraph = self.paragraph(position.paragraph)?;
        if self.text(paragraph).is_char_boundary(position.offset) {
            Ok(paragraph)
        } else {
            Err(PptxError::BadPosition)
        }
    }

    pub fn set_run_text(&mut self, run: NodeId, text: &str) -> Result<(), PptxError> {
        let t = match self.drawing_child(run, "t") {
            Some(t) => t,
            None => {
                let t = self.create("t")?;
                self.append(run, t)?;
                t
            }
        };
        Ok(self.doc.set_text(t, text)?)
    }

    /// A run with these properties and this text, not yet anywhere.
    pub fn run(&mut self, properties: Option<NodeId>, text: &str) -> Result<NodeId, PptxError> {
        let run = self.create("r")?;
        if let Some(properties) = properties {
            self.append(run, properties)?;
        }
        self.set_run_text(run, text)?;
        Ok(run)
    }

    /// Makes a field the plain text it shows.
    pub fn plain(&mut self, paragraph: NodeId, field: NodeId) -> Result<NodeId, PptxError> {
        let text = self.text_of(field);
        let at = index_of(self.doc, paragraph, field);
        let properties = self.drawing_child(field, "rPr");
        if let Some(properties) = properties {
            self.doc.remove(properties)?;
        }
        let run = self.run(properties, &text)?;
        self.doc.remove(field)?;
        self.doc.insert(paragraph, at, run)?;
        Ok(run)
    }

    /// Cuts the item that holds `offset` inside it, and gives the element
    /// index in the paragraph where what starts at `offset` begins.
    pub fn split_at(&mut self, paragraph: NodeId, offset: usize) -> Result<usize, PptxError> {
        for item in self.items(paragraph) {
            if item.start == offset {
                return Ok(index_of(self.doc, paragraph, item.node));
            }
            if item.start < offset && offset < item.end {
                let run = match item.kind {
                    ItemKind::Field => self.plain(paragraph, item.node)?,
                    _ => item.node,
                };
                let text = self.text_of(run);
                let (head, tail) = text
                    .split_at_checked(offset - item.start)
                    .ok_or(PptxError::BadPosition)?;
                let second = copy(self.doc, run);
                self.set_run_text(second, tail)?;
                self.set_run_text(run, head)?;
                let at = index_of(self.doc, paragraph, run) + 1;
                self.doc.insert(paragraph, at, second)?;
                return Ok(at);
            }
        }
        Ok(match self.drawing_child(paragraph, "endParaRPr") {
            Some(end) => index_of(self.doc, paragraph, end),
            None => self.doc.children(paragraph).count(),
        })
    }

    /// The link an item's properties carry, as far as two can be told apart.
    pub fn link(&self, item: NodeId) -> Option<(String, String)> {
        let properties = self.drawing_child(item, "rPr")?;
        let link = self.drawing_child(properties, "hlinkClick")?;
        let id = xml::related(self.doc, link, "id").unwrap_or_default();
        let action = xml::attr(self.doc, link, "action").unwrap_or_default();
        Some((id.to_owned(), action.to_owned()))
    }

    fn unlink(&mut self, properties: NodeId) -> Result<(), PptxError> {
        for name in ["hlinkClick", "hlinkMouseOver"] {
            if let Some(link) = self.drawing_child(properties, name) {
                self.doc.remove(link)?;
            }
        }
        Ok(())
    }

    /// A copy of the run properties `source` holds (an `rPr` or an
    /// `endParaRPr`), named `name`, without its links unless `linked`.
    pub fn properties_like(
        &mut self,
        source: Option<NodeId>,
        name: &str,
        linked: bool,
    ) -> Result<Option<NodeId>, PptxError> {
        let Some(source) = source else {
            return Ok(None);
        };
        let properties = copy(self.doc, source);
        self.doc.rename(properties, name)?;
        if !linked {
            self.unlink(properties)?;
        }
        Ok(Some(properties))
    }

    /// The run properties of an item.
    pub fn properties_of(&self, item: NodeId) -> Option<NodeId> {
        self.drawing_child(item, "rPr")
    }

    fn set_end(&mut self, paragraph: NodeId, source: Option<NodeId>) -> Result<(), PptxError> {
        let Some(end) = self.properties_like(source, "endParaRPr", false)? else {
            return Ok(());
        };
        if let Some(old) = self.drawing_child(paragraph, "endParaRPr") {
            self.doc.remove(old)?;
        }
        self.append(paragraph, end)
    }

    /// Types `text`, which holds no paragraph end, at `offset`. It takes the
    /// style of what stands before it; a link does not grow at its end.
    /// `like` gives other properties, where the text replaces other text.
    pub fn insert_in(
        &mut self,
        paragraph: NodeId,
        offset: usize,
        text: &str,
        like: Option<NodeId>,
    ) -> Result<Vec<NodeId>, PptxError> {
        let mut made = Vec::new();
        let mut at = offset;
        for (index, piece) in text.split(BREAK).enumerate() {
            if index > 0 {
                let source = self.source_at(paragraph, at, like)?;
                let properties = self.properties_like(source.0, "rPr", source.1)?;
                let br = self.create("br")?;
                if let Some(properties) = properties {
                    self.append(br, properties)?;
                }
                let index = self.split_at(paragraph, at)?;
                self.doc.insert(paragraph, index, br)?;
                made.push(br);
                at += BREAK.len_utf8();
            }
            if !piece.is_empty() {
                made.push(self.insert_plain(paragraph, at, piece, like)?);
                at += piece.len();
            }
        }
        Ok(made)
    }

    /// The properties new text at `offset` takes after, and whether it keeps
    /// their link.
    pub fn style_before(
        &self,
        paragraph: NodeId,
        offset: usize,
    ) -> Result<(Option<NodeId>, bool), PptxError> {
        self.source_at(paragraph, offset, None)
    }

    fn source_at(
        &self,
        paragraph: NodeId,
        offset: usize,
        like: Option<NodeId>,
    ) -> Result<(Option<NodeId>, bool), PptxError> {
        if like.is_some() {
            return Ok((like, true));
        }
        let items = self.items(paragraph);
        // An equation gives text beside it no style.
        let styled = |i: &&Item| i.end > i.start && i.kind != ItemKind::Math;
        let before = items.iter().rfind(|i| i.end <= offset && styled(i));
        let after = items.iter().find(|i| i.start >= offset && styled(i));
        if let Some(before) = before {
            let inside = after.is_some_and(|a| self.link(a.node) == self.link(before.node));
            return Ok((self.properties_of(before.node), inside));
        }
        let source = after
            .and_then(|a| self.properties_of(a.node))
            .or_else(|| self.drawing_child(paragraph, "endParaRPr"));
        Ok((source, false))
    }

    fn insert_plain(
        &mut self,
        paragraph: NodeId,
        offset: usize,
        text: &str,
        like: Option<NodeId>,
    ) -> Result<NodeId, PptxError> {
        if like.is_none() {
            let items = self.items(paragraph);
            let within = items.iter().find(|i| i.start < offset && offset < i.end);
            let before = items.iter().rfind(|i| i.end == offset && i.end > i.start);
            let after = items.iter().find(|i| i.start == offset && i.end > i.start);
            // Typed within a run, or at the end of one whose link, if any,
            // goes on past here: the run grows.
            let joins = |i: &&Item| {
                i.kind == ItemKind::Run
                    && (self.link(i.node).is_none()
                        || after.is_some_and(|a| self.link(a.node) == self.link(i.node)))
            };
            let grown = match within {
                Some(item) if item.kind == ItemKind::Field => {
                    Some((self.plain(paragraph, item.node)?, offset - item.start))
                }
                Some(item) => Some((item.node, offset - item.start)),
                None => before
                    .filter(joins)
                    .map(|item| (item.node, item.end - item.start)),
            };
            if let Some((run, at)) = grown {
                let mut whole = self.text_of(run);
                if !whole.is_char_boundary(at) {
                    return Err(PptxError::BadPosition);
                }
                whole.insert_str(at, text);
                self.set_run_text(run, &whole)?;
                return Ok(run);
            }
        }
        let (source, linked) = self.source_at(paragraph, offset, like)?;
        let properties = self.properties_like(source, "rPr", linked)?;
        let run = self.run(properties, text)?;
        let index = self.split_at(paragraph, offset)?;
        self.doc.insert(paragraph, index, run)?;
        Ok(run)
    }

    /// Removes the text of one paragraph from `from` to `to`, and gives the
    /// properties of the first of it.
    pub fn delete_in(
        &mut self,
        paragraph: NodeId,
        from: usize,
        to: usize,
    ) -> Result<Option<NodeId>, PptxError> {
        if from >= to {
            return Ok(None);
        }
        self.split_at(paragraph, to)?;
        self.split_at(paragraph, from)?;
        let gone: Vec<Item> = self
            .items(paragraph)
            .into_iter()
            .filter(|i| i.start >= from && i.end <= to && i.end > i.start)
            .collect();
        let first = gone.first().and_then(|i| self.properties_of(i.node));
        let first = first.map(|p| copy(self.doc, p));
        for item in gone {
            self.doc.remove(item.node)?;
        }
        if self.items(paragraph).iter().all(|i| i.start == i.end) {
            // An empty paragraph keeps the style of what stood in it.
            for item in self.items(paragraph) {
                self.doc.remove(item.node)?;
            }
            self.set_end(paragraph, first)?;
        }
        Ok(first)
    }

    /// Ends the paragraph at `offset`; what follows starts a new one with the
    /// same properties.
    pub fn split_paragraph(&mut self, index: usize, offset: usize) -> Result<(), PptxError> {
        let paragraph = self.check(TextPosition {
            paragraph: index,
            offset,
        })?;
        let at = self.split_at(paragraph, offset)?;
        let second = self.create("p")?;
        if let Some(properties) = self.drawing_child(paragraph, "pPr") {
            let properties = copy(self.doc, properties);
            self.append(second, properties)?;
        }
        for (position, child) in elements(self.doc, paragraph).into_iter().enumerate() {
            if position >= at && !is_a(self.doc, child, "pPr") {
                let end = self.doc.children(second).count();
                self.doc.move_to(child, second, end)?;
            }
        }
        let last = self.items(paragraph).last().map(|i| i.node);
        let first = self.items(second).first().map(|i| i.node);
        match last {
            Some(last) => {
                let properties = self.properties_of(last);
                self.set_end(paragraph, properties)?;
            }
            None => {
                let source = first
                    .and_then(|n| self.properties_of(n))
                    .or_else(|| self.drawing_child(second, "endParaRPr"));
                self.set_end(paragraph, source)?;
            }
        }
        if first.is_none() && self.drawing_child(second, "endParaRPr").is_none() {
            let source = self.drawing_child(paragraph, "endParaRPr");
            self.set_end(second, source)?;
        }
        let place = index_of(self.doc, self.node, paragraph) + 1;
        Ok(self.doc.insert(self.node, place, second)?)
    }

    /// Joins the paragraph after `index` to it. The first one's properties
    /// stand, unless it is empty.
    pub fn join(&mut self, index: usize) -> Result<(), PptxError> {
        let first = self.paragraph(index)?;
        let second = self.paragraph(index + 1)?;
        if self.items(first).is_empty() {
            return Ok(self.doc.remove(first)?);
        }
        if let Some(end) = self.drawing_child(first, "endParaRPr") {
            self.doc.remove(end)?;
        }
        for child in elements(self.doc, second) {
            if !is_a(self.doc, child, "pPr") {
                let end = self.doc.children(first).count();
                self.doc.move_to(child, first, end)?;
            }
        }
        Ok(self.doc.remove(second)?)
    }

    /// Removes the text between two places, joining what is left of the
    /// paragraphs at its ends, and gives the properties of the first of it.
    pub fn delete(
        &mut self,
        from: TextPosition,
        to: TextPosition,
    ) -> Result<Option<NodeId>, PptxError> {
        let first = self.check(from)?;
        let last = self.check(to)?;
        if from.paragraph == to.paragraph {
            return self.delete_in(first, from.offset, to.offset);
        }
        let length = self.text(first).len();
        let style = self.delete_in(first, from.offset, length)?;
        let tail = self.delete_in(last, 0, to.offset)?;
        for index in (from.paragraph + 1..to.paragraph).rev() {
            let paragraph = self.paragraph(index)?;
            self.doc.remove(paragraph)?;
        }
        self.join(from.paragraph)?;
        Ok(style.or(tail))
    }

    /// The text between two places, paragraphs on lines of their own.
    pub fn between(&self, from: TextPosition, to: TextPosition) -> Result<String, PptxError> {
        let mut out = String::new();
        for index in from.paragraph..=to.paragraph {
            let paragraph = self.paragraph(index)?;
            let text = self.text(paragraph);
            let start = if index == from.paragraph {
                from.offset
            } else {
                0
            };
            let end = if index == to.paragraph {
                to.offset
            } else {
                text.len()
            };
            out.push_str(text.get(start..end).ok_or(PptxError::BadPosition)?);
            if index < to.paragraph {
                out.push('\n');
            }
        }
        Ok(out)
    }
}

/// Whether the element is DrawingML's `local`.
pub(super) fn is_a(doc: &XmlDoc, node: NodeId, local: &str) -> bool {
    xml::local(doc, node) == local && xml::is_drawing(doc, node)
}

/// Whether a paragraph's child is an equation, as it stands or as alternate
/// content.
fn is_equation(doc: &XmlDoc, node: NodeId) -> bool {
    kernkraft_math::is_math(doc, node)
        || (xml::local(doc, node) == "AlternateContent" && super::equation::holds(doc, node))
}
