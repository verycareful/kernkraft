// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Headers, footers, dates and slide numbers (ECMA-376 Part 1, 19.3.1.25,
//! `hf`, and the `dt`, `ftr`, `hdr` and `sldNum` placeholders). A slide shows
//! each as a placeholder of its own; the master's `hf` says which a new slide
//! gets.

use kernkraft_opc::{Name, NodeId, PartName, XmlDoc};

use crate::deck::{Part, SlideId};
use crate::shapes::{self, Shape};
use crate::xml;
use crate::{fields, Deck, PptxError};

use super::slides::{before, escape, graft, greatest_id, top_shapes};
use super::{guid, Drafts, EditSession};

/// The furniture of a slide and of a notes page, in the order PowerPoint
/// writes their placeholders.
const SLIDE_KINDS: [&str; 3] = ["dt", "ftr", "sldNum"];
pub(crate) const NOTES_KINDS: [&str; 4] = ["hdr", "dt", "ftr", "sldNum"];
/// The share of a notes page each of its furniture boxes takes, as
/// PowerPoint's own notes master draws them: 2971800 by 458788 EMU on a page
/// of 6858000 by 9144000.
const NOTES_WIDTH: f64 = 2_971_800.0 / 6_858_000.0;
const NOTES_HEIGHT: f64 = 458_788.0 / 9_144_000.0;

/// The date a page shows.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum DateText {
    /// Today's, in the form of a date field, `datetime1` to `datetime13`.
    Auto { format: String },
    /// As typed.
    Fixed { text: String },
}

/// What a slide or a notes page shows around its content.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct HeaderFooter {
    /// Notes pages and handouts only.
    pub header: Option<String>,
    pub date: Option<DateText>,
    /// The page's number.
    pub number: bool,
    pub footer: Option<String>,
    /// Title slides show none of this.
    pub hide_on_title: bool,
}

/// What one placeholder says.
enum Content {
    Text(String),
    Field { kind: String, value: String },
}

fn content(
    settings: &HeaderFooter,
    kind: &str,
    value: &impl Fn(&str) -> Option<String>,
) -> Option<Content> {
    match kind {
        "hdr" => settings.header.clone().map(Content::Text),
        "ftr" => settings.footer.clone().map(Content::Text),
        "dt" => match settings.date.as_ref()? {
            DateText::Fixed { text } => Some(Content::Text(text.clone())),
            DateText::Auto { format } => Some(Content::Field {
                value: value(format).unwrap_or_default(),
                kind: format.clone(),
            }),
        },
        "sldNum" => settings.number.then(|| Content::Field {
            kind: "slidenum".to_owned(),
            value: value("slidenum").unwrap_or_else(|| "\u{2039}#\u{203a}".to_owned()),
        }),
        _ => None,
    }
}

fn checked(settings: &HeaderFooter) -> Result<(), PptxError> {
    let texts = [&settings.header, &settings.footer];
    let typed = match &settings.date {
        Some(DateText::Fixed { text }) => Some(text),
        Some(DateText::Auto { format }) => {
            let known = format.starts_with("datetime")
                && fields::text(format, 1, jiff::civil::date(2000, 1, 1).at(0, 0, 0, 0)).is_some();
            if !known {
                return Err(PptxError::BadValue(format!("date field {format}")));
            }
            None
        }
        None => None,
    };
    let clean = texts
        .into_iter()
        .flatten()
        .chain(typed)
        // A line end parts the paragraphs of a footer that has several.
        .all(|t| t.chars().all(|c| c == '\n' || !c.is_control()));
    if clean {
        Ok(())
    } else {
        Err(PptxError::BadValue("a control character".to_owned()))
    }
}

/// The shape of a part's tree that is the placeholder of a type.
fn holder(doc: &XmlDoc, kind: &str) -> Option<Shape> {
    top_shapes(doc)
        .into_iter()
        .find(|s| s.placeholder.as_ref().is_some_and(|p| p.kind == kind))
}

fn body(doc: &XmlDoc, node: NodeId) -> Option<NodeId> {
    xml::child(doc, node, "txBody")
}

/// The paragraph that says `content`, written like `look`, a run's or a
/// field's properties.
fn paragraph(content: &Content) -> String {
    match content {
        Content::Text(text) => text
            .split('\n')
            .map(|line| format!("<a:p><a:r><a:t>{}</a:t></a:r></a:p>", escape(line)))
            .collect(),
        Content::Field { kind, value } => format!(
            "<a:p><a:fld id=\"{}\" type=\"{}\"><a:t>{}</a:t></a:fld></a:p>",
            guid(),
            escape(kind),
            escape(value)
        ),
    }
}

/// Makes the placeholder at `node` say `content`, keeping the look of its
/// first run.
fn write(doc: &mut XmlDoc, node: NodeId, content: &Content) -> Result<(), PptxError> {
    // What already says the same keeps its fields, paragraphs and looks.
    if says(doc, node, content) {
        return Ok(());
    }
    let body = match body(doc, node) {
        Some(body) => body,
        None => {
            let at = doc.children(node).count();
            graft(
                doc,
                node,
                at,
                "<p:txBody><a:bodyPr/><a:lstStyle/></p:txBody>",
            )?[0]
        }
    };
    let paragraphs: Vec<NodeId> = doc
        .children(body)
        .filter(|&c| xml::local(doc, c) == "p")
        .collect();
    let first = paragraphs.first().copied();
    let look = first.and_then(|p| {
        doc.children(p)
            .find(|&c| matches!(xml::local(doc, c), "r" | "fld"))
            .and_then(|r| xml::a_child(doc, r, "rPr"))
    });
    let shape = first.and_then(|p| xml::a_child(doc, p, "pPr"));
    let at = first.map_or_else(
        || doc.children(body).count(),
        |p| doc.children(body).position(|c| c == p).unwrap_or_default(),
    );
    for made in graft(doc, body, at, &paragraph(content))? {
        let run = doc.children(made).next();
        if let (Some(look), Some(run)) = (look, run) {
            let copy = super::body::copy(doc, look);
            doc.insert(run, 0, copy)?;
        }
        if let Some(shape) = shape {
            let copy = super::body::copy(doc, shape);
            doc.insert(made, 0, copy)?;
        }
    }
    for old in paragraphs {
        doc.remove(old)?;
    }
    Ok(())
}

/// Whether the placeholder at `node` already says `content`. A field among
/// words counts as whatever the words give there: a slide number differs
/// from slide to slide.
fn says(doc: &XmlDoc, node: NodeId, content: &Content) -> bool {
    match (read(doc, node), content) {
        (Some(Content::Field { kind, .. }), Content::Field { kind: wanted, .. }) => kind == *wanted,
        (Some(Content::Text(_)), Content::Text(wanted)) => {
            body(doc, node).is_some_and(|body| fits(&fixed_parts(doc, body), wanted))
        }
        _ => false,
    }
}

fn push_last(parts: &mut [String], text: &str) {
    if let Some(last) = parts.last_mut() {
        last.push_str(text);
    }
}

/// The words of a body cut at each field.
fn fixed_parts(doc: &XmlDoc, body: NodeId) -> Vec<String> {
    let mut parts = vec![String::new()];
    let paragraphs = doc.children(body).filter(|&c| xml::local(doc, c) == "p");
    for (number, paragraph) in paragraphs.enumerate() {
        if number > 0 {
            push_last(&mut parts, "\n");
        }
        for child in doc.children(paragraph) {
            let text = xml::a_child(doc, child, "t").map(|t| doc.text(t));
            match xml::local(doc, child) {
                "r" => push_last(&mut parts, &text.unwrap_or_default()),
                "br" => push_last(&mut parts, "\n"),
                "fld" => parts.push(String::new()),
                _ => {}
            }
        }
    }
    parts
}

/// Whether `text` is the fixed `parts` in order with anything between them.
fn fits(parts: &[String], text: &str) -> bool {
    let Some((first, rest)) = parts.split_first() else {
        return false;
    };
    let Some((last, middle)) = rest.split_last() else {
        return first == text;
    };
    let Some(mut left) = text
        .strip_prefix(first.as_str())
        .and_then(|t| t.strip_suffix(last.as_str()))
    else {
        return false;
    };
    middle.iter().all(|part| match left.find(part.as_str()) {
        Some(at) => {
            left = &left[at + part.len()..];
            true
        }
        None => false,
    })
}

/// The words or the field a placeholder shows.
fn read(doc: &XmlDoc, node: NodeId) -> Option<Content> {
    let body = body(doc, node)?;
    // A field alone is the placeholder's content; one among words is part of
    // what they say.
    let shown: Vec<NodeId> = doc
        .children(body)
        .filter(|&c| xml::local(doc, c) == "p")
        .flat_map(|p| doc.children(p))
        .filter(|&c| matches!(xml::local(doc, c), "r" | "fld" | "br"))
        .collect();
    Some(match shown.as_slice() {
        &[field] if xml::local(doc, field) == "fld" => Content::Field {
            kind: xml::attr(doc, field, "type").unwrap_or_default().to_owned(),
            value: xml::a_child(doc, field, "t")
                .map(|t| doc.text(t))
                .unwrap_or_default(),
        },
        _ => Content::Text(shapes::plain_text(doc, body)),
    })
}

/// A placeholder that takes after the one at `like` in `from`.
fn placeholder_xml(from: &XmlDoc, like: &Shape, id: u32) -> Option<String> {
    let ph = xml::path(from, like.node, &["nvSpPr", "nvPr", "ph"])?;
    let attributes: String = ["type", "orient", "sz", "idx"]
        .iter()
        .filter_map(|&name| {
            Some(format!(
                " {name}=\"{}\"",
                escape(xml::attr(from, ph, name)?)
            ))
        })
        .collect();
    Some(format!(
        "<p:sp><p:nvSpPr><p:cNvPr id=\"{id}\" name=\"{}\"/><p:cNvSpPr><a:spLocks noGrp=\"1\"/></p:cNvSpPr>\
         <p:nvPr><p:ph{attributes}/></p:nvPr></p:nvSpPr><p:spPr/><p:txBody><a:bodyPr/><a:lstStyle/><a:p/></p:txBody></p:sp>",
        escape(&like.name)
    ))
}

/// Gives the page its placeholder of a type saying `content`, taken after the
/// first of `sources` that has one, or takes it away. `false` where no source
/// has one to take after.
fn put(
    doc: &mut XmlDoc,
    kind: &str,
    content: Option<&Content>,
    sources: &[&XmlDoc],
) -> Result<bool, PptxError> {
    let Some(content) = content else {
        if let Some(held) = holder(doc, kind) {
            doc.remove(held.node)?;
        }
        return Ok(true);
    };
    let node = match holder(doc, kind) {
        Some(held) => held.node,
        None => {
            let id = greatest_id(doc).saturating_add(1);
            let found = sources
                .iter()
                .find_map(|from| placeholder_xml(from, &holder(from, kind)?, id));
            let Some(made) = found else {
                return Ok(false);
            };
            let tree = shapes::tree(doc).ok_or(PptxError::BadPosition)?;
            let at = before(doc, tree, &["extLst"]);
            graft(doc, tree, at, &made)?[0]
        }
    };
    write(doc, node, content)?;
    Ok(true)
}

/// Whether a layout is of title slides.
fn of_titles(doc: &XmlDoc) -> bool {
    xml::attr(doc, doc.root(), "type") == Some("title")
}

/// Writes the `hf` element of a master or layout, which names the furniture
/// new pages get: `add` makes one where there is none.
fn mark(
    doc: &mut XmlDoc,
    settings: &HeaderFooter,
    header: bool,
    add: bool,
) -> Result<(), PptxError> {
    let top = doc.root();
    let found = match xml::child(doc, top, "hf") {
        Some(found) => found,
        None if add => {
            let at = before(doc, top, &["txStyles", "notesStyle", "extLst"]);
            graft(doc, top, at, "<p:hf/>")?[0]
        }
        None => return Ok(()),
    };
    let shown = [
        ("sldNum", settings.number),
        ("hdr", header && settings.header.is_some()),
        ("ftr", settings.footer.is_some()),
        ("dt", settings.date.is_some()),
    ];
    for (name, on) in shown {
        let attribute = Name {
            namespace: None,
            prefix: "",
            local: name,
        };
        if on {
            // Shown is the default.
            doc.remove_attr(found, None, name);
        } else {
            doc.set_attr(found, attribute, "0")?;
        }
    }
    Ok(())
}

/// The furniture a master's `hf` gives new pages, `None` where it has none.
pub(crate) fn enabled<'a>(master: &XmlDoc, kinds: &[&'a str]) -> Option<Vec<&'a str>> {
    let hf = xml::child(master, master.root(), "hf")?;
    Some(
        kinds
            .iter()
            .copied()
            .filter(|kind| xml::flag(master, hf, kind) != Some(false))
            .collect(),
    )
}

/// What the furniture of a page says now.
fn settings_of(doc: &XmlDoc) -> HeaderFooter {
    let text = |kind| {
        let held = holder(doc, kind)?;
        match read(doc, held.node)? {
            Content::Text(text) => Some(text),
            Content::Field { value, .. } => Some(value),
        }
    };
    let date = holder(doc, "dt").and_then(|held| {
        Some(match read(doc, held.node)? {
            Content::Field { kind, .. } => DateText::Auto { format: kind },
            Content::Text(text) => DateText::Fixed { text },
        })
    });
    HeaderFooter {
        header: text("hdr"),
        date,
        number: holder(doc, "sldNum").is_some(),
        footer: text("ftr"),
        hide_on_title: false,
    }
}

impl Deck {
    /// The presentation's mark that title slides show no furniture.
    fn hides_on_title(&self) -> bool {
        let part = &self.presentation.part;
        xml::flag(&part.doc, part.doc.root(), "showSpecialPlsOnTitleSld") == Some(false)
    }

    /// The date, number and footer a slide shows.
    pub fn header_footer(&self, slide: SlideId) -> Result<HeaderFooter, PptxError> {
        let part = self.part(self.slide_part(slide)?)?;
        Ok(HeaderFooter {
            hide_on_title: self.hides_on_title(),
            ..settings_of(&part.doc)
        })
    }

    /// What the notes pages of the deck show, as the notes master says.
    pub fn notes_header_footer(&self) -> Result<HeaderFooter, PptxError> {
        let Some(name) = self.presentation.part.of_kind("/notesMaster") else {
            return Ok(HeaderFooter::default());
        };
        let master = self.part(name)?;
        let mut settings = settings_of(&master.doc);
        let shown = enabled(&master.doc, &NOTES_KINDS).unwrap_or_default();
        if !shown.contains(&"hdr") {
            settings.header = None;
        }
        if !shown.contains(&"ftr") {
            settings.footer = None;
        }
        if !shown.contains(&"dt") {
            settings.date = None;
        }
        settings.number = shown.contains(&"sldNum");
        Ok(settings)
    }
}

/// A slide's layout and master, as they stand.
struct Chain {
    layout: std::sync::Arc<Part>,
    master: std::sync::Arc<Part>,
}

impl EditSession {
    fn chain_of(&self, part: &Part) -> Result<Chain, PptxError> {
        let missing = |what: &str| PptxError::Malformed {
            part: part.name.as_str().to_owned(),
            why: format!("it has no {what}"),
        };
        let layout = self.deck.part(
            part.of_kind("/slideLayout")
                .ok_or_else(|| missing("layout"))?,
        )?;
        let master = self.deck.part(
            layout
                .of_kind("/slideMaster")
                .ok_or_else(|| missing("slide master"))?,
        )?;
        Ok(Chain { layout, master })
    }

    /// Every master the presentation lists, each with its layouts.
    fn masters(&self) -> Result<Vec<(PartName, Vec<PartName>)>, PptxError> {
        let mut out = Vec::new();
        let presentation = &self.deck.presentation.part;
        for relationship in presentation
            .rels
            .iter()
            .filter(|r| r.kind.ends_with("/slideMaster"))
        {
            let Some(name) = presentation.target(&relationship.id) else {
                continue;
            };
            let master = self.deck.part(name)?;
            let layouts = master
                .rels
                .iter()
                .filter(|r| r.kind.ends_with("/slideLayout"))
                .filter_map(|r| master.target(&r.id).cloned())
                .collect();
            out.push((name.clone(), layouts));
        }
        Ok(out)
    }

    pub(super) fn set_header_footer(
        &mut self,
        drafts: &mut Drafts,
        slides: &[SlideId],
        settings: &HeaderFooter,
    ) -> Result<Vec<SlideId>, PptxError> {
        checked(settings)?;
        let every = slides.is_empty();
        let chosen: Vec<SlideId> = if every {
            self.deck.slides().map(|s| s.id).collect()
        } else {
            slides.to_vec()
        };
        for &slide in &chosen {
            let name = self.deck.slide_part(slide)?.clone();
            let chain = self.chain_of(&*self.deck.part(&name)?)?;
            let hidden = settings.hide_on_title && of_titles(&chain.layout.doc);
            let value = self.deck.fields(slide)?;
            for kind in SLIDE_KINDS {
                let said = content(settings, kind, &value).filter(|_| !hidden);
                let doc = &mut self.draft_part(drafts, &name)?.doc;
                if !put(
                    doc,
                    kind,
                    said.as_ref(),
                    &[&chain.layout.doc, &chain.master.doc],
                )? {
                    self.deck.report(
                        slide,
                        format!("the slide's layout has no {kind} placeholder"),
                    );
                }
            }
        }
        if !every {
            return Ok(chosen);
        }
        // The masters and layouts say the same, for new slides to take.
        let now = self.deck.now;
        let value = move |kind: &str| {
            (kind != "slidenum")
                .then(|| fields::text(kind, 1, now))
                .flatten()
        };
        for (master, layouts) in self.masters()? {
            for (name, is_master) in
                std::iter::once((master, true)).chain(layouts.into_iter().map(|l| (l, false)))
            {
                let doc = &mut self.draft_part(drafts, &name)?.doc;
                for kind in SLIDE_KINDS {
                    // Placeholders are reworded where they stand, never
                    // added or taken away.
                    let said = content(settings, kind, &value);
                    if let (Some(held), Some(said)) = (holder(doc, kind), said) {
                        if kind != "sldNum" {
                            write(doc, held.node, &said)?;
                        }
                    }
                }
                mark(doc, settings, false, is_master)?;
            }
        }
        let presentation = self.deck.presentation.part.name.clone();
        let doc = &mut self.draft_part(drafts, &presentation)?.doc;
        let top = doc.root();
        let attribute = Name {
            namespace: None,
            prefix: "",
            local: "showSpecialPlsOnTitleSld",
        };
        if settings.hide_on_title {
            doc.set_attr(top, attribute, "0")?;
        } else {
            doc.remove_attr(top, None, "showSpecialPlsOnTitleSld");
        }
        Ok(chosen)
    }

    /// Gives a new slide the furniture its master gives new slides.
    pub(super) fn furnish(
        &mut self,
        drafts: &mut Drafts,
        part: &PartName,
        layout: &PartName,
        place: usize,
    ) -> Result<(), PptxError> {
        let layout = self.deck.part(layout)?;
        let Some(master) = layout.of_kind("/slideMaster") else {
            return Ok(());
        };
        let master = self.deck.part(master)?;
        let Some(shown) = enabled(&master.doc, &SLIDE_KINDS) else {
            return Ok(());
        };
        if self.deck.hides_on_title() && of_titles(&layout.doc) {
            return Ok(());
        }
        let number = self
            .deck
            .presentation
            .first_number
            .saturating_add(place as u32);
        let now = self.deck.now;
        for kind in shown {
            let Some(held) = holder(&layout.doc, kind) else {
                continue;
            };
            let said = match read(&layout.doc, held.node) {
                _ if kind == "sldNum" => Content::Field {
                    kind: "slidenum".to_owned(),
                    value: number.to_string(),
                },
                Some(Content::Field { kind, .. }) => Content::Field {
                    value: fields::text(&kind, number, now).unwrap_or_default(),
                    kind,
                },
                Some(said) => said,
                None => continue,
            };
            let doc = &mut self.draft_part(drafts, part)?.doc;
            put(doc, kind, Some(&said), &[&layout.doc])?;
        }
        Ok(())
    }

    /// Gives the notes master its boxes for the furniture, where it lacks
    /// them.
    fn notes_boxes(&mut self, drafts: &mut Drafts, master: &PartName) -> Result<(), PptxError> {
        let presentation = &self.deck.presentation.part;
        let size = xml::child(&presentation.doc, presentation.doc.root(), "notesSz");
        let side = |name, usual| {
            size.and_then(|s| xml::number::<i64>(&presentation.doc, s, name))
                .map_or(usual, |v| v as f64)
        };
        let (width, height) = (side("cx", 6_858_000.0), side("cy", 9_144_000.0));
        let (wide, high) = (
            (width * NOTES_WIDTH).round() as i64,
            (height * NOTES_HEIGHT).round() as i64,
        );
        let (right, low) = (width as i64 - wide, height as i64 - high);
        let doc = &mut self.draft_part(drafts, master)?.doc;
        for (kind, name, index, x, y) in [
            ("hdr", "Header Placeholder", 4, 0, 0),
            ("dt", "Date Placeholder", 1, right, 0),
            ("ftr", "Footer Placeholder", 5, 0, low),
            ("sldNum", "Slide Number Placeholder", 6, right, low),
        ] {
            if holder(doc, kind).is_some() {
                continue;
            }
            let id = greatest_id(doc).saturating_add(1);
            let align = if x > 0 { "r" } else { "l" };
            let tree = shapes::tree(doc).ok_or(PptxError::BadPosition)?;
            let at = before(doc, tree, &["extLst"]);
            graft(
                doc,
                tree,
                at,
                &format!(
                    "<p:sp><p:nvSpPr><p:cNvPr id=\"{id}\" name=\"{name} {id}\"/><p:cNvSpPr><a:spLocks noGrp=\"1\"/></p:cNvSpPr>\
                     <p:nvPr><p:ph type=\"{kind}\" sz=\"quarter\" idx=\"{index}\"/></p:nvPr></p:nvSpPr>\
                     <p:spPr><a:xfrm><a:off x=\"{x}\" y=\"{y}\"/><a:ext cx=\"{wide}\" cy=\"{high}\"/></a:xfrm>\
                     <a:prstGeom prst=\"rect\"><a:avLst/></a:prstGeom></p:spPr>\
                     <p:txBody><a:bodyPr/><a:lstStyle/><a:p><a:pPr algn=\"{align}\"/></a:p></p:txBody></p:sp>"
                ),
            )?;
        }
        Ok(())
    }

    pub(super) fn set_notes_header_footer(
        &mut self,
        drafts: &mut Drafts,
        settings: &HeaderFooter,
    ) -> Result<(), PptxError> {
        checked(settings)?;
        let master = self.notes_master(drafts)?;
        self.notes_boxes(drafts, &master)?;
        let now = self.deck.now;
        let value = move |kind: &str| {
            (kind != "slidenum")
                .then(|| fields::text(kind, 1, now))
                .flatten()
        };
        let doc = &mut self.draft_part(drafts, &master)?.doc;
        for kind in NOTES_KINDS {
            let held = holder(doc, kind);
            if let (Some(held), Some(said)) = (held, content(settings, kind, &value)) {
                write(doc, held.node, &said)?;
            }
        }
        mark(doc, settings, true, true)?;
        let pages: Vec<(SlideId, PartName)> = self
            .deck
            .slides()
            .map(|s| s.id)
            .collect::<Vec<_>>()
            .into_iter()
            .filter_map(|id| {
                let part = self.deck.part(self.deck.slide_part(id).ok()?).ok()?;
                Some((id, part.of_kind("/notesSlide")?.clone()))
            })
            .collect();
        for (slide, notes) in pages {
            let value = self.deck.fields(slide)?;
            let like = self.draft_part(drafts, &master)?.doc.clone();
            for kind in NOTES_KINDS {
                let said = content(settings, kind, &value);
                let doc = &mut self.draft_part(drafts, &notes)?.doc;
                put(doc, kind, said.as_ref(), &[&like])?;
            }
        }
        Ok(())
    }

    /// Gives a new notes page the furniture its master shows.
    pub(super) fn furnish_notes(
        &mut self,
        drafts: &mut Drafts,
        slide: SlideId,
        notes: &PartName,
        master: &PartName,
    ) -> Result<(), PptxError> {
        let settings = {
            let master = &self.draft_part(drafts, master)?.doc;
            let Some(shown) = enabled(master, &NOTES_KINDS) else {
                return Ok(());
            };
            let mut settings = settings_of(master);
            settings.number = shown.contains(&"sldNum");
            for (kind, held) in [("hdr", &mut settings.header), ("ftr", &mut settings.footer)] {
                if !shown.contains(&kind) {
                    *held = None;
                }
            }
            if !shown.contains(&"dt") {
                settings.date = None;
            }
            settings
        };
        let value = self.deck.fields(slide)?;
        let like = self.draft_part(drafts, master)?.doc.clone();
        for kind in NOTES_KINDS {
            if let Some(said) = content(&settings, kind, &value) {
                let doc = &mut self.draft_part(drafts, notes)?.doc;
                put(doc, kind, Some(&said), &[&like])?;
            }
        }
        Ok(())
    }
}
