// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Reading. roxmltree says whether the document is well formed and keeps to
//! XML namespaces; the tree is then taken from the same characters, piece by
//! piece, so that each piece can be written back as it was.

use std::collections::HashMap;
use std::sync::Arc;

use roxmltree::Document;

use super::{Attribute, Content, Element, Encoding, NodeId, XmlDoc};
use crate::{Limits, OpcError};

/// The name an error carries when nothing says which part was read.
const UNNAMED: &str = "XML";

fn malformed(why: impl ToString) -> OpcError {
    OpcError::Malformed {
        part: UNNAMED.to_owned(),
        why: why.to_string(),
    }
}

/// The characters of the document, and how they were stored.
fn decode(bytes: &[u8]) -> Option<(String, Encoding)> {
    let utf16 = |rest: &[u8], unit: fn([u8; 2]) -> u16| {
        let (units, odd) = rest.as_chunks::<2>();
        let units: Vec<u16> = units.iter().map(|c| unit(*c)).collect();
        String::from_utf16(&units).ok().filter(|_| odd.is_empty())
    };
    match bytes {
        [0xFF, 0xFE, rest @ ..] => Some((utf16(rest, u16::from_le_bytes)?, Encoding::Utf16Le)),
        [0xFE, 0xFF, rest @ ..] => Some((utf16(rest, u16::from_be_bytes)?, Encoding::Utf16Be)),
        _ => {
            let (marked, bytes) = match bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]) {
                Some(rest) => (true, rest),
                None => (false, bytes),
            };
            let text = std::str::from_utf8(bytes).ok()?;
            Some((text.to_owned(), Encoding::Utf8 { marked }))
        }
    }
}

pub(super) fn document(bytes: &[u8], limits: &Limits) -> Result<XmlDoc, OpcError> {
    let (text, encoding) = decode(bytes).ok_or_else(|| malformed("not UTF-8 or UTF-16"))?;
    let depth = usize::try_from(limits.max_xml_depth).unwrap_or(usize::MAX);
    if kernkraft_syntax::xml_too_deep(&text, depth).is_some() {
        return Err(OpcError::TooLarge { what: "XML depth" });
    }
    // Counted before anything is built for them. In well formed XML a `<`
    // outside comments and CDATA starts a tag or an instruction.
    let elements = text
        .as_bytes()
        .windows(2)
        .filter(|w| w[0] == b'<' && !matches!(w[1], b'/' | b'!' | b'?'))
        .count();
    if elements > usize::try_from(limits.max_xml_elements).unwrap_or(usize::MAX) {
        return Err(OpcError::TooLarge {
            what: "XML elements",
        });
    }
    // A DTD is refused by default, so no entity can be declared.
    Document::parse(&text).map_err(malformed)?;
    tree(&text, encoding)
}

fn is_space(c: char) -> bool {
    matches!(c, ' ' | '\t' | '\r' | '\n')
}

/// How far `rest` reaches up to and including `end`.
fn through(rest: &str, end: &str) -> Result<usize, OpcError> {
    rest.find(end)
        .map(|at| at + end.len())
        .ok_or_else(|| malformed("it ends inside markup"))
}

fn tree(text: &str, encoding: Encoding) -> Result<XmlDoc, OpcError> {
    let mut doc = XmlDoc {
        encoding,
        prolog: String::new(),
        epilog: String::new(),
        elements: Default::default(),
        root: NodeId(0),
    };
    let mut open: Vec<NodeId> = Vec::new();
    let mut at = 0;
    while at < text.len() {
        let rest = &text[at..];
        let parent = open.last().copied();
        let comment = rest.starts_with("<!--");
        let instruction = rest.starts_with("<?");
        let length = if comment || instruction {
            let length = through(rest, if comment { "-->" } else { "?>" })?;
            if let Some(parent) = parent {
                doc.element_mut(parent).content.push(Content::Other {
                    raw: rest[..length].to_owned(),
                    chars: None,
                });
            }
            length
        } else if let Some(inner) = rest.strip_prefix("<![CDATA[") {
            let length = through(rest, "]]>")?;
            let parent = parent.ok_or_else(|| malformed("CDATA outside the root"))?;
            let inner = &inner[..length - "<![CDATA[]]>".len()];
            doc.element_mut(parent).content.push(Content::Other {
                raw: rest[..length].to_owned(),
                chars: Some(line_ends(inner)),
            });
            length
        } else if rest.starts_with("</") {
            let length = through(rest, ">")?;
            let ended = open
                .pop()
                .ok_or_else(|| malformed("an end without a start"))?;
            doc.element_mut(ended).end_tag = Some(rest[..length].to_owned());
            if open.is_empty() {
                rest[length..].clone_into(&mut doc.epilog);
                return Ok(doc);
            }
            length
        } else if rest.starts_with('<') {
            let (mut element, length, empty) = start_tag(rest)?;
            element.parent = parent;
            let id = NodeId(doc.elements.len());
            doc.elements.push(Arc::new(element));
            resolve(&mut doc, id);
            match parent {
                Some(parent) => doc.element_mut(parent).content.push(Content::Element(id)),
                None => {
                    text[..at].clone_into(&mut doc.prolog);
                    doc.root = id;
                }
            }
            if !empty {
                open.push(id);
            } else if parent.is_none() {
                rest[length..].clone_into(&mut doc.epilog);
                return Ok(doc);
            }
            length
        } else if let Some(parent) = parent {
            let length = rest.find('<').unwrap_or(rest.len());
            let raw = &rest[..length];
            let chars = characters(raw, false)?;
            doc.element_mut(parent).content.push(Content::Other {
                raw: raw.to_owned(),
                chars: Some(chars),
            });
            length
        } else {
            // Space before the root element.
            rest.chars().next().map_or(1, char::len_utf8)
        };
        at += length;
    }
    Err(malformed("it has no end"))
}

/// The element a start tag opens, the tag's length, and whether the tag is
/// the whole element.
fn start_tag(rest: &str) -> Result<(Element, usize, bool), OpcError> {
    let broken = || malformed("a start tag is not complete");
    let name_end = |text: &str| {
        text.find(|c| is_space(c) || matches!(c, '/' | '>' | '='))
            .ok_or_else(broken)
    };
    let split = |name: &str| match name.split_once(':') {
        Some((prefix, local)) => (prefix.to_owned(), local.to_owned()),
        None => (String::new(), name.to_owned()),
    };
    let mut at = 1;
    let length = name_end(&rest[at..])?;
    let (prefix, local) = split(&rest[at..at + length]);
    at += length;
    let mut attributes = Vec::new();
    loop {
        let after = rest[at..].trim_start_matches(is_space);
        let lead = &rest[at..rest.len() - after.len()];
        at += lead.len();
        let empty = after.starts_with("/>");
        if empty || after.starts_with('>') {
            let element = Element {
                parent: None,
                namespace: None,
                prefix,
                local,
                attributes,
                tail: lead.to_owned(),
                content: Vec::new(),
                end_tag: None,
            };
            return Ok((element, at + if empty { 2 } else { 1 }, empty));
        }
        let length = name_end(after)?;
        let (prefix, local) = split(&after[..length]);
        let value_from = after[length..].find(['"', '\'']).ok_or_else(broken)?;
        let equals = &after[length..length + value_from];
        let quote = if after[length + value_from..].starts_with('"') {
            '"'
        } else {
            '\''
        };
        let start = length + value_from + 1;
        let raw = &after[start..start + after[start..].find(quote).ok_or_else(broken)?];
        attributes.push(Attribute {
            lead: lead.to_owned(),
            prefix,
            local,
            equals: equals.to_owned(),
            quote,
            raw: raw.to_owned(),
            value: characters(raw, true)?,
            namespace: None,
            named: Vec::new(),
        });
        at += start + raw.len() + 1;
    }
}

/// Gives a freshly read element and its attributes their namespaces.
fn resolve(doc: &mut XmlDoc, id: NodeId) {
    let element = doc.element(id);
    let namespace = doc.bound(id, &element.prefix).map(str::to_owned);
    // Each prefix is looked up once: an element may hold very many attributes.
    let mut seen: HashMap<&str, Option<String>> = element
        .attributes
        .iter()
        .filter_map(|a| {
            let declared = Some(a.value.clone()).filter(|v| !v.is_empty());
            a.declares().map(|prefix| (prefix, declared))
        })
        .collect();
    let attributes: Vec<Option<String>> = element
        .attributes
        .iter()
        .map(|a| match a.prefix.as_str() {
            // The default namespace is not an attribute's.
            "" | "xmlns" => None,
            prefix => seen
                .entry(prefix)
                .or_insert_with(|| doc.bound(id, prefix).map(str::to_owned))
                .clone(),
        })
        .collect();
    let element = doc.element_mut(id);
    element.namespace = namespace;
    for (attribute, namespace) in element.attributes.iter_mut().zip(attributes) {
        attribute.namespace = namespace;
    }
    let named: Vec<Vec<(String, String)>> = doc
        .element(id)
        .attributes
        .iter()
        .map(|a| doc.named_prefixes(id, a.namespace.as_deref(), &a.local, &a.value))
        .collect();
    for (attribute, named) in doc.element_mut(id).attributes.iter_mut().zip(named) {
        attribute.named = named;
    }
}

/// XML reads every line end as one newline.
fn line_ends(raw: &str) -> String {
    raw.replace("\r\n", "\n").replace('\r', "\n")
}

/// The characters that `raw` stands for, in text or in an attribute value,
/// where a space character stands for a plain space.
fn characters(raw: &str, attribute: bool) -> Result<String, OpcError> {
    let mut out = String::with_capacity(raw.len());
    let lines = line_ends(raw);
    let mut rest = lines.as_str();
    while let Some(at) = rest.find('&') {
        push(&mut out, &rest[..at], attribute);
        let end = through(&rest[at..], ";")?;
        let name = &rest[at + 1..at + end - 1];
        let code = |digits: &str, radix| u32::from_str_radix(digits, radix).ok();
        let found = match name {
            "amp" => Some('&'),
            "lt" => Some('<'),
            "gt" => Some('>'),
            "quot" => Some('"'),
            "apos" => Some('\''),
            _ => match name.strip_prefix('#') {
                Some(number) => match number.strip_prefix('x') {
                    Some(hex) => code(hex, 16),
                    None => code(number, 10),
                }
                .and_then(char::from_u32),
                None => None,
            },
        };
        out.push(found.ok_or_else(|| malformed(format!("unknown reference &{name};")))?);
        rest = &rest[at + end..];
    }
    push(&mut out, rest, attribute);
    Ok(out)
}

fn push(out: &mut String, literal: &str, attribute: bool) {
    if attribute {
        out.extend(literal.chars().map(|c| if is_space(c) { ' ' } else { c }));
    } else {
        out.push_str(literal);
    }
}
