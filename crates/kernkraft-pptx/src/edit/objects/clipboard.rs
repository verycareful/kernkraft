// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Copying objects with the parts they need, pasting them into the same deck
//! or another, and the lines a moved object snaps to.

use crate::edit::comments;
use crate::edit::slides::{self, Look};
use crate::xml::EMU_PER_POINT;
use std::collections::{BTreeMap, HashMap, HashSet};

use kernkraft_opc::{Name, NodeId, PartName, Relationship, Target, XmlDoc};

use super::{bounds, wrapped, xfrm_of, Found, Tree};
use crate::deck::SlideId;
use crate::edit::{relate, Changed, Drafts, EditSession};
use crate::shapes;
use crate::{xml, PptxError};

const MAGIC: &[u8] = b"KERNKRAFT-CLIP-1";
/// How far a copy stands from what it was copied from, in points, so that both
/// are seen.
const BESIDE: f64 = 18.0;
/// The attributes that name a relationship (ECMA-376 Part 1, 22.8).
pub(crate) const REFERENCES: [&str; 8] = ["embed", "link", "id", "dm", "lo", "qs", "cs", "pict"];
/// Kinds of parts that belong to the deck and are not carried with an object.
const NOT_CARRIED: [&str; 5] = [
    "/slide",
    "/slideLayout",
    "/slideMaster",
    "/notesSlide",
    "/notesMaster",
];
const RELATIONSHIPS_TYPE: &str = "application/vnd.openxmlformats-package.relationships+xml";

/// A line a moved object snaps to, in slide points.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Guide {
    /// Whether the line stands upright, at `at` across the slide.
    pub vertical: bool,
    pub at: f64,
}

#[derive(Clone)]
enum To {
    External(String),
    /// A part of the deck, by name: a slide a link leads to.
    Deck(String),
    /// The carried part of this number.
    Carried(usize),
}

struct Link {
    id: String,
    kind: String,
    to: To,
}

struct Carried {
    name: String,
    content_type: String,
    data: Vec<u8>,
    links: Vec<Link>,
}

struct Clip {
    session: u64,
    strict: bool,
    objects: Vec<u8>,
    links: Vec<Link>,
    parts: Vec<Carried>,
}

fn put(out: &mut Vec<u8>, bytes: &[u8]) {
    out.extend((bytes.len() as u64).to_le_bytes());
    out.extend_from_slice(bytes);
}

fn put_links(out: &mut Vec<u8>, links: &[Link]) {
    out.extend((links.len() as u64).to_le_bytes());
    for link in links {
        put(out, link.id.as_bytes());
        put(out, link.kind.as_bytes());
        match &link.to {
            To::External(url) => {
                out.push(0);
                put(out, url.as_bytes());
            }
            To::Deck(name) => {
                out.push(1);
                put(out, name.as_bytes());
            }
            To::Carried(part) => {
                out.push(2);
                out.extend((*part as u64).to_le_bytes());
            }
        }
    }
}

impl Clip {
    fn write(&self) -> Vec<u8> {
        let mut out = MAGIC.to_vec();
        out.extend(self.session.to_le_bytes());
        out.push(u8::from(self.strict));
        put(&mut out, &self.objects);
        put_links(&mut out, &self.links);
        out.extend((self.parts.len() as u64).to_le_bytes());
        for part in &self.parts {
            put(&mut out, part.name.as_bytes());
            put(&mut out, part.content_type.as_bytes());
            put(&mut out, &part.data);
            put_links(&mut out, &part.links);
        }
        out
    }

    /// Reads what may come from anywhere: every length is checked.
    fn read(data: &[u8]) -> Result<Clip, PptxError> {
        let mut at = Reader(data);
        if at.take(MAGIC.len())? != MAGIC {
            return Err(not_a_clipboard());
        }
        let session = at.number()?;
        let strict = at.take(1)? == [1];
        let objects = at.bytes()?.to_vec();
        let links = at.links()?;
        let mut parts = Vec::new();
        for _ in 0..at.number()? {
            parts.push(Carried {
                name: at.text()?,
                content_type: at.text()?,
                data: at.bytes()?.to_vec(),
                links: at.links()?,
            });
        }
        let held = |links: &[Link]| {
            links
                .iter()
                .all(|l| !matches!(l.to, To::Carried(part) if part >= parts.len()))
        };
        if !at.0.is_empty() || !held(&links) || !parts.iter().all(|p| held(&p.links)) {
            return Err(not_a_clipboard());
        }
        Ok(Clip {
            session,
            strict,
            objects,
            links,
            parts,
        })
    }
}

fn not_a_clipboard() -> PptxError {
    PptxError::BadValue("not copied objects".to_owned())
}

struct Reader<'a>(&'a [u8]);

impl<'a> Reader<'a> {
    fn take(&mut self, length: usize) -> Result<&'a [u8], PptxError> {
        if length > self.0.len() {
            return Err(not_a_clipboard());
        }
        let (taken, rest) = self.0.split_at(length);
        self.0 = rest;
        Ok(taken)
    }

    fn number(&mut self) -> Result<u64, PptxError> {
        let bytes = self.take(8)?.try_into().map_err(|_| not_a_clipboard())?;
        Ok(u64::from_le_bytes(bytes))
    }

    fn bytes(&mut self) -> Result<&'a [u8], PptxError> {
        let length = usize::try_from(self.number()?).map_err(|_| not_a_clipboard())?;
        self.take(length)
    }

    fn text(&mut self) -> Result<String, PptxError> {
        String::from_utf8(self.bytes()?.to_vec()).map_err(|_| not_a_clipboard())
    }

    fn links(&mut self) -> Result<Vec<Link>, PptxError> {
        let mut links = Vec::new();
        for _ in 0..self.number()? {
            let (id, kind) = (self.text()?, self.text()?);
            let to = match self.take(1)? {
                [0] => To::External(self.text()?),
                [1] => To::Deck(self.text()?),
                [2] => To::Carried(usize::try_from(self.number()?).map_err(|_| not_a_clipboard())?),
                _ => return Err(not_a_clipboard()),
            };
            links.push(Link { id, kind, to });
        }
        Ok(links)
    }
}

/// The element and all inside it.
fn descendants(doc: &XmlDoc, node: NodeId, out: &mut Vec<NodeId>) {
    out.push(node);
    for child in doc.children(node) {
        descendants(doc, child, out);
    }
}

fn relationships_of(strict: bool) -> &'static str {
    crate::edit::RELATIONSHIPS[usize::from(strict)]
}

/// The relationship id a data part of a diagram names its drawing by.
fn drawing_of(doc: &XmlDoc) -> Option<(NodeId, String)> {
    let mut all = Vec::new();
    descendants(doc, doc.root(), &mut all);
    all.into_iter()
        .filter(|&n| xml::local(doc, n) == "dataModelExt")
        .find_map(|n| Some((n, xml::attr(doc, n, "relId")?.to_owned())))
}

impl EditSession {
    /// The lines of the slide's edges and middle, and of those of every object
    /// but the moving ones.
    pub fn guides(&self, slide: SlideId, moving: &[u32]) -> Result<Vec<Guide>, PptxError> {
        let name = self.deck.slide_part(slide)?.clone();
        let part = self.deck.part(&name)?;
        let (width, height) = self.deck.size();
        let mut lines: [Vec<f64>; 2] = [
            vec![0.0, width / 2.0, width],
            vec![0.0, height / 2.0, height],
        ];
        if let Some(tree) = shapes::tree(&part.doc) {
            for shape in shapes::children(&part.doc, tree) {
                let frame = xfrm_of(&part.doc, shape.node, shape.kind)
                    .and_then(|x| shapes::frame(&part.doc, x));
                let Some(frame) = frame.filter(|_| !moving.contains(&shape.id)) else {
                    continue;
                };
                let r = bounds(frame);
                lines[0].extend([r.x, r.x + r.width / 2.0, r.x + r.width]);
                lines[1].extend([r.y, r.y + r.height / 2.0, r.y + r.height]);
            }
        }
        Ok([true, false]
            .into_iter()
            .zip(lines)
            .flat_map(|(vertical, mut at)| {
                at.sort_by(f64::total_cmp);
                at.dedup_by(|a, b| (*a - *b).abs() < 0.01);
                at.into_iter().map(move |at| Guide { vertical, at })
            })
            .collect())
    }

    /// The objects `ids` of the slide, with the parts they need, for
    /// [`super::ObjectOp::Paste`].
    pub fn copy(&mut self, slide: SlideId, ids: &[u32]) -> Result<Vec<u8>, PptxError> {
        // Placeholders that say no place take the one they are shown at.
        let inherited = self.inherited(slide)?;
        let name = self.deck.slide_part(slide)?.clone();
        let part = self.deck.part(&name)?;
        let mut doc = part.doc.clone();
        let strict = xml::is_strict(&doc);
        let root = shapes::tree(&doc).ok_or(PptxError::BadPosition)?;
        let mut tree = Tree {
            doc: &mut doc,
            root,
            inherited: &inherited,
        };
        let chosen: Vec<Found> = tree
            .all()
            .into_iter()
            .filter(|f| ids.contains(&f.shape.id))
            .collect();
        if chosen.is_empty() || ids.iter().any(|&id| tree.find(id).is_err()) {
            return Err(PptxError::BadValue("nothing to copy".to_owned()));
        }
        // One inside a copied group goes with the group.
        let taken: HashSet<NodeId> = chosen.iter().map(|f| f.shape.node).collect();
        let mut nodes = Vec::new();
        for found in &chosen {
            if !found.groups.iter().any(|g| taken.contains(g)) {
                // One that says no place at all is copied as it is.
                if let Ok(frame) = tree.placed(found) {
                    tree.write_frame(found.shape.node, found.shape.kind, frame)?;
                }
                nodes.push(found.shape.node);
            }
        }
        let mut wrapper = Tree {
            doc: &mut XmlDoc::parse(b"<w/>".to_vec().into(), &Default::default())?,
            root,
            inherited: &inherited,
        };
        let top = wrapper.doc.root();
        for &node in &nodes {
            let copy = wrapper.doc.import(&doc, node);
            wrapper.append(top, copy)?;
        }
        let objects = wrapper.doc.to_bytes();

        let mut referenced = HashSet::new();
        let mut all = Vec::new();
        for &node in &nodes {
            descendants(&doc, node, &mut all);
        }
        for &node in &all {
            for name in REFERENCES {
                if let Some(id) = doc.attr(node, Some(relationships_of(strict)), name) {
                    referenced.insert(id.to_owned());
                }
            }
        }
        // A diagram's drawing is named by its data part, not by the slide.
        for rel in &part.rels {
            if referenced.contains(&rel.id) && rel.kind.ends_with("/diagramData") {
                if let Target::Part(data) = &rel.target {
                    // As edited: a drawing redrawn this session has an id
                    // the part as opened does not name.
                    let (bytes, _) = self.held(data)?;
                    let data = xml::parse(data, &bytes, &self.deck.options.limits)?;
                    referenced.extend(drawing_of(&data).map(|(_, id)| id));
                }
            }
        }
        let mut parts = Vec::new();
        let mut numbers = BTreeMap::new();
        let links = part
            .rels
            .iter()
            .filter(|r| referenced.contains(&r.id))
            .map(|r| self.carry(r, &mut parts, &mut numbers, &NOT_CARRIED))
            .collect::<Result<_, _>>()?;
        Ok(Clip {
            session: self.token,
            strict,
            objects,
            links,
            parts,
        }
        .write())
    }

    fn load(&self, name: &PartName) -> Result<XmlDoc, PptxError> {
        let bytes = self.deck.package.part(name)?;
        xml::parse(name, &bytes, &self.deck.options.limits)
    }

    /// One relationship for the clipboard, its part and what that needs added
    /// to `parts`.
    fn carry(
        &self,
        rel: &Relationship,
        parts: &mut Vec<Carried>,
        numbers: &mut BTreeMap<PartName, usize>,
        left: &[&str],
    ) -> Result<Link, PptxError> {
        let to = match &rel.target {
            Target::External(url) => To::External(url.clone()),
            Target::Part(name) if left.iter().any(|k| rel.kind.ends_with(k)) => {
                To::Deck(name.as_str().to_owned())
            }
            // A name with no part behind it stays the name it was.
            Target::Part(name) if self.held(name).is_err() => {
                To::External(name.as_str().to_owned())
            }
            Target::Part(name) => To::Carried(self.take(name, parts, numbers, left)?),
            Target::Broken(target) => To::External(target.clone()),
        };
        Ok(Link {
            id: rel.id.clone(),
            kind: rel.kind.clone(),
            to,
        })
    }

    /// Adds a part and what it leads to, and gives its number. Of the kinds
    /// `left`, an object's parts carry nothing; a slide's parts keep the name.
    fn take(
        &self,
        name: &PartName,
        parts: &mut Vec<Carried>,
        numbers: &mut BTreeMap<PartName, usize>,
        left: &[&str],
    ) -> Result<usize, PptxError> {
        if let Some(&number) = numbers.get(name) {
            return Ok(number);
        }
        let number = parts.len();
        numbers.insert(name.clone(), number);
        let (data, rels) = self.held(name)?;
        parts.push(Carried {
            name: name.as_str().to_owned(),
            content_type: self
                .deck
                .package
                .content_type(name)
                .unwrap_or_default()
                .to_owned(),
            data,
            links: Vec::new(),
        });
        let mut links = Vec::new();
        for rel in rels {
            let dropped =
                left == NOT_CARRIED.as_slice() && left.iter().any(|k| rel.kind.ends_with(k));
            if !dropped {
                links.push(self.carry(&rel, parts, numbers, left)?);
            }
        }
        parts[number].links = links;
        Ok(number)
    }

    /// A part's bytes and relationships as they stand.
    fn held(&self, name: &PartName) -> Result<(Vec<u8>, Vec<Relationship>), PptxError> {
        Ok(match self.deck.edited.get(name) {
            Some(part) => (part.doc.to_bytes(), part.rels.clone()),
            None => (
                self.deck.package.part(name)?.into_owned(),
                self.deck.package.relationships(Some(name))?,
            ),
        })
    }

    /// A name no part has, like `like`: the same folder and ending, and the
    /// first free number.
    fn free_name(&self, like: &str, taken: &HashSet<String>) -> Result<PartName, PptxError> {
        if !like.starts_with("/ppt/") {
            return Err(not_a_clipboard());
        }
        let (stem, ending) = like.rsplit_once('.').ok_or_else(not_a_clipboard)?;
        let stem = stem.trim_end_matches(|c: char| c.is_ascii_digit());
        let mut number = 1;
        loop {
            let name = PartName::new(&format!("{stem}{number}.{ending}"))?;
            if self.deck.package.part(&name).is_err() && !taken.contains(name.as_str()) {
                return Ok(name);
            }
            number += 1;
        }
    }

    /// Adds the clipboard's parts to the package and relates the slide's draft
    /// to those its objects name. Gives each old id's new one.
    fn bring(
        &mut self,
        drafts: &mut Drafts,
        slide: SlideId,
        clip: &Clip,
    ) -> Result<HashMap<String, String>, PptxError> {
        let mut names = Vec::new();
        let mut taken = HashSet::new();
        for part in &clip.parts {
            let name = if part.name.starts_with(crate::MEDIA) {
                // A picture the deck has already is not stored again.
                let ending = part.name.rsplit_once('.').map_or("bin", |(_, e)| e);
                self.deck
                    .add_media(&part.data, ending, &part.content_type)?
            } else {
                self.free_name(&part.name, &taken)?
            };
            taken.insert(name.as_str().to_owned());
            names.push(name);
        }
        let draft = self.drafted(drafts, slide)?;
        let mut ids = HashMap::new();
        for link in &clip.links {
            let target = match &link.to {
                To::External(url) => Target::External(url.clone()),
                To::Carried(number) => Target::Part(names[*number].clone()),
                To::Deck(name) if clip.session == self.token => Target::Part(PartName::new(name)?),
                To::Deck(_) => continue,
            };
            // Two charts are never one: only what is the same part is shared.
            ids.insert(link.id.clone(), relate(draft, link.kind.clone(), target));
        }
        for (part, name) in clip.parts.iter().zip(&names) {
            if part.name.starts_with(crate::MEDIA) {
                continue;
            }
            let mut data = part.data.clone();
            if part.content_type.contains("diagramData") {
                let mut doc = xml::parse(name, &data, &self.deck.options.limits)?;
                if let Some((node, old)) = drawing_of(&doc) {
                    if let Some(new) = ids.get(&old) {
                        let plain = Name {
                            namespace: None,
                            prefix: "",
                            local: "relId",
                        };
                        doc.set_attr(node, plain, new)?;
                    } else {
                        // The old id means another part of this slide, which
                        // a redraw would write over.
                        let mut all = Vec::new();
                        descendants(&doc, doc.root(), &mut all);
                        let holder = all.into_iter().find(|&n| {
                            xml::local(&doc, n) == "ext" && doc.children(n).any(|c| c == node)
                        });
                        doc.remove(holder.unwrap_or(node))?;
                    }
                    data = doc.to_bytes();
                }
            }
            self.deck
                .package
                .set_part(name.clone(), &part.content_type, data)?;
            self.relate_part(name, &part.links, &names)?;
        }
        Ok(ids)
    }

    /// Writes a carried part's relationships, with the ids its content names.
    fn relate_part(
        &mut self,
        name: &PartName,
        links: &[Link],
        names: &[PartName],
    ) -> Result<(), PptxError> {
        if links.is_empty() {
            return Ok(());
        }
        let escape = |text: &str| {
            text.replace('&', "&amp;")
                .replace('<', "&lt;")
                .replace('"', "&quot;")
        };
        let mut list = String::new();
        for link in links {
            let (target, mode) = match &link.to {
                To::External(url) => (url.as_str(), " TargetMode=\"External\""),
                To::Carried(number) => (names[*number].as_str(), ""),
                To::Deck(_) => continue,
            };
            list += &format!(
                "<Relationship Id=\"{}\" Type=\"{}\" Target=\"{}\"{mode}/>",
                escape(&link.id),
                escape(&link.kind),
                escape(target)
            );
        }
        let (folder, file) = name
            .as_str()
            .rsplit_once('/')
            .ok_or(PptxError::BadPosition)?;
        let rels = PartName::new(&format!("{folder}/_rels/{file}.rels"))?;
        let body = format!(
            "<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">{list}</Relationships>"
        );
        Ok(self
            .deck
            .package
            .set_part(rels, RELATIONSHIPS_TYPE, body.into_bytes())?)
    }

    pub(super) fn paste(
        &mut self,
        drafts: &mut Drafts,
        changed: &mut Changed,
        slide: SlideId,
        data: &[u8],
        by: Option<(f64, f64)>,
    ) -> Result<(), PptxError> {
        let clip = Clip::read(data)?;
        let from = XmlDoc::parse(clip.objects.clone().into(), &self.deck.options.limits)?;
        if clip.strict != xml::is_strict(&self.drafted(drafts, slide)?.doc) {
            return Err(PptxError::Unsupported(
                "pasting between strict and transitional decks".to_owned(),
            ));
        }
        let ids = self.bring(drafts, slide, &clip)?;
        let relationships = relationships_of(clip.strict);
        let mut made = Vec::new();
        self.on_tree(drafts, changed, slide, |tree| {
            let mut nodes = Vec::new();
            for node in from.children(from.root()) {
                let held = wrapped(&from, node).map_or(node, |w| w.0);
                if shapes::read(&from, held).is_none() {
                    return Err(not_a_clipboard());
                }
                let copy = tree.doc.import(&from, node);
                tree.append(tree.root, copy)?;
                nodes.push(copy);
            }
            let mut all = Vec::new();
            for &node in &nodes {
                descendants(tree.doc, node, &mut all);
            }
            // New ids for every object, and the joins that follow them.
            let mut renumbered = HashMap::new();
            let mut next = tree.highest_id();
            let ours: Vec<NodeId> = all
                .iter()
                .copied()
                .filter(|&n| xml::local(tree.doc, n) == "cNvPr")
                .collect();
            // The highest among what was there before the paste.
            for &node in &ours {
                next = next.max(xml::number(tree.doc, node, "id").unwrap_or(0));
            }
            for node in ours {
                let old = xml::number::<u32>(tree.doc, node, "id");
                // An object and what stands for it share their id.
                let new = match old.and_then(|id| renumbered.get(&id)) {
                    Some(&new) => new,
                    None => {
                        next = next.saturating_add(1);
                        if let Some(old) = old {
                            renumbered.insert(old, next);
                        }
                        next
                    }
                };
                tree.set(node, "id", new)?;
            }
            for &node in &all {
                if matches!(xml::local(tree.doc, node), "stCxn" | "endCxn") {
                    let old = xml::number::<u32>(tree.doc, node, "id");
                    match old.and_then(|id| renumbered.get(&id)) {
                        Some(&id) => tree.set(node, "id", id)?,
                        None => tree.doc.remove(node)?,
                    }
                    continue;
                }
                for local in REFERENCES {
                    let Some(old) = tree.doc.attr(node, Some(relationships), local) else {
                        continue;
                    };
                    if old.is_empty() {
                        continue;
                    }
                    match ids.get(old) {
                        Some(new) => {
                            let name = Name {
                                namespace: Some(relationships),
                                prefix: "r",
                                local,
                            };
                            tree.doc.set_attr(node, name, new)?;
                        }
                        // A link that leads nowhere here goes.
                        None if xml::local(tree.doc, node).starts_with("hlink") => {
                            tree.doc.remove(node)?;
                        }
                        None => return Err(not_a_clipboard()),
                    }
                }
            }
            for &node in &nodes {
                let held = wrapped(tree.doc, node).map_or(node, |w| w.0);
                let shape = shapes::read(tree.doc, held).ok_or(PptxError::BadPosition)?;
                made.push(shape.id);
            }
            match by {
                Some(by) => tree.shift(&made, by)?,
                None => tree.step_aside(&made)?,
            }
            Ok(made.clone())
        })?;
        changed.shapes.extend(made);
        Ok(())
    }
}

impl Tree<'_> {
    /// Moves the pasted objects down and right until none stands exactly where
    /// another does.
    fn step_aside(&mut self, pasted: &[u32]) -> Result<(), PptxError> {
        let all = self.all();
        let corner = |tree: &Tree<'_>, f: &Found| tree.placed(f).map(|p| (p.rect.x, p.rect.y)).ok();
        let (new, old): (Vec<&Found>, Vec<&Found>) = all
            .iter()
            .filter(|f| f.groups.is_empty())
            .partition(|f| pasted.contains(&f.shape.id));
        let taken: Vec<(f64, f64)> = old.iter().filter_map(|f| corner(self, f)).collect();
        let corners: Vec<(f64, f64)> = new.iter().filter_map(|f| corner(self, f)).collect();
        let lands = |by: f64| {
            corners.iter().any(|c| {
                taken
                    .iter()
                    .any(|t| (c.0 + by - t.0).abs() < 0.5 && (c.1 + by - t.1).abs() < 0.5)
            })
        };
        let mut by = 0.0;
        while lands(by) {
            by += BESIDE;
        }
        if by == 0.0 {
            return Ok(());
        }
        self.shift(pasted, (by, by))
    }

    /// Moves the slide's top level objects `ids` by `by` points.
    fn shift(&mut self, ids: &[u32], by: (f64, f64)) -> Result<(), PptxError> {
        for id in ids {
            let found = self.find(*id)?;
            let mut frame = self.placed(&found)?;
            frame.rect.x += by.0;
            frame.rect.y += by.1;
            self.place(&found, frame)?;
        }
        Ok(())
    }
}

/// What a copied slide names and does not take: the deck it lands in has its
/// own notes master, and a link to a slide is followed only among those
/// copied.
const LEFT_BY_SLIDES: [&str; 2] = ["/slide", "/notesMaster"];

impl EditSession {
    /// The slides, with their layouts, masters and all they hold, to paste
    /// into this deck or another.
    pub fn copy_slides(&mut self, ids: &[SlideId]) -> Result<Vec<u8>, PptxError> {
        self.commit();
        if ids.is_empty() {
            return Err(PptxError::BadValue("nothing to copy".to_owned()));
        }
        let mut parts = Vec::new();
        let mut numbers = BTreeMap::new();
        let mut links = Vec::new();
        for &id in ids {
            let name = self.deck.slide_part(id)?.clone();
            let number = self.take(&name, &mut parts, &mut numbers, &LEFT_BY_SLIDES)?;
            links.push(Link {
                id: String::new(),
                kind: format!("{}/slide", relationships_of(false)),
                to: To::Carried(number),
            });
        }
        let (width, height) = self.deck.size();
        let strict = xml::is_strict(&self.deck.presentation.part.doc);
        Ok(Clip {
            session: self.token,
            strict,
            objects: format!("{width} {height}").into_bytes(),
            links,
            parts,
        }
        .write())
    }

    /// Puts copied slides into the list at place `at`, and gives their ids.
    pub(in crate::edit) fn paste_slides(
        &mut self,
        drafts: &mut Drafts,
        at: usize,
        data: &[u8],
        look: Look,
    ) -> Result<Vec<SlideId>, PptxError> {
        let clip = Clip::read(data)?;
        let strict = xml::is_strict(&self.deck.presentation.part.doc);
        let size = String::from_utf8_lossy(&clip.objects).into_owned();
        let (wide, high) = size
            .split_once(' ')
            .and_then(|(w, h)| Some((w.parse::<f64>().ok()?, h.parse::<f64>().ok()?)))
            .filter(|&(w, h)| w > 0.0 && h > 0.0)
            .ok_or_else(not_a_clipboard)?;
        if clip.strict != strict {
            return Err(PptxError::Unsupported(
                "pasting between strict and transitional decks".to_owned(),
            ));
        }
        // What each carried part is, by how it is named.
        let roles = roles(&clip);
        // What each carried part is in this deck, where it is one it has.
        let mut names: Vec<Option<PartName>> = vec![None; clip.parts.len()];
        let mut here = vec![false; clip.parts.len()];
        match look {
            Look::Target => self.match_layouts(&clip, &mut names, &mut here)?,
            Look::Source => self.match_masters(&clip, &mut names, &mut here)?,
        }
        // What the slides need, going no further than what is here already.
        let mut needed = vec![false; clip.parts.len()];
        let mut open: Vec<usize> = clip
            .links
            .iter()
            .filter_map(|l| kind_of(l).map(|(_, n)| n))
            .collect();
        let slides = open.clone();
        while let Some(number) = open.pop() {
            let part = clip.parts.get(number).ok_or_else(not_a_clipboard)?;
            if std::mem::replace(&mut needed[number], true) || here[number] {
                continue;
            }
            open.extend(part.links.iter().filter_map(|l| kind_of(l).map(|(_, n)| n)));
        }
        let shift_needed = (wide, high) != self.deck.size();
        // Comments name authors the deck they came from holds: from another
        // open deck they are left behind.
        let foreign = clip.session != self.token;
        for (number, part) in clip.parts.iter().enumerate() {
            if !needed[number] || here[number] {
                continue;
            }
            let name = if part.name.starts_with(crate::MEDIA) {
                let ending = part.name.rsplit_once('.').map_or("bin", |(_, e)| e);
                self.deck
                    .add_media(&part.data, ending, &part.content_type)?
            } else {
                let name = self.free_name(&part.name, &HashSet::new())?;
                let mut data = part.data.clone();
                let drawn = ["slide", "slideLayout", "slideMaster"].contains(&roles[number]);
                if foreign && roles[number] == "slide" {
                    let mut doc = xml::parse(&name, &data, &self.deck.options.limits)?;
                    comments::unmark(&mut doc)?;
                    data = doc.to_bytes();
                }
                if drawn && shift_needed {
                    let mut doc = xml::parse(&name, &data, &self.deck.options.limits)?;
                    let (now_wide, now_high) = self.deck.size();
                    let factor = (now_wide / wide).min(now_high / high);
                    let shift = (
                        (now_wide - wide * factor) / 2.0 * EMU_PER_POINT,
                        (now_high - high * factor) / 2.0 * EMU_PER_POINT,
                    );
                    slides::scale(&mut doc, factor, shift)?;
                    data = doc.to_bytes();
                }
                self.deck
                    .package
                    .set_part(name.clone(), &part.content_type, data)?;
                name
            };
            names[number] = Some(name);
        }
        let notes_master = if clip
            .parts
            .iter()
            .enumerate()
            .any(|(n, _)| needed[n] && roles[n] == "notesSlide")
        {
            Some(self.notes_master(drafts)?)
        } else {
            None
        };
        // Links between the copied slides lead to the copies.
        let copied: HashMap<&str, usize> = slides
            .iter()
            .map(|&n| (clip.parts[n].name.as_str(), n))
            .collect();
        for (number, part) in clip.parts.iter().enumerate() {
            if !needed[number] || here[number] || part.name.starts_with(crate::MEDIA) {
                continue;
            }
            let Some(name) = names[number].clone() else {
                continue;
            };
            let mut wanted = Vec::with_capacity(part.links.len());
            for link in &part.links {
                if foreign && comments::is_comments(&link.kind) {
                    continue;
                }
                let target = match &link.to {
                    To::External(url) => Some(Target::External(url.clone())),
                    To::Carried(n) => names.get(*n).cloned().flatten().map(Target::Part),
                    To::Deck(_) if link.kind.ends_with("/notesMaster") => {
                        notes_master.clone().map(Target::Part)
                    }
                    // A link to a slide that did not come is left pointing
                    // nowhere, and does nothing.
                    To::Deck(old) => Some(
                        copied
                            .get(old.as_str())
                            .and_then(|&n| names[n].clone())
                            .map_or_else(|| Target::Broken(String::new()), Target::Part),
                    ),
                };
                if let Some(target) = target {
                    wanted.push(Relationship {
                        id: link.id.clone(),
                        kind: link.kind.clone(),
                        target,
                    });
                }
            }
            self.deck.package.set_relationships(Some(&name), &wanted)?;
        }
        if look == Look::Source {
            let masters: Vec<PartName> = clip
                .parts
                .iter()
                .enumerate()
                .filter(|(n, _)| needed[*n] && !here[*n] && roles[*n] == "slideMaster")
                .filter_map(|(n, _)| names[n].clone())
                .collect();
            for master in masters {
                self.list_master(drafts, &master)?;
            }
        }
        let mut made = Vec::with_capacity(slides.len());
        for (place, number) in (at..).zip(slides) {
            let name = names[number].clone().ok_or_else(not_a_clipboard)?;
            made.push(self.list_slide(drafts, &name, place)?);
        }
        Ok(made)
    }

    /// Stands a layout of this deck for each carried one: of the same name,
    /// or of the same kind, or the first.
    fn match_layouts(
        &self,
        clip: &Clip,
        names: &mut [Option<PartName>],
        here: &mut [bool],
    ) -> Result<(), PptxError> {
        let roles = roles(clip);
        let offered = self.deck.layouts()?;
        for (number, part) in clip.parts.iter().enumerate() {
            if roles[number] != "slideLayout" {
                continue;
            }
            let name = PartName::new(&part.name)?;
            let doc = xml::parse(&name, &part.data, &self.deck.options.limits)?;
            let title = xml::child(&doc, doc.root(), "cSld")
                .and_then(|c| xml::attr(&doc, c, "name"))
                .unwrap_or_default();
            let kind = xml::attr(&doc, doc.root(), "type").unwrap_or("cust");
            let found = offered
                .iter()
                .find(|l| !title.is_empty() && l.name == title)
                .or_else(|| offered.iter().find(|l| kind != "cust" && l.kind == kind))
                .or_else(|| offered.first())
                .ok_or_else(|| PptxError::Unsupported("a deck with no layouts".to_owned()))?;
            names[number] = Some(PartName::new(&found.id)?);
            here[number] = true;
        }
        Ok(())
    }

    /// Stands this deck's own master and layouts for carried ones that look
    /// the same, so that pasting twice brings one master.
    fn match_masters(
        &self,
        clip: &Clip,
        names: &mut [Option<PartName>],
        here: &mut [bool],
    ) -> Result<(), PptxError> {
        let roles = roles(clip);
        let limits = self.deck.options.limits;
        let mut mine: Vec<PartName> = Vec::new();
        for layout in self.deck.layouts()? {
            let layout = self.deck.part(&PartName::new(&layout.id)?)?;
            if let Some(master) = layout.of_kind("/slideMaster") {
                if !mine.contains(master) {
                    mine.push(master.clone());
                }
            }
        }
        for (number, part) in clip.parts.iter().enumerate() {
            if roles[number] != "slideMaster" {
                continue;
            }
            let name = PartName::new(&part.name)?;
            let look = without_layout_list(xml::parse(&name, &part.data, &limits)?)?;
            let theirs = |kind: &str| {
                part.links
                    .iter()
                    .filter(|l| l.kind.ends_with(kind))
                    .filter_map(|l| kind_of(l).map(|(_, n)| n))
                    .collect::<Vec<_>>()
            };
            'masters: for master in &mine {
                let held = self.deck.part(master)?;
                if without_layout_list(held.doc.clone())? != look {
                    continue;
                }
                let mut found = Vec::new();
                for theme in theirs("/theme") {
                    let Some(own) = held.of_kind("/theme") else {
                        continue 'masters;
                    };
                    if *self.deck.package.part(own)? != *clip.parts[theme].data {
                        continue 'masters;
                    }
                    found.push((theme, own.clone()));
                }
                for layout in theirs("/slideLayout") {
                    let mut same = None;
                    for rel in &held.rels {
                        let Target::Part(own) = &rel.target else {
                            continue;
                        };
                        if rel.kind.ends_with("/slideLayout")
                            && self.held(own)?.0 == clip.parts[layout].data
                        {
                            same = Some(own.clone());
                        }
                    }
                    let Some(same) = same else {
                        continue 'masters;
                    };
                    found.push((layout, same));
                }
                found.push((number, master.clone()));
                for (number, name) in found {
                    names[number] = Some(name);
                    here[number] = true;
                }
                break;
            }
        }
        Ok(())
    }

    /// Adds a pasted master to the presentation, with ids of its own for it
    /// and its layouts (ECMA-376 Part 1, `ST_SlideMasterId`: they share one
    /// space).
    fn list_master(&mut self, drafts: &mut Drafts, master: &PartName) -> Result<(), PptxError> {
        let main = self.deck.presentation.part.name.clone();
        let presentation = self.draft_part(drafts, &main)?;
        let mut masters: Vec<PartName> = presentation
            .rels
            .iter()
            .filter(|r| r.kind.ends_with("/slideMaster"))
            .filter_map(|r| match &r.target {
                Target::Part(name) => Some(name.clone()),
                _ => None,
            })
            .collect();
        let list = xml::child(&presentation.doc, presentation.doc.root(), "sldMasterIdLst")
            .ok_or(PptxError::BadPosition)?;
        let ids = |doc: &XmlDoc, list: NodeId| {
            doc.children(list)
                .filter_map(|n| xml::number::<u32>(doc, n, "id"))
                .max()
        };
        // The least id of this space.
        let mut greatest = ids(&presentation.doc, list).unwrap_or(1 << 31);
        masters.push(master.clone());
        for name in &masters {
            if name == master {
                continue;
            }
            let part = self.deck.part(name)?;
            if let Some(list) = xml::child(&part.doc, part.doc.root(), "sldLayoutIdLst") {
                greatest = greatest.max(ids(&part.doc, list).unwrap_or(0));
            }
        }
        let mut next = greatest.saturating_add(1);
        let (bytes, _) = self.held(master)?;
        let mut doc = xml::parse(master, &bytes, &self.deck.options.limits)?;
        if let Some(list) = xml::child(&doc, doc.root(), "sldLayoutIdLst") {
            let layouts: Vec<NodeId> = doc.children(list).collect();
            for (offset, node) in (1..).zip(layouts) {
                let id = next.saturating_add(offset).to_string();
                let plain = Name {
                    namespace: None,
                    prefix: "",
                    local: "id",
                };
                doc.set_attr(node, plain, &id)?;
            }
        }
        let content = self
            .deck
            .package
            .content_type(master)
            .unwrap_or_default()
            .to_owned();
        self.deck
            .package
            .set_part(master.clone(), &content, doc.to_bytes())?;
        next = next.max(greatest.saturating_add(1));
        let presentation = self.draft_part(drafts, &main)?;
        let strict = xml::is_strict(&presentation.doc);
        let rel = crate::edit::relate(
            presentation,
            format!("{}/slideMaster", relationships_of(strict)),
            Target::Part(master.clone()),
        );
        let doc = &mut presentation.doc;
        let list = xml::child(doc, doc.root(), "sldMasterIdLst").ok_or(PptxError::BadPosition)?;
        let end = doc.children(list).count();
        slides::graft(
            doc,
            list,
            end,
            &format!("<p:sldMasterId id=\"{next}\" r:id=\"{rel}\"/>"),
        )?;
        Ok(())
    }
}

/// A master's look, whatever ids it lists its layouts under.
fn without_layout_list(mut doc: XmlDoc) -> Result<Vec<u8>, PptxError> {
    if let Some(list) = xml::child(&doc, doc.root(), "sldLayoutIdLst") {
        doc.remove(list)?;
        doc.sweep();
    }
    Ok(doc.to_bytes())
}

/// The last word of the relationship type each carried part is named by.
fn roles(clip: &Clip) -> Vec<&str> {
    let mut out = vec![""; clip.parts.len()];
    let links = clip.parts.iter().flat_map(|p| &p.links).chain(&clip.links);
    for (role, number) in links.filter_map(kind_of) {
        if let Some(slot) = out.get_mut(number) {
            *slot = role;
        }
    }
    out
}

/// The kind and number of a link to a carried part.
fn kind_of(link: &Link) -> Option<(&str, usize)> {
    match link.to {
        To::Carried(number) => Some((link.kind.rsplit('/').next().unwrap_or_default(), number)),
        _ => None,
    }
}
