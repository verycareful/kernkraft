// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! XHTML and XML read with the place of everything in the source, so that an
//! edit can replace only the characters it changes. Books are often not well
//! formed (HTML's names for characters with no document type, `<br>` never
//! closed, a stray end tag), so the reader takes what it can: nothing is
//! refused but a tree too deep.

use std::collections::HashMap;
use std::ops::Range;
use std::sync::OnceLock;

use crate::EpubError;

/// Which rules a document is read by.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Dialect {
    /// A content or navigation document: HTML's void and raw text elements.
    Html,
    /// The package's own XML, where every element is what it is written as.
    Xml,
}

/// Elements that hold nothing and are never closed (HTML, "void elements").
const VOID: [&str; 13] = [
    "area", "base", "br", "col", "embed", "hr", "img", "input", "link", "meta", "source", "track",
    "wbr",
];

/// Elements whose content is not markup.
const RAW: [&str; 2] = ["script", "style"];

pub(crate) type Id = usize;

#[derive(Debug)]
pub(crate) enum Kind {
    Element {
        /// The name as written, with its prefix.
        name: String,
        /// Names as written; values with references read.
        attributes: Vec<(String, String)>,
        /// The start tag, or the whole of an empty element.
        start: Range<usize>,
        /// The end tag; `None` for `<a/>`, a void element or one not closed.
        end: Option<Range<usize>>,
    },
    /// Characters between tags, as they are written.
    Text,
    /// A CDATA section, delimiters included.
    CData,
}

#[derive(Debug)]
pub(crate) struct Node {
    pub kind: Kind,
    pub span: Range<usize>,
    pub parent: Option<Id>,
    pub children: Vec<Id>,
}

#[derive(Debug)]
pub(crate) struct Markup {
    pub source: String,
    nodes: Vec<Node>,
    /// The nodes at the top, outside every element.
    pub top: Vec<Id>,
}

/// The name without its prefix.
pub(crate) fn local(name: &str) -> &str {
    name.rsplit(':').next().unwrap_or(name)
}

impl Markup {
    pub fn parse(
        source: String,
        dialect: Dialect,
        depth_limit: usize,
        entry: &str,
    ) -> Result<Markup, EpubError> {
        let mut reader = Reader {
            dialect,
            nodes: Vec::new(),
            top: Vec::new(),
            open: Vec::new(),
        };
        reader
            .read(&source, depth_limit)
            .map_err(|why| EpubError::Malformed {
                entry: entry.to_owned(),
                why: why.to_owned(),
            })?;
        Ok(Markup {
            source,
            nodes: reader.nodes,
            top: reader.top,
        })
    }

    pub fn node(&self, id: Id) -> &Node {
        &self.nodes[id]
    }

    /// The local name of an element, in lower case.
    pub fn name(&self, id: Id) -> String {
        match &self.nodes[id].kind {
            Kind::Element { name, .. } => local(name).to_ascii_lowercase(),
            _ => String::new(),
        }
    }

    pub fn is_element(&self, id: Id) -> bool {
        matches!(self.nodes[id].kind, Kind::Element { .. })
    }

    /// The value of the first attribute named `name`, prefix and all.
    pub fn attr(&self, id: Id, name: &str) -> Option<&str> {
        match &self.nodes[id].kind {
            Kind::Element { attributes, .. } => attributes
                .iter()
                .find(|(n, _)| n.eq_ignore_ascii_case(name))
                .map(|(_, v)| v.as_str()),
            _ => None,
        }
    }

    /// The first attribute whose local name is `name`, whatever its prefix.
    pub fn attr_local(&self, id: Id, name: &str) -> Option<&str> {
        match &self.nodes[id].kind {
            Kind::Element { attributes, .. } => attributes
                .iter()
                .find(|(n, _)| local(n).eq_ignore_ascii_case(name))
                .map(|(_, v)| v.as_str()),
            _ => None,
        }
    }

    /// `id` and every element it lies in, nearest first.
    pub fn ancestors(&self, id: Id) -> impl Iterator<Item = Id> + '_ {
        std::iter::successors(Some(id), move |&at| self.nodes[at].parent)
    }

    /// Every element, in the order of the source.
    pub fn elements(&self) -> impl Iterator<Item = Id> + '_ {
        (0..self.nodes.len()).filter(|&id| self.is_element(id))
    }

    /// The first element with the local name `name`.
    pub fn first(&self, name: &str) -> Option<Id> {
        self.elements().find(|&id| self.name(id) == name)
    }

    /// The elements with the local name `name` under `id`, itself excluded.
    pub fn descendants<'a>(&'a self, id: Id, name: &'a str) -> impl Iterator<Item = Id> + 'a {
        // Walked from `id` down, so that asking of every element in turn does
        // not take the square of their number.
        let mut open: Vec<Id> = self.nodes[id].children.iter().rev().copied().collect();
        std::iter::from_fn(move || {
            let at = open.pop()?;
            open.extend(self.nodes[at].children.iter().rev().copied());
            Some(at)
        })
        .filter(move |&e| self.name(e) == name)
    }

    pub fn children_named<'a>(&'a self, id: Id, name: &'a str) -> impl Iterator<Item = Id> + 'a {
        self.nodes[id]
            .children
            .iter()
            .copied()
            .filter(move |&c| self.name(c) == name)
    }

    /// The characters an element holds, references read, tags left out.
    pub fn text(&self, id: Id) -> String {
        let mut out = String::new();
        let mut open = vec![id];
        while let Some(at) = open.pop() {
            let node = &self.nodes[at];
            match node.kind {
                Kind::Text => out.push_str(&unescape(&self.source[node.span.clone()])),
                Kind::CData => out.push_str(cdata_inner(&self.source[node.span.clone()])),
                Kind::Element { .. } => open.extend(node.children.iter().rev()),
            }
        }
        out
    }

    /// The start tag's span, and the end tag's where there is one.
    pub fn tags(&self, id: Id) -> (Range<usize>, Option<Range<usize>>) {
        match &self.nodes[id].kind {
            Kind::Element { start, end, .. } => (start.clone(), end.clone()),
            _ => (self.nodes[id].span.clone(), None),
        }
    }
}

pub(crate) const CDATA_START: &str = "<![CDATA[";
pub(crate) const CDATA_END: &str = "]]>";

fn cdata_inner(raw: &str) -> &str {
    let raw = raw.strip_prefix(CDATA_START).unwrap_or(raw);
    raw.strip_suffix(CDATA_END).unwrap_or(raw)
}

/// HTML's named characters, by name without `&` and `;`.
fn named() -> &'static HashMap<&'static str, &'static str> {
    static NAMED: OnceLock<HashMap<&'static str, &'static str>> = OnceLock::new();
    NAMED.get_or_init(|| {
        entities::ENTITIES
            .iter()
            .filter_map(|e| {
                let name = e.entity.strip_prefix('&')?.strip_suffix(';')?;
                Some((name, e.characters))
            })
            .collect()
    })
}

/// Past HTML's longest name (31 letters) and any number's digits: how far
/// the `;` of a reference is looked for, so that a file of `&` is read once.
const REFERENCE_LENGTH: usize = 40;

/// The reference at the start of `s`: its length and what it stands for.
pub(crate) fn reference(s: &str) -> Option<(usize, String)> {
    let rest = s.strip_prefix('&')?;
    let end = rest
        .bytes()
        .take(REFERENCE_LENGTH)
        .position(|b| b == b';')?;
    let name = &rest[..end];
    let text = if let Some(number) = name.strip_prefix('#') {
        let (digits, radix) = match number.strip_prefix(['x', 'X']) {
            Some(hex) => (hex, 16),
            None => (number, 10),
        };
        if digits.is_empty() || !digits.chars().all(|c| c.is_digit(radix)) {
            return None;
        }
        u32::from_str_radix(digits, radix)
            .ok()
            .and_then(char::from_u32)
            .filter(|&c| c != '\0')?
            .to_string()
    } else {
        (*named().get(name)?).to_owned()
    };
    Some((end + 2, text))
}

/// `s` with its references read; an unknown one stays as written.
pub(crate) fn unescape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(at) = rest.find('&') {
        out.push_str(&rest[..at]);
        rest = &rest[at..];
        match reference(rest) {
            Some((length, text)) => {
                out.push_str(&text);
                rest = &rest[length..];
            }
            None => {
                out.push('&');
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

/// `text` as it is written in an element or a double-quoted attribute.
pub(crate) fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    // A pasted form feed or the like would leave the file no longer XML.
    for c in text.chars().filter(|&c| crate::chapter::allowed_in_xml(c)) {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            c => out.push(c),
        }
    }
    out
}

struct Reader {
    dialect: Dialect,
    nodes: Vec<Node>,
    top: Vec<Id>,
    open: Vec<Id>,
}

fn is_name_start(c: char) -> bool {
    c.is_alphabetic() || c == '_' || c == ':'
}

/// Where `end` closes what starts at `from`, past it; the whole rest when it
/// never does.
fn after(source: &str, from: usize, end: &str) -> usize {
    source[from..]
        .find(end)
        .map_or(source.len(), |at| from + at + end.len())
}

impl Reader {
    fn add(&mut self, kind: Kind, span: Range<usize>) -> Id {
        let id = self.nodes.len();
        let parent = self.open.last().copied();
        self.nodes.push(Node {
            kind,
            span,
            parent,
            children: Vec::new(),
        });
        match parent {
            Some(parent) => self.nodes[parent].children.push(id),
            None => self.top.push(id),
        }
        id
    }

    fn read(&mut self, source: &str, depth_limit: usize) -> Result<(), &'static str> {
        let mut at = 0;
        let mut text_from = 0;
        while at < source.len() {
            let rest = &source[at..];
            let Some(next) = rest.find('<') else { break };
            at += next;
            let rest = &source[at..];
            let second = rest[1..].chars().next();
            let markup = match second {
                Some('!' | '?') => true,
                Some('/') => rest[2..].chars().next().is_some_and(is_name_start),
                Some(c) => is_name_start(c),
                None => false,
            };
            if !markup {
                at += 1;
                continue;
            }
            self.text(text_from, at);
            at = if rest.starts_with("<!--") {
                after(source, at + 4, "-->")
            } else if rest.starts_with(CDATA_START) {
                let end = after(source, at + CDATA_START.len(), CDATA_END);
                self.add(Kind::CData, at..end);
                end
            } else if rest.starts_with("<!") {
                doctype_end(source, at)
            } else if rest.starts_with("<?") {
                after(source, at + 2, "?>")
            } else if rest.starts_with("</") {
                self.end_tag(source, at)
            } else {
                self.start_tag(source, at, depth_limit)?
            };
            text_from = at;
        }
        self.text(text_from, source.len());
        // What was never closed ends where the document does.
        while let Some(id) = self.open.pop() {
            self.nodes[id].span.end = source.len();
        }
        Ok(())
    }

    fn text(&mut self, from: usize, to: usize) {
        if from < to {
            self.add(Kind::Text, from..to);
        }
    }

    fn end_tag(&mut self, source: &str, at: usize) -> usize {
        let end = after(source, at, ">");
        let name = source[at + 2..end]
            .trim_end_matches('>')
            .split_whitespace()
            .next()
            .unwrap_or_default();
        let found = self.open.iter().rposition(|&id| {
            matches!(&self.nodes[id].kind, Kind::Element { name: n, .. } if n.eq_ignore_ascii_case(name))
        });
        // An end tag that opens nothing is left as it is.
        let Some(found) = found else { return end };
        let closed = self.open.split_off(found);
        for (place, id) in closed.into_iter().enumerate().rev() {
            // Those inside it that were never closed end where it does.
            self.nodes[id].span.end = if place == 0 { end } else { at };
            if place == 0 {
                if let Kind::Element { end: tag, .. } = &mut self.nodes[id].kind {
                    *tag = Some(at..end);
                }
            }
        }
        end
    }

    fn start_tag(
        &mut self,
        source: &str,
        at: usize,
        depth_limit: usize,
    ) -> Result<usize, &'static str> {
        let bytes = source.as_bytes();
        let stop = |b: u8| b.is_ascii_whitespace() || b == b'/' || b == b'>';
        let mut cursor = at + 1;
        while cursor < bytes.len() && !stop(bytes[cursor]) {
            cursor += 1;
        }
        let name = source[at + 1..cursor].to_owned();
        let mut attributes = Vec::new();
        let mut empty = false;
        loop {
            while cursor < bytes.len() && bytes[cursor].is_ascii_whitespace() {
                cursor += 1;
            }
            match bytes.get(cursor) {
                None => break,
                Some(b'>') => {
                    cursor += 1;
                    break;
                }
                Some(b'/') => {
                    cursor += 1;
                    if bytes.get(cursor) == Some(&b'>') {
                        cursor += 1;
                        empty = true;
                        break;
                    }
                    continue;
                }
                _ => {}
            }
            let from = cursor;
            cursor += 1;
            while cursor < bytes.len() && !stop(bytes[cursor]) && bytes[cursor] != b'=' {
                cursor += 1;
            }
            let key = source[from..cursor].to_owned();
            while cursor < bytes.len() && bytes[cursor].is_ascii_whitespace() {
                cursor += 1;
            }
            let mut value = String::new();
            if bytes.get(cursor) == Some(&b'=') {
                cursor += 1;
                while cursor < bytes.len() && bytes[cursor].is_ascii_whitespace() {
                    cursor += 1;
                }
                match bytes.get(cursor) {
                    Some(&quote @ (b'"' | b'\'')) => {
                        cursor += 1;
                        let from = cursor;
                        while cursor < bytes.len() && bytes[cursor] != quote {
                            cursor += 1;
                        }
                        value = unescape(&source[from..cursor]);
                        cursor = (cursor + 1).min(bytes.len());
                    }
                    _ => {
                        let from = cursor;
                        while cursor < bytes.len()
                            && !bytes[cursor].is_ascii_whitespace()
                            && bytes[cursor] != b'>'
                        {
                            cursor += 1;
                        }
                        value = unescape(&source[from..cursor]);
                    }
                }
            }
            attributes.push((key, value));
        }
        let lower = local(&name).to_ascii_lowercase();
        let html = self.dialect == Dialect::Html;
        let void = html && VOID.contains(&lower.as_str());
        let raw = html && RAW.contains(&lower.as_str()) && !empty;
        // An XML edit writes inside the tag, so the tag has to be whole.
        if !html && !source[at..cursor].ends_with('>') {
            return Err("a tag is not closed");
        }
        let tag = at..cursor;
        let id = self.add(
            Kind::Element {
                name: name.clone(),
                attributes,
                start: tag.clone(),
                end: None,
            },
            tag,
        );
        if raw {
            // Its content is not read; the end tag closes it.
            let close = format!("</{}", name);
            let from = source[cursor..]
                .find(&close)
                .map_or(source.len(), |found| cursor + found);
            self.open.push(id);
            self.text(cursor, from);
            return Ok(if from == source.len() {
                from
            } else {
                self.end_tag(source, from)
            });
        }
        if void && !empty {
            // `<br></br>` is one element.
            let close = format!("</{name}>");
            if source[cursor..].starts_with(&close) {
                let end = cursor + close.len();
                self.nodes[id].span.end = end;
                if let Kind::Element { end: tag, .. } = &mut self.nodes[id].kind {
                    *tag = Some(cursor..end);
                }
                return Ok(end);
            }
        }
        if !empty && !void {
            self.open.push(id);
            if self.open.len() > depth_limit {
                return Err("its elements nest too deep");
            }
        }
        Ok(cursor)
    }
}

/// The end of a `<!` construct: a document type may hold a bracketed subset.
fn doctype_end(source: &str, at: usize) -> usize {
    let mut depth = 0usize;
    for (offset, c) in source[at..].char_indices() {
        match c {
            '[' => depth += 1,
            ']' => depth = depth.saturating_sub(1),
            '>' if depth == 0 => return at + offset + 1,
            _ => {}
        }
    }
    source.len()
}

/// Replaces the source in `span`.
#[derive(Debug, Clone)]
pub(crate) struct Change {
    pub span: Range<usize>,
    pub text: String,
}

impl Change {
    pub fn insert(at: usize, text: String) -> Change {
        Change { span: at..at, text }
    }
}

/// `source` with `changes` made, or `None` where two of them overlap. At one
/// place, what is inserted comes before what is replaced, in the order given.
pub(crate) fn splice(source: &str, mut changes: Vec<Change>) -> Option<String> {
    changes.sort_by_key(|c| (c.span.start, c.span.end));
    let mut out = String::with_capacity(source.len());
    let mut at = 0;
    for change in changes {
        if change.span.start < at || change.span.end > source.len() {
            return None;
        }
        out.push_str(&source[at..change.span.start]);
        out.push_str(&change.text);
        at = change.span.end;
    }
    out.push_str(&source[at..]);
    Some(out)
}

impl Markup {
    /// The span of an element with the line it stands on, when it stands on
    /// one alone.
    pub fn line_span(&self, id: Id) -> Range<usize> {
        let span = self.nodes[id].span.clone();
        let before = self.source[..span.start].trim_end_matches([' ', '\t']);
        let after = &self.source[span.end..];
        let rest = after.trim_start_matches([' ', '\t', '\r']);
        match (
            before.ends_with('\n') || before.is_empty(),
            rest.strip_prefix('\n'),
        ) {
            (true, Some(rest)) => before.len()..self.source.len() - rest.len(),
            _ => span,
        }
    }

    /// The white space before an element on its line, with the line break, to
    /// lay a new sibling out the same way.
    pub fn indent(&self, id: Id) -> String {
        let start = self.nodes[id].span.start;
        let before = &self.source[..start];
        let bare = before.trim_end_matches([' ', '\t']);
        match bare.ends_with('\n') {
            true => format!("\n{}", &before[bare.len()..]),
            false => String::new(),
        }
    }

    /// The change that puts `elements`, written source, after the last child
    /// of `parent`.
    pub fn append(&self, parent: Id, elements: &str) -> Change {
        let (start, end) = self.tags(parent);
        if let Some(end) = end {
            let last = self.nodes[parent]
                .children
                .iter()
                .rev()
                .copied()
                .find(|&c| self.is_element(c));
            return match last {
                Some(last) => {
                    let indent = self.indent(last);
                    Change::insert(self.nodes[last].span.end, format!("{indent}{elements}"))
                }
                None => Change::insert(end.start, elements.to_owned()),
            };
        }
        // `<a/>` is opened to hold them.
        let name = match &self.nodes[parent].kind {
            Kind::Element { name, .. } => name.clone(),
            _ => String::new(),
        };
        match self.source[start.clone()].ends_with("/>") {
            true => Change {
                span: start.end - 2..start.end,
                text: format!(">{elements}</{name}>"),
            },
            false => Change::insert(self.nodes[parent].span.end, format!("{elements}</{name}>")),
        }
    }

    /// The change that puts `elements` before the element `next`.
    pub fn before(&self, next: Id, elements: &str) -> Change {
        let indent = self.indent(next);
        Change::insert(self.nodes[next].span.start, format!("{elements}{indent}"))
    }

    /// The change that sets the characters an element holds.
    pub fn set_text(&self, id: Id, text: &str) -> Change {
        let (start, end) = self.tags(id);
        match end {
            Some(end) => Change {
                span: start.end..end.start,
                text: escape(text),
            },
            None => self.append(id, &escape(text)),
        }
    }

    /// The change that gives an element's attribute a value, adding it where
    /// the element has none.
    pub fn set_attr(&self, id: Id, name: &str, value: &str) -> Change {
        let (start, _) = self.tags(id);
        let tag = &self.source[start.clone()];
        let written = escape(value);
        match attribute_span(tag, name) {
            Some(span) => Change {
                span: start.start + span.start..start.start + span.end,
                text: written,
            },
            None => {
                // A tag the file cuts off has nothing to step back over,
                // and stepping back could land inside a character.
                let close = if tag.ends_with("/>") {
                    2
                } else {
                    usize::from(tag.ends_with('>'))
                };
                Change::insert(start.end - close, format!(" {name}=\"{written}\""))
            }
        }
    }

    /// The change that takes an attribute off an element, where it has it.
    pub fn remove_attr(&self, id: Id, name: &str) -> Option<Change> {
        let (start, _) = self.tags(id);
        let tag = &self.source[start.clone()];
        let value = attribute_span(tag, name)?;
        let from = tag[..tag[..value.start].rfind(name)?].trim_end().len();
        Some(Change {
            // The value's closing quote goes too.
            span: start.start + from..start.start + value.end + 1,
            text: String::new(),
        })
    }

    /// The prefix of an element's name, with its colon.
    pub fn prefix(&self, id: Id) -> String {
        match &self.nodes[id].kind {
            Kind::Element { name, .. } => name
                .rsplit_once(':')
                .map_or(String::new(), |(prefix, _)| format!("{prefix}:")),
            _ => String::new(),
        }
    }
}

/// A start tag with the attribute `name` taken out, with its space.
pub(crate) fn without_attribute(tag: &str, name: &str) -> String {
    let Some(value) = attribute_span(tag, name) else {
        return tag.to_owned();
    };
    let key = tag[..value.start]
        .rfind(|c: char| c.eq_ignore_ascii_case(&'='))
        .and_then(|equals| {
            let before = tag[..equals].trim_end();
            before.rfind(|c: char| c.is_ascii_whitespace())
        });
    let quoted = tag[value.end..].starts_with(['"', '\'']);
    let end = value.end + usize::from(quoted);
    match key {
        Some(start) => format!("{}{}", &tag[..start], &tag[end..]),
        None => tag.to_owned(),
    }
}

/// Where the value of the attribute `name` lies in a start tag.
fn attribute_span(tag: &str, name: &str) -> Option<Range<usize>> {
    let bytes = tag.as_bytes();
    let mut at = tag.find(|c: char| c.is_ascii_whitespace())?;
    loop {
        while at < bytes.len() && (bytes[at].is_ascii_whitespace() || bytes[at] == b'/') {
            at += 1;
        }
        let from = at;
        while at < bytes.len()
            && !bytes[at].is_ascii_whitespace()
            && !matches!(bytes[at], b'=' | b'>' | b'/')
        {
            at += 1;
        }
        if from == at {
            return None;
        }
        let key = &tag[from..at];
        while at < bytes.len() && bytes[at].is_ascii_whitespace() {
            at += 1;
        }
        if bytes.get(at) != Some(&b'=') {
            continue;
        }
        at += 1;
        while at < bytes.len() && bytes[at].is_ascii_whitespace() {
            at += 1;
        }
        let quote = *bytes.get(at)?;
        let (value_from, value_end) = if quote == b'"' || quote == b'\'' {
            let from = at + 1;
            let end = from + tag[from..].find(char::from(quote))?;
            at = end + 1;
            (from, end)
        } else {
            let from = at;
            while at < bytes.len() && !bytes[at].is_ascii_whitespace() && bytes[at] != b'>' {
                at += 1;
            }
            (from, at)
        };
        if key.eq_ignore_ascii_case(name) {
            return Some(value_from..value_end);
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;

    fn read(s: &str) -> Markup {
        Markup::parse(s.to_owned(), Dialect::Html, 100, "t").unwrap()
    }

    #[test]
    fn spans_are_the_source_s_own() {
        let m = read("<?xml?><!DOCTYPE html [<!ENTITY a \"b\">]><p a='1 &amp; 2'>x<br>y</p>");
        let p = m.first("p").unwrap();
        assert_eq!(
            &m.source[m.node(p).span.clone()],
            "<p a='1 &amp; 2'>x<br>y</p>"
        );
        assert_eq!(m.attr(p, "a"), Some("1 & 2"));
        assert_eq!(m.text(p), "xy");
    }

    #[test]
    fn what_is_not_well_formed_is_still_read() {
        let m = read("<body></i><p>a <3 <b>c</p><p>d</body>");
        let ps: Vec<String> = m
            .elements()
            .filter(|&e| m.name(e) == "p")
            .map(|p| m.text(p))
            .collect();
        assert_eq!(ps, ["a <3 c", "d"]);
    }

    #[test]
    fn a_script_s_content_is_not_markup() {
        let m = read("<body><script>if (a<b) {}</script><p>t</p></body>");
        assert_eq!(m.elements().filter(|&e| m.name(e) == "b").count(), 0);
        assert_eq!(m.text(m.first("p").unwrap()), "t");
    }

    #[test]
    fn references_of_every_kind_are_read() {
        assert_eq!(
            unescape("&eacute;&#233;&#xE9;&nbsp;&amp;&bogus;&#0;"),
            "ééé\u{a0}&&bogus;&#0;"
        );
    }

    #[test]
    fn a_tree_too_deep_is_refused() {
        let deep = "<a>".repeat(20);
        assert!(Markup::parse(deep, Dialect::Html, 10, "t").is_err());
    }

    #[test]
    fn xml_has_no_void_or_raw_elements() {
        let m = Markup::parse("<meta>a</meta><br></br>".to_owned(), Dialect::Xml, 10, "t").unwrap();
        assert_eq!(m.text(m.first("meta").unwrap()), "a");
        let m = read("<br></br>x");
        assert_eq!(
            &m.source[m.node(m.first("br").unwrap()).span.clone()],
            "<br></br>"
        );
    }
}
