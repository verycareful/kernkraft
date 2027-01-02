// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Saving an edited deck: the parts that changed are written over the ones
//! that were read, and what the session left without a name is left out. All
//! else goes back byte for byte.

use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::path::{Path, PathBuf};

use kernkraft_fs::{Expect, FileStamp, NoProgress};
use kernkraft_opc::{Package, PartName, Password, Relationship, Target};

use crate::deck;
use crate::xml;
use crate::PptxError;
use crate::MACROS;

use super::equation;
use super::ink;
use super::objects::REFERENCES;
use super::{EditSession, RELATIONSHIPS};

/// The relationship types that stand only for something the markup names, so
/// that one no element names any more can go.
const NAMED_BY_MARKUP: [&str; 11] = [
    "/hyperlink",
    "/image",
    "/chart",
    "/chartEx",
    "/audio",
    "/video",
    "/media",
    "/diagramData",
    "/diagramLayout",
    "/diagramQuickStyle",
    "/diagramColors",
];
const SIGNATURE: &str = "/digital-signature/origin";

/// The kinds of file a deck is saved as.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DeckKind {
    Pptx,
    Pptm,
    Ppsx,
    Ppsm,
    Potx,
    Potm,
}

impl DeckKind {
    /// The kind a file's ending names.
    pub fn of(path: &Path) -> Option<DeckKind> {
        match path.extension()?.to_str()?.to_ascii_lowercase().as_str() {
            "pptx" => Some(DeckKind::Pptx),
            "pptm" => Some(DeckKind::Pptm),
            "ppsx" => Some(DeckKind::Ppsx),
            "ppsm" => Some(DeckKind::Ppsm),
            "potx" => Some(DeckKind::Potx),
            "potm" => Some(DeckKind::Potm),
            _ => None,
        }
    }

    fn macros(self) -> bool {
        matches!(self, DeckKind::Pptm | DeckKind::Ppsm | DeckKind::Potm)
    }

    /// The content type of the presentation part (MS-OFFMACRO2 and ECMA-376
    /// Part 1, 13.3.6).
    pub fn content_type(self) -> &'static str {
        match self {
            DeckKind::Pptx => {
                "application/vnd.openxmlformats-officedocument.presentationml.presentation.main+xml"
            }
            DeckKind::Ppsx => {
                "application/vnd.openxmlformats-officedocument.presentationml.slideshow.main+xml"
            }
            DeckKind::Potx => {
                "application/vnd.openxmlformats-officedocument.presentationml.template.main+xml"
            }
            DeckKind::Pptm => "application/vnd.ms-powerpoint.presentation.macroEnabled.main+xml",
            DeckKind::Ppsm => "application/vnd.ms-powerpoint.slideshow.macroEnabled.main+xml",
            DeckKind::Potm => "application/vnd.ms-powerpoint.template.macroEnabled.main+xml",
        }
    }
}

/// What the user has to agree to before a save goes ahead.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Question {
    /// The file is signed, and the signature does not hold for an edited one.
    RemovesSignature,
    /// The kind of file chosen holds no macros.
    DropsMacros,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Saved {
    Written,
    /// Nothing was written: save again with those the user agrees to.
    Asks(Vec<Question>),
}

/// The session's file, as it was last read or written.
pub(super) struct SavedState {
    pub state: u64,
    /// The password the file has.
    pub password: Option<Password>,
    pub file: Option<(PathBuf, FileStamp)>,
    /// What was agreed to for this file.
    pub agreed: HashSet<Question>,
}

/// Every part something leads to from the package.
fn reached(package: &Package) -> Result<BTreeSet<PartName>, PptxError> {
    let mut found = BTreeSet::new();
    let mut open = vec![None::<PartName>];
    while let Some(from) = open.pop() {
        for rel in package.relationships(from.as_ref())? {
            if let Target::Part(to) = rel.target {
                if found.insert(to.clone()) {
                    open.push(Some(to));
                }
            }
        }
    }
    Ok(found)
}

impl EditSession {
    /// Saves to the file the deck was read from or last saved as, if nothing
    /// else has changed it since.
    pub fn save(&mut self, accepted: &[Question]) -> Result<Saved, PptxError> {
        let Some((path, stamp)) = self.saved.file.clone() else {
            return Err(PptxError::Unsupported(
                "saving a deck with no file".to_owned(),
            ));
        };
        let kind = DeckKind::of(&path).unwrap_or(DeckKind::Pptx);
        let mut agreed = self.saved.agreed.clone();
        agreed.extend(accepted);
        self.write(path, kind, Expect::Unchanged(&stamp), agreed, true)
    }

    /// Saves as a file of `kind`, which becomes the session's. A file already
    /// there is kept unless `replace`.
    pub fn save_as(
        &mut self,
        path: &Path,
        kind: DeckKind,
        replace: bool,
        accepted: &[Question],
    ) -> Result<Saved, PptxError> {
        let expect = if replace {
            Expect::Anything
        } else {
            Expect::Nothing
        };
        let agreed = accepted.iter().copied().collect();
        self.write(path.to_owned(), kind, expect, agreed, true)
    }

    /// Writes the deck to another file, of the kind its ending names, and
    /// stays with the one it has.
    pub fn save_copy(
        &mut self,
        path: &Path,
        replace: bool,
        accepted: &[Question],
    ) -> Result<Saved, PptxError> {
        let expect = if replace {
            Expect::Anything
        } else {
            Expect::Nothing
        };
        let kind =
            DeckKind::of(path).ok_or_else(|| PptxError::BadValue(path.display().to_string()))?;
        let agreed = accepted.iter().copied().collect();
        self.write(path.to_owned(), kind, expect, agreed, false)
    }

    fn write(
        &mut self,
        path: PathBuf,
        kind: DeckKind,
        expect: Expect<'_>,
        agreed: HashSet<Question>,
        keep: bool,
    ) -> Result<Saved, PptxError> {
        self.commit();
        let main = self.deck.presentation.part.name.clone();
        let signed = self
            .deck
            .package
            .relationships(None)?
            .iter()
            .any(|r| r.kind.ends_with(SIGNATURE));
        let has_macros = self.deck.has_macros()?;
        // A deck saved as it was read keeps its signature.
        let changed = self.history.state() != 0
            || self.deck.package.content_type(&main) != Some(kind.content_type());
        let mut asks = Vec::new();
        if signed && changed && !agreed.contains(&Question::RemovesSignature) {
            asks.push(Question::RemovesSignature);
        }
        if has_macros && !kind.macros() && !agreed.contains(&Question::DropsMacros) {
            asks.push(Question::DropsMacros);
        }
        if !asks.is_empty() {
            return Ok(Saved::Asks(asks));
        }
        let pictures = self.stand_ins()?;
        let package = self.assemble(
            kind,
            signed && changed,
            has_macros && !kind.macros(),
            &pictures,
        )?;
        let limits = self.deck.options.limits;
        let count = self.deck.presentation.slides.len();
        let verify = |written: &Package| {
            let read = deck::read(written, &limits, &NoProgress, &mut Vec::new())
                .map_err(|e| e.to_string())?;
            if read.slides.len() == count {
                Ok(())
            } else {
                Err("the number of slides differs".to_owned())
            }
        };
        let stamp = package.save(&path, expect, &verify)?;
        if keep {
            self.history.seal();
            self.saved = SavedState {
                state: self.history.state(),
                password: self.deck.package.protection().cloned(),
                file: Some((path, stamp)),
                agreed,
            };
        }
        Ok(Saved::Written)
    }

    /// The package as it is to be written. The one read stays as it is, for
    /// undo may want any of it back.
    fn assemble(
        &self,
        kind: DeckKind,
        unsign: bool,
        drop_macros: bool,
        pictures: &equation::Pictures,
    ) -> Result<Package, PptxError> {
        let read = &self.deck.package;
        let mut out = read.clone();
        let main = self.deck.presentation.part.name.clone();
        // Slides, masters and layouts hold what is written in its own way.
        let pages: BTreeSet<&PartName> = self.deck.pages().map(|(_, part)| part).collect();
        let mut changed: BTreeMap<PartName, (Vec<u8>, Vec<Relationship>)> = BTreeMap::new();
        let mut painter = None;
        for part in self.deck.edited.values() {
            // A page edited and undone is written as it was read, with the
            // relationships nothing names that it came with. One holding an
            // equation is stored otherwise than it is edited.
            if !equation::holds(&part.doc, part.doc.root())
                && read
                    .part(&part.name)
                    .is_ok_and(|bytes| *bytes == *part.doc.to_bytes())
                && read.relationships(Some(&part.name))? == part.rels
            {
                continue;
            }
            let mut rels = part.rels.clone();
            if pages.contains(&part.name) {
                drop_unnamed(part, read, &mut rels);
                self.drop_drawings(&part.rels, &mut rels)?;
            }
            let mut doc = part.doc.clone();
            if pages.contains(&part.name) {
                equation::wrap(&mut doc, &part.name, pictures, &mut out, &mut rels)?;
                self.ink_pictures(part, &mut doc, &mut out, &mut rels, &mut painter)?;
            }
            changed.insert(part.name.clone(), (doc.to_bytes(), rels));
        }
        if drop_macros {
            let (bytes, mut rels) = match changed.remove(&main) {
                Some(held) => held,
                None => (
                    read.part(&main)?.into_owned(),
                    read.relationships(Some(&main))?,
                ),
            };
            rels.retain(|r| !r.kind.ends_with(MACROS));
            changed.insert(main.clone(), (bytes, rels));
        }
        for (name, (bytes, rels)) in changed {
            if *read.part(&name)? != *bytes {
                let content = read.content_type(&name).unwrap_or_default().to_owned();
                out.set_part(name.clone(), &content, bytes)?;
            }
            out.set_relationships(Some(&name), &rels)?;
        }
        if unsign {
            let mut root = out.relationships(None)?;
            root.retain(|r| !r.kind.ends_with(SIGNATURE));
            out.set_relationships(None, &root)?;
        }
        if out.content_type(&main) != Some(kind.content_type()) {
            let bytes = out.part(&main)?.into_owned();
            out.set_part(main, kind.content_type(), bytes)?;
        }
        // Only what something led to, or what this session added, can go:
        // parts nobody ever named are another program's to keep.
        let now = reached(&out)?;
        let mut gone = reached(read)?;
        gone.extend(read.parts().filter(|p| read.is_written(p)).cloned());
        for name in gone.difference(&now) {
            if !name.as_str().ends_with(".rels") {
                out.remove_part(name);
            }
        }
        Ok(out)
    }
}

impl EditSession {
    /// Takes from `rels`, of what were `all`, the stored drawings of the
    /// diagrams that are gone: a drawing is named by its diagram's data part,
    /// not by the slide.
    fn drop_drawings(
        &self,
        all: &[Relationship],
        rels: &mut Vec<Relationship>,
    ) -> Result<(), PptxError> {
        let (mut gone, mut kept) = (HashSet::new(), HashSet::new());
        for relationship in all.iter().filter(|r| r.kind.ends_with("/diagramData")) {
            let Target::Part(data) = &relationship.target else {
                continue;
            };
            let data = self.deck.part(data)?;
            let Some(drawing) = kernkraft_diagram::edit::drawing(&data.doc) else {
                continue;
            };
            if rels.iter().any(|r| r.id == relationship.id) {
                kept.insert(drawing.to_owned());
            } else {
                gone.insert(drawing.to_owned());
            }
        }
        rels.retain(|r| !gone.contains(&r.id) || kept.contains(&r.id));
        Ok(())
    }
}

/// Takes from `rels` those whose element was removed.
fn drop_unnamed(part: &deck::Part, package: &Package, rels: &mut Vec<Relationship>) {
    let doc = &part.doc;
    let namespace = RELATIONSHIPS[usize::from(xml::is_strict(doc))];
    let mut named = HashSet::new();
    let mut open = vec![doc.root()];
    while let Some(node) = open.pop() {
        for name in REFERENCES {
            named.extend(doc.attr(node, Some(namespace), name));
        }
        open.extend(doc.children(node));
    }
    // Other custom XML parts stand for something without being named.
    rels.retain(|r| {
        named.contains(r.id.as_str())
            || !(NAMED_BY_MARKUP.iter().any(|k| r.kind.ends_with(k))
                || ink::leads_to_ink(package, r))
    });
}
