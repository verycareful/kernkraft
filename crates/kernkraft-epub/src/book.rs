// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! An open book. The file is read once and kept; what was edited stands over
//! it entry by entry, so a save writes every other entry as it was.

use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use kernkraft_fs::{Expect, FileStamp, NoProgress, Progress};
use kernkraft_opc::{Archive, OpcError};

use crate::chapter::{Block, Chapter};
use crate::container::{self, folder, resolve, MIMETYPE, MIMETYPE_CONTENT, SIGNATURES};
use crate::edit::History;
use crate::nav::{Toc, TocKind};
use crate::new::{self, NewBook};
use crate::package::Package;
use crate::{EpubError, Limits};

/// The kinds of picture an entry can be taken to be where the manifest does
/// not say.
const PICTURES: [(&str, &str); 6] = [
    ("png", "image/png"),
    ("jpg", "image/jpeg"),
    ("jpeg", "image/jpeg"),
    ("gif", "image/gif"),
    ("svg", "image/svg+xml"),
    ("webp", "image/webp"),
];

/// A chapter, in the order the book is read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChapterInfo {
    /// The manifest's id, which stays the chapter's through every edit.
    pub id: String,
    /// The entry that holds it.
    pub path: String,
    /// Its name in the table of contents, empty where that does not name it.
    pub title: String,
    /// Whether it is part of the reading order proper.
    pub linear: bool,
}

/// An entry of the book's table of contents.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ContentsEntry {
    pub title: String,
    /// The entry it leads to; `None` for a heading that leads nowhere.
    pub path: Option<String>,
    /// The id within it.
    pub anchor: Option<String>,
    /// How many entries it lies inside.
    pub level: usize,
}

/// What the user has to agree to before a save goes ahead.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Question {
    /// The book is signed, and the signature does not hold for an edited one.
    RemovesSignature,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Saved {
    Written,
    /// Nothing was written: save again with those the user agrees to.
    Asks(Vec<Question>),
}

/// The text edits of one chapter, over the chapter as it was before them.
#[derive(Clone)]
pub(crate) struct TextState {
    pub original: Arc<Vec<u8>>,
    pub chapter: Arc<Chapter>,
    pub texts: BTreeMap<usize, String>,
    pub bytes: Arc<Vec<u8>>,
}

/// What stands in place of an entry of the file.
#[derive(Clone)]
pub(crate) enum State {
    Gone,
    Bytes(Arc<Vec<u8>>),
    Text(Box<TextState>),
}

impl State {
    pub fn bytes(&self) -> Option<&[u8]> {
        match self {
            State::Gone => None,
            State::Bytes(bytes) => Some(bytes),
            State::Text(text) => Some(&text.bytes),
        }
    }
}

pub(crate) type Overlay = BTreeMap<String, State>;

#[derive(Clone)]
pub struct Book {
    /// The file as it was opened.
    archive: Arc<Archive>,
    pub(crate) limits: Limits,
    pub(crate) overlay: Overlay,
    /// What stood over the file at the last save.
    saved: Overlay,
    file: Option<(PathBuf, FileStamp)>,
    /// The signature's removal was agreed to for this file.
    agreed: bool,
    pub(crate) opf_path: String,
    pub(crate) package: Arc<Package>,
    pub(crate) chapters: Vec<ChapterInfo>,
    pub(crate) history: History,
}

fn not_a_book(error: OpcError) -> EpubError {
    match error {
        OpcError::NotAPackage => EpubError::NotABook("it is not a ZIP archive"),
        OpcError::Cancelled => EpubError::Cancelled,
        OpcError::Encrypted => EpubError::Drm("an encrypted ZIP archive"),
        other => EpubError::Archive(other),
    }
}

impl Book {
    pub fn open(path: &Path, limits: &Limits, progress: &dyn Progress) -> Result<Book, EpubError> {
        let stamp = FileStamp::of(path).map_err(OpcError::from)?;
        let archive = Archive::open(path, limits, progress).map_err(not_a_book)?;
        let depth = depth(limits);
        container::check_protection(&archive, depth)?;
        let opf_path = container::package_path(&archive, depth)?;
        let package = Package::read(&archive.read(&opf_path)?, &opf_path, depth)?;
        let mut book = Book {
            archive: Arc::new(archive),
            limits: *limits,
            overlay: Overlay::new(),
            saved: Overlay::new(),
            file: Some((path.to_owned(), stamp)),
            agreed: false,
            opf_path,
            package: Arc::new(package),
            chapters: Vec::new(),
            history: History::default(),
        };
        book.chapters = book.listed()?;
        if book.chapters.is_empty() {
            return Err(EpubError::NotABook("it has no chapters"));
        }
        Ok(book)
    }

    /// Makes a new book at `path`, never over a file that is there.
    pub fn create(path: &Path, book: NewBook) -> Result<Book, EpubError> {
        let limits = Limits::default();
        new::archive(&book, &limits)?.save(path, Expect::Nothing, Some(MIMETYPE), &|_| Ok(()))?;
        Book::open(path, &limits, &NoProgress)
    }

    pub fn title(&self) -> &str {
        &self.package.title
    }

    pub fn authors(&self) -> &[String] {
        &self.package.authors
    }

    pub fn language(&self) -> &str {
        &self.package.language
    }

    /// Whether the next page is to the left, or `None` when the book does
    /// not say.
    pub fn pages_right_to_left(&self) -> Option<bool> {
        self.package.pages_right_to_left
    }

    pub fn chapters(&self) -> &[ChapterInfo] {
        &self.chapters
    }

    /// The table of contents in order: the navigation document's, else the
    /// NCX's where that has none.
    pub fn table_of_contents(&self) -> Result<Vec<ContentsEntry>, EpubError> {
        for kind in [TocKind::Nav, TocKind::Ncx] {
            let Some(toc) = self.toc(kind)? else {
                continue;
            };
            let entries: Vec<ContentsEntry> = toc
                .points()
                .into_iter()
                .map(|p| ContentsEntry {
                    level: toc.level(p.node),
                    title: p.label,
                    path: p.target,
                    anchor: p.anchor,
                })
                .collect();
            if !entries.is_empty() {
                return Ok(entries);
            }
        }
        Ok(Vec::new())
    }

    pub(crate) fn info(&self, chapter: &str) -> Result<&ChapterInfo, EpubError> {
        self.chapters
            .iter()
            .find(|c| c.id == chapter)
            .ok_or_else(|| EpubError::NoChapter(chapter.to_owned()))
    }

    /// The entry as it stands now, or `None` where the book has none.
    pub(crate) fn current(&self, name: &str) -> Result<Option<Cow<'_, [u8]>>, EpubError> {
        if let Some(state) = self.overlay.get(name) {
            return Ok(state.bytes().map(Cow::Borrowed));
        }
        match self.archive.contains(name) {
            true => Ok(Some(self.archive.read(name)?)),
            false => Ok(None),
        }
    }

    pub(crate) fn exists(&self, name: &str) -> bool {
        match self.overlay.get(name) {
            Some(state) => !matches!(state, State::Gone),
            None => self.archive.contains(name),
        }
    }

    /// Whether any entry, edited or not, has this name apart from case.
    pub(crate) fn name_taken(&self, name: &str) -> bool {
        let same = |other: &str| other.eq_ignore_ascii_case(name);
        self.archive.names().any(same) || self.overlay.keys().any(|k| same(k))
    }

    /// A chapter's entry, parsed, with the text edits standing over it.
    pub(crate) fn text_state(&self, path: &str) -> Result<TextState, EpubError> {
        if let Some(State::Text(state)) = self.overlay.get(path) {
            return Ok((**state).clone());
        }
        let bytes = self
            .current(path)?
            .ok_or_else(|| EpubError::NoChapter(path.to_owned()))?
            .into_owned();
        let chapter = Chapter::read(&bytes, depth(&self.limits), path)?;
        let bytes = Arc::new(bytes);
        Ok(TextState {
            original: bytes.clone(),
            chapter: Arc::new(chapter),
            texts: BTreeMap::new(),
            bytes,
        })
    }

    /// The blocks of a chapter, in order; a block is named by its place here.
    pub fn blocks(&self, chapter: &str) -> Result<Vec<Block>, EpubError> {
        let path = self.info(chapter)?.path.clone();
        let state = self.text_state(&path)?;
        let mut blocks = state.chapter.edited_blocks(&state.texts)?;
        for (at, block) in blocks.iter_mut().enumerate() {
            if let Some(picture) = block.picture.as_mut() {
                picture.entry = state
                    .chapter
                    .picture_source(at)
                    .filter(|src| !src.contains(':'))
                    .map(|src| resolve(folder(&path), src))
                    .filter(|entry| self.exists(entry));
            }
        }
        Ok(blocks)
    }

    /// The bytes of a picture and its media type.
    pub fn image(&self, entry: &str) -> Result<(Vec<u8>, String), EpubError> {
        let missing = || EpubError::NoImage(entry.to_owned());
        let listed = self
            .package
            .items
            .iter()
            .find(|i| i.path.as_deref() == Some(entry))
            .map(|i| i.media_type.clone());
        let kind = match listed {
            Some(kind) => kind,
            None => entry
                .rsplit_once('.')
                .and_then(|(_, ext)| PICTURES.iter().find(|(e, _)| ext.eq_ignore_ascii_case(e)))
                .map(|(_, kind)| (*kind).to_owned())
                .ok_or_else(missing)?,
        };
        if !kind.starts_with("image/") {
            return Err(missing());
        }
        let bytes = self.current(entry)?.ok_or_else(missing)?.into_owned();
        Ok((bytes, kind))
    }

    pub(crate) fn toc(&self, kind: TocKind) -> Result<Option<Toc>, EpubError> {
        let item = match kind {
            TocKind::Nav => self.package.nav(),
            TocKind::Ncx => self.package.ncx(),
        };
        let Some(path) = item.and_then(|i| i.path.clone()) else {
            return Ok(None);
        };
        match self.current(&path)? {
            Some(bytes) => Ok(Some(Toc::read(&bytes, &path, kind, depth(&self.limits))?)),
            None => Ok(None),
        }
    }

    /// The chapters the spine names, with their names in the contents.
    fn listed(&self) -> Result<Vec<ChapterInfo>, EpubError> {
        // A table of contents that cannot be read names no chapter.
        let labels = |kind| -> BTreeMap<String, String> {
            let mut labels = BTreeMap::new();
            for point in self
                .toc(kind)
                .ok()
                .flatten()
                .map(|t| t.points())
                .unwrap_or_default()
            {
                if let Some(target) = point.target.filter(|_| !point.label.is_empty()) {
                    labels.entry(target).or_insert(point.label);
                }
            }
            labels
        };
        let mut titles = labels(TocKind::Nav);
        if titles.is_empty() {
            titles = labels(TocKind::Ncx);
        }
        let mut seen = BTreeSet::new();
        let package = &self.package;
        // Backwards, so that the first of two items with one id stands.
        let items: BTreeMap<&str, _> = package
            .items
            .iter()
            .rev()
            .map(|item| (item.id.as_str(), item))
            .collect();
        Ok(package
            .spine_items
            .iter()
            .filter_map(|r| {
                let item = *items.get(r.idref.as_str())?;
                let path = item.path.clone().filter(|p| self.exists(p))?;
                seen.insert(item.id.clone()).then(|| ChapterInfo {
                    id: item.id.clone(),
                    title: titles.get(&path).cloned().unwrap_or_default(),
                    path,
                    linear: r.linear,
                })
            })
            .collect())
    }

    /// Reads the package document and the chapters again after a change.
    pub(crate) fn reload(&mut self) -> Result<(), EpubError> {
        let bytes = self
            .current(&self.opf_path)?
            .ok_or(EpubError::NotABook("its package document is missing"))?
            .into_owned();
        self.package = Arc::new(Package::read(&bytes, &self.opf_path, depth(&self.limits))?);
        self.chapters = self.listed()?;
        Ok(())
    }

    /// What `name` holds with `overlay` over the file.
    fn held<'a>(&'a self, name: &str, overlay: &'a Overlay) -> Option<Cow<'a, [u8]>> {
        match overlay.get(name) {
            Some(state) => state.bytes().map(Cow::Borrowed),
            None => self
                .archive
                .contains(name)
                .then(|| self.archive.read(name).ok())
                .flatten(),
        }
    }

    /// Whether `name` holds something else in `a` than in `b`.
    fn differs(&self, name: &str, a: &Overlay, b: &Overlay) -> bool {
        self.held(name, a) != self.held(name, b)
    }

    fn any_differs(&self, a: &Overlay, b: &Overlay) -> bool {
        let names: BTreeSet<&String> = a.keys().chain(b.keys()).collect();
        names.into_iter().any(|name| self.differs(name, a, b))
    }

    /// Whether the book holds changes the last save did not write.
    pub fn is_modified(&self) -> bool {
        self.any_differs(&self.overlay, &self.saved)
    }

    /// Saves to the file the book was read from or last saved as, if nothing
    /// else has changed it since.
    pub fn save(&mut self, accepted: &[Question]) -> Result<Saved, EpubError> {
        let Some((path, stamp)) = self.file.clone() else {
            return Err(EpubError::Refused("the book has no file yet"));
        };
        let agreed = self.agreed || accepted.contains(&Question::RemovesSignature);
        self.write(path, Expect::Unchanged(&stamp), agreed, true)
    }

    /// Saves as another file, which becomes the book's. A file already there
    /// is kept unless `replace`.
    pub fn save_as(
        &mut self,
        path: &Path,
        replace: bool,
        accepted: &[Question],
    ) -> Result<Saved, EpubError> {
        let agreed = accepted.contains(&Question::RemovesSignature);
        self.write(path.to_owned(), expect(replace), agreed, true)
    }

    /// Writes the book to another file and stays with the one it has.
    pub fn save_copy(
        &mut self,
        path: &Path,
        replace: bool,
        accepted: &[Question],
    ) -> Result<Saved, EpubError> {
        let agreed = accepted.contains(&Question::RemovesSignature);
        self.write(path.to_owned(), expect(replace), agreed, false)
    }

    fn write(
        &mut self,
        path: PathBuf,
        expect: Expect<'_>,
        agreed: bool,
        keep: bool,
    ) -> Result<Saved, EpubError> {
        let edited = self.any_differs(&self.overlay, &Overlay::new());
        let signed = self.archive.contains(SIGNATURES);
        if edited && signed && !agreed {
            return Ok(Saved::Asks(vec![Question::RemovesSignature]));
        }
        let mut over = self.overlay.clone();
        // A book of EPUB 3 records when it was last changed.
        if edited && self.is_modified() && self.package.is_version_3() {
            let change = self.package.set_modified(&new::now());
            let bytes = self.package.write(vec![change])?;
            over.insert(self.opf_path.clone(), State::Bytes(Arc::new(bytes)));
        }
        if edited && signed {
            over.insert(SIGNATURES.to_owned(), State::Gone);
        }
        let mut out = (*self.archive).clone();
        for (name, state) in &over {
            match state.bytes() {
                None => out.remove(name),
                // An entry put back as it was stays as it was packed.
                Some(bytes) => {
                    if !out.contains(name) || *out.read(name)? != *bytes {
                        out.set(name, bytes.to_vec());
                    }
                }
            }
        }
        if !out.contains(MIMETYPE) {
            out.set(MIMETYPE, MIMETYPE_CONTENT.to_vec());
        }
        let depth = depth(&self.limits);
        let chapters = self.package.spine_items.len();
        let opf_path = self.opf_path.clone();
        let verify = |written: &Archive| {
            let read = container::package_path(written, depth)
                .and_then(|p| {
                    let bytes = written.read(&p)?;
                    Package::read(&bytes, &p, depth)
                })
                .map_err(|e| e.to_string())?;
            if read.path == opf_path && read.spine_items.len() == chapters {
                Ok(())
            } else {
                Err("the book does not read back as it was".to_owned())
            }
        };
        let stamp = out.save(&path, expect, Some(MIMETYPE), &verify)?;
        if keep {
            self.overlay = over;
            self.saved = self.overlay.clone();
            self.package = Arc::new(Package::read(
                &self
                    .current(&self.opf_path)?
                    .ok_or(EpubError::NotABook("its package document is missing"))?,
                &self.opf_path,
                depth,
            )?);
            self.history.seal();
            self.file = Some((path, stamp));
            self.agreed = agreed;
        }
        Ok(Saved::Written)
    }
}

fn expect(replace: bool) -> Expect<'static> {
    match replace {
        true => Expect::Anything,
        false => Expect::Nothing,
    }
}

pub(crate) fn depth(limits: &Limits) -> usize {
    usize::try_from(limits.max_xml_depth).unwrap_or(usize::MAX)
}
