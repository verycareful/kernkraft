//! Animations a file holds twice: a newer form in `mc:Choice` and a plain one
//! in `mc:Fallback`, around the whole timing or around parts of it. A change
//! is made to each of the two.

use std::collections::BTreeMap;

use kernkraft_opc::{NodeId, XmlDoc};

use super::slides::graft;
use super::timing::under;
use crate::xml;
use crate::PptxError;

const COMPATIBILITY: &str = "http://schemas.openxmlformats.org/markup-compatibility/2006";

/// Which of the two forms of the timing.
#[derive(Clone, Copy, PartialEq)]
pub(super) enum Branch {
    Choice,
    Fallback,
}

/// The children of the slide that are its timing: `p:timing`, or the
/// `mc:AlternateContent` holding it.
pub(super) fn timings(doc: &XmlDoc) -> Vec<NodeId> {
    doc.children(doc.root())
        .filter(|&c| {
            xml::local(doc, c) == "timing"
                || (xml::local(doc, c) == "AlternateContent"
                    && under(doc, c)
                        .into_iter()
                        .any(|n| xml::local(doc, n) == "timing"))
        })
        .collect()
}

/// The first `mc:AlternateContent` in or around the timing.
fn wrapper(doc: &XmlDoc) -> Option<NodeId> {
    timings(doc)
        .into_iter()
        .flat_map(|t| under(doc, t))
        .find(|&n| xml::local(doc, n) == "AlternateContent")
}

/// Whether any of the slide's animations are held twice.
pub(super) fn held_twice(doc: &XmlDoc) -> bool {
    wrapper(doc).is_some()
}

/// The slide as one reader sees it: each wrapper replaced by what its
/// `branch` holds.
pub(super) fn view(doc: &XmlDoc, branch: Branch) -> Result<XmlDoc, PptxError> {
    let mut view = doc.clone();
    while let Some(found) = wrapper(&view) {
        let choices: Vec<NodeId> = view
            .children(found)
            .filter(|&c| xml::local(&view, c) == "Choice")
            .collect();
        if choices.len() > 1 {
            return Err(PptxError::Unsupported(
                "animations with more than two forms".to_owned(),
            ));
        }
        let held = match branch {
            Branch::Choice => choices.first().copied(),
            Branch::Fallback => view
                .children(found)
                .find(|&c| xml::local(&view, c) == "Fallback"),
        };
        let mut holder = view.root();
        let mut at = 0;
        for parent in under(&view, view.root()) {
            if let Some(place) = view.children(parent).position(|c| c == found) {
                holder = parent;
                at = place;
                break;
            }
        }
        let inside: Vec<NodeId> = held.map_or_else(Vec::new, |h| view.children(h).collect());
        for (offset, node) in inside.into_iter().enumerate() {
            view.move_to(node, holder, at + offset)?;
        }
        view.remove(found)?;
    }
    Ok(view)
}

/// The prefixes the wrappers ask a reader to know, with their namespaces.
fn required(doc: &XmlDoc) -> BTreeMap<String, String> {
    let mut found = BTreeMap::new();
    for node in timings(doc).into_iter().flat_map(|t| under(doc, t)) {
        if xml::local(doc, node) != "Choice" {
            continue;
        }
        for prefix in xml::attr(doc, node, "Requires")
            .unwrap_or_default()
            .split_whitespace()
        {
            if let Some(namespace) = doc.namespace_of(node, prefix) {
                found.insert(prefix.to_owned(), namespace.to_owned());
            }
        }
    }
    found
}

/// The highest id of a time node.
fn highest(doc: &XmlDoc) -> u32 {
    timings(doc)
        .into_iter()
        .flat_map(|t| under(doc, t))
        .filter(|&n| xml::local(doc, n) == "cTn")
        .filter_map(|n| xml::number(doc, n, "id"))
        .max()
        .unwrap_or(0)
}

/// Runs `edit` on each of the two forms, so that both take the same new ids,
/// and writes them back as `doc`'s timing. A change the fallback cannot take
/// leaves it as it was.
pub(super) fn change(
    doc: &mut XmlDoc,
    choice: impl FnOnce(&mut XmlDoc) -> Result<(), PptxError>,
    fallback: impl FnOnce(&mut XmlDoc, &XmlDoc) -> Result<(), PptxError>,
) -> Result<(), PptxError> {
    let requires = required(doc);
    let mut newer = view(doc, Branch::Choice)?;
    let mut plain = view(doc, Branch::Fallback)?;
    let seen = newer.clone();
    let top = highest(&newer).max(highest(&plain));
    let marks = [mark(&mut newer, top)?, mark(&mut plain, top)?];
    choice(&mut newer)?;
    let mut changed = plain.clone();
    if fallback(&mut changed, &seen).is_ok() {
        plain = changed;
    }
    for (view, mark) in [&mut newer, &mut plain].into_iter().zip(marks) {
        if let Some(mark) = mark.filter(|&m| under(view, view.root()).contains(&m)) {
            view.remove(mark)?;
        }
    }
    // With no timing left in either form there is nothing to hold twice.
    if [&newer, &plain]
        .iter()
        .any(|form| xml::child(form, form.root(), "timing").is_some())
    {
        wrap(&mut newer, &plain, &requires)?;
    }
    *doc = newer;
    Ok(())
}

/// A time node that stands for the highest id of either form while they are
/// changed.
fn mark(doc: &mut XmlDoc, id: u32) -> Result<Option<NodeId>, PptxError> {
    let Some(timing) = xml::child(doc, doc.root(), "timing") else {
        return Ok(None);
    };
    let at = doc.children(timing).count();
    let made = graft(doc, timing, at, &format!("<p:cTn id=\"{id}\"/>"))?;
    Ok(made.first().copied())
}

/// Puts the timing of `newer` and that of `plain` into one wrapper in
/// `newer`.
fn wrap(
    newer: &mut XmlDoc,
    plain: &XmlDoc,
    requires: &BTreeMap<String, String>,
) -> Result<(), PptxError> {
    let root = newer.root();
    let own = xml::child(newer, root, "timing");
    let at = own
        .and_then(|t| newer.children(root).position(|c| c == t))
        .or_else(|| {
            newer
                .children(root)
                .position(|c| xml::local(newer, c) == "extLst")
        })
        .unwrap_or_else(|| newer.children(root).count());
    let declared: String = requires
        .iter()
        .map(|(prefix, namespace)| format!(" xmlns:{prefix}=\"{namespace}\""))
        .collect();
    let names: Vec<&str> = requires.keys().map(String::as_str).collect();
    let text = format!(
        "<mc:AlternateContent xmlns:mc=\"{COMPATIBILITY}\"><mc:Choice{declared} Requires=\"{}\"/>\
         <mc:Fallback/></mc:AlternateContent>",
        names.join(" ")
    );
    let wrapper = graft(newer, root, at, &text)?
        .first()
        .copied()
        .ok_or(PptxError::BadPosition)?;
    let parts: Vec<NodeId> = newer.children(wrapper).collect();
    let [choice, fallback] = parts[..] else {
        return Err(PptxError::BadPosition);
    };
    if let Some(own) = own {
        newer.move_to(own, choice, 0)?;
    }
    if let Some(other) = xml::child(plain, plain.root(), "timing") {
        let copy = newer.import(plain, other);
        newer.insert(fallback, 0, copy)?;
    }
    Ok(())
}
