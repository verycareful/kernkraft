// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Editing an open book. Each operation is one step of undo and changes only
//! the entries it needs to.

use std::collections::{BTreeMap, VecDeque};
use std::sync::Arc;
use std::time::{Duration, Instant};

use crate::book::{depth, Book, State};
use crate::chapter::{visible, BlockKind, Chapter, Restructured};
use crate::container::{folder, resolve};
use crate::markup::{Change, Id};
use crate::nav::{Toc, TocKind};
use crate::new;
use crate::package::{Package, XHTML_TYPE};
use crate::EpubError;

/// Text changes to one block no further apart than this are one step of undo.
const TYPING_PAUSE: Duration = Duration::from_secs(1);
/// What the steps of undo may hold: enough for thousands of edits to large
/// chapters, within what a phone can spare.
const HISTORY: usize = 256 * 1024 * 1024;

/// A look that can be given to a stretch of text, or taken from it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Style {
    Bold,
    Italic,
    Underline,
    Strike,
}

#[derive(Debug, Clone)]
pub enum BookOp {
    /// The text of the block at `block` in [`Book::blocks`].
    SetText {
        chapter: String,
        block: usize,
        text: String,
    },
    /// Gives the bytes `from..to` of a block's text a style, or takes it away.
    Format {
        chapter: String,
        block: usize,
        from: usize,
        to: usize,
        style: Style,
        on: bool,
    },
    /// Enter at byte `at` of a block's text: the block becomes two, or in
    /// preformatted text gets a new line.
    Split {
        chapter: String,
        block: usize,
        at: usize,
    },
    /// Backspace at the start of a block: it joins the one before.
    Join {
        chapter: String,
        block: usize,
    },
    /// Makes a paragraph or heading a heading of this level, or a paragraph.
    SetKind {
        chapter: String,
        block: usize,
        heading: Option<u8>,
    },
    /// A new chapter at place `at` of the reading order.
    AddChapter {
        at: usize,
        title: String,
    },
    /// Renames a chapter in the table of contents.
    RenameChapter {
        chapter: String,
        title: String,
    },
    /// Moves a chapter to place `to` of the reading order.
    MoveChapter {
        chapter: String,
        to: usize,
    },
    DeleteChapter {
        chapter: String,
    },
    /// What is `None` stays.
    SetMetadata {
        title: Option<String>,
        authors: Option<Vec<String>>,
        language: Option<String>,
    },
}

/// What an edit changed, so that an app asks again for that alone.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Changed {
    /// The chapters whose blocks differ.
    pub chapters: Vec<String>,
    /// The list of chapters or a name in it.
    pub structure: bool,
    /// The title, authors or language.
    pub metadata: bool,
    /// The chapter an operation added.
    pub added: Option<String>,
    /// Where the caret belongs after a split or a join.
    pub caret: Option<Caret>,
}

/// A place in a chapter: a block, and a byte of its text.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Caret {
    pub block: usize,
    pub offset: usize,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct FindOptions {
    pub match_case: bool,
    pub whole_word: bool,
}

/// A stretch of a block's text, in bytes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Match {
    pub chapter: String,
    pub block: usize,
    pub from: usize,
    pub to: usize,
    /// The words found there. A replace is refused where they have changed
    /// since; `None` takes whatever stands there.
    pub found: Option<String>,
}

/// An entry before a step and after it; `None` is the file's own.
type EntryChange = (String, Option<State>, Option<State>);

#[derive(Clone)]
struct Step {
    entries: Vec<EntryChange>,
    changed: Changed,
    /// The chapter and block typed in, and when.
    typing: Option<(String, usize, Instant)>,
    bytes: usize,
}

#[derive(Clone, Default)]
pub(crate) struct History {
    done: VecDeque<Step>,
    undone: Vec<Step>,
    held: usize,
}

impl History {
    fn record(&mut self, step: Step) {
        self.undone.clear();
        let joins = |last: &Step| match (&last.typing, &step.typing) {
            (Some((chapter, block, when)), Some((c, b, now))) => {
                chapter == c && block == b && now.duration_since(*when) <= TYPING_PAUSE
            }
            _ => false,
        };
        if self.done.back().is_some_and(joins) {
            if let Some(last) = self.done.back_mut() {
                self.held -= last.bytes;
                for (name, before, after) in step.entries {
                    match last.entries.iter_mut().find(|e| e.0 == name) {
                        Some(held) => held.2 = after,
                        None => last.entries.push((name, before, after)),
                    }
                }
                last.typing = step.typing;
                last.bytes = weigh(&last.entries);
                self.held += last.bytes;
            }
        } else {
            self.held += step.bytes;
            self.done.push_back(step);
        }
        while self.held > HISTORY && self.done.len() > 1 {
            if let Some(step) = self.done.pop_front() {
                self.held -= step.bytes;
            }
        }
    }

    /// Ends what the last step can be joined with.
    pub fn seal(&mut self) {
        if let Some(step) = self.done.back_mut() {
            step.typing = None;
        }
    }
}

fn weigh(entries: &[EntryChange]) -> usize {
    entries
        .iter()
        .filter_map(|(_, _, after)| after.as_ref().and_then(State::bytes))
        .map(<[u8]>::len)
        .sum()
}

fn text_of<'a>(
    chapter: &'a Chapter,
    texts: &'a BTreeMap<usize, String>,
    block: usize,
) -> Option<String> {
    let base = chapter.base_text(block)?;
    Some(texts.get(&block).cloned().unwrap_or(base))
}

fn bytes_state(bytes: Vec<u8>) -> Option<State> {
    Some(State::Bytes(Arc::new(bytes)))
}

/// The places to replace in one chapter, by block.
type Spans<'a> = BTreeMap<usize, Vec<(usize, usize, Option<&'a str>)>>;

/// The new entries an operation makes, by name.
type Entries = Vec<(String, Option<State>)>;

impl Book {
    /// Makes the entries what `entries` says, as one step of undo.
    fn commit(
        &mut self,
        entries: Entries,
        changed: Changed,
        typing: Option<(String, usize)>,
    ) -> Result<Changed, EpubError> {
        let step: Vec<EntryChange> = entries
            .into_iter()
            .map(|(name, after)| {
                let before = self.overlay.get(&name).cloned();
                (name, before, after)
            })
            .collect();
        self.put(&step, true);
        if let Err(error) = self.reload() {
            self.put(&step, false);
            self.reload()?;
            return Err(error);
        }
        let bytes = weigh(&step);
        self.history.record(Step {
            entries: step,
            changed: changed.clone(),
            typing: typing.map(|(chapter, block)| (chapter, block, Instant::now())),
            bytes,
        });
        Ok(changed)
    }

    fn put(&mut self, step: &[EntryChange], forward: bool) {
        for (name, before, after) in step {
            match if forward { after } else { before } {
                Some(state) => {
                    self.overlay.insert(name.clone(), state.clone());
                }
                None => {
                    self.overlay.remove(name);
                }
            }
        }
    }

    pub fn can_undo(&self) -> bool {
        !self.history.done.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.history.undone.is_empty()
    }

    pub fn undo(&mut self) -> Option<Changed> {
        let mut step = self.history.done.pop_back()?;
        step.typing = None;
        self.history.held -= step.bytes;
        self.put(&step.entries, false);
        // The entries read before, so reading them again cannot fail.
        self.reload().ok()?;
        let changed = step.changed.clone();
        self.history.undone.push(step);
        self.history.seal();
        Some(changed)
    }

    pub fn redo(&mut self) -> Option<Changed> {
        let step = self.history.undone.pop()?;
        self.put(&step.entries, true);
        self.reload().ok()?;
        let changed = step.changed.clone();
        self.history.held += step.bytes;
        self.history.done.push_back(step);
        Some(changed)
    }

    pub fn apply(&mut self, op: BookOp) -> Result<Changed, EpubError> {
        match op {
            BookOp::SetText {
                chapter,
                block,
                text,
            } => self.set_text(chapter, block, text),
            BookOp::Format {
                chapter,
                block,
                from,
                to,
                style,
                on,
            } => self.restyle(chapter, block, |current, at| {
                current.format(at, from..to, style, on)
            }),
            BookOp::Split { chapter, block, at } => self.split(chapter, block, at),
            BookOp::Join { chapter, block } => self.join(chapter, block),
            BookOp::SetKind {
                chapter,
                block,
                heading,
            } => self.restyle(chapter, block, |current, at| {
                current.set_heading(at, heading)
            }),
            BookOp::AddChapter { at, title } => self.add_chapter(at, &title),
            BookOp::RenameChapter { chapter, title } => self.rename_chapter(&chapter, &title),
            BookOp::MoveChapter { chapter, to } => self.move_chapter(&chapter, to),
            BookOp::DeleteChapter { chapter } => self.delete_chapter(&chapter),
            BookOp::SetMetadata {
                title,
                authors,
                language,
            } => self.set_metadata(title, authors, language),
        }
    }

    fn set_text(&mut self, id: String, block: usize, text: String) -> Result<Changed, EpubError> {
        let path = self.info(&id)?.path.clone();
        let mut state = self.text_state(&path)?;
        let base = state
            .chapter
            .base_text(block)
            .ok_or(EpubError::NoBlock(block))?;
        let before = state.bytes.clone();
        if text == base {
            state.texts.remove(&block);
        } else {
            state.texts.insert(block, text);
        }
        state.bytes = match state.texts.is_empty() {
            true => state.original.clone(),
            false => Arc::new(state.chapter.write(&state.texts)?),
        };
        if state.bytes == before {
            return Ok(Changed::default());
        }
        let changed = Changed {
            chapters: vec![id.clone()],
            ..Changed::default()
        };
        let entries = vec![(path, Some(State::Text(Box::new(state))))];
        self.commit(entries, changed, Some((id, block)))
    }

    /// A change to the markup of one block: the chapter as it reads now
    /// becomes the one later text edits stand over.
    fn restyle(
        &mut self,
        id: String,
        block: usize,
        change: impl FnOnce(&Chapter, usize) -> Result<Vec<u8>, EpubError>,
    ) -> Result<Changed, EpubError> {
        let path = self.info(&id)?.path.clone();
        let state = self.text_state(&path)?;
        let current = Chapter::read(&state.bytes, depth(&self.limits), &path)?;
        let found = state.chapter.locate(&state.texts, block, &current)?;
        let at = found.segment.ok_or(EpubError::NoBlock(block))?;
        let bytes = change(&current, at)?;
        if bytes == *state.bytes {
            return Ok(Changed::default());
        }
        // A level more of nesting must not leave a chapter that cannot be
        // read again.
        Chapter::read(&bytes, depth(&self.limits), &path)?;
        let changed = Changed {
            chapters: vec![id],
            ..Changed::default()
        };
        self.commit(vec![(path, bytes_state(bytes))], changed, None)
    }

    fn split(&mut self, id: String, block: usize, at: usize) -> Result<Changed, EpubError> {
        let path = self.info(&id)?.path.clone();
        let state = self.text_state(&path)?;
        let current = Chapter::read(&state.bytes, depth(&self.limits), &path)?;
        let found = state.chapter.locate(&state.texts, block, &current)?;
        // In preformatted text a new line is a character like any other.
        let shown = found.segment.map(|s| current.blocks().swap_remove(s));
        if let Some(shown) = shown.filter(|b| b.kind == BlockKind::Preformatted) {
            if !shown.text.is_char_boundary(at) {
                return Err(EpubError::BadValue(format!("the place {at}")));
            }
            let mut text = shown.text;
            text.insert(at, '\n');
            let mut changed = self.set_text(id, block, text)?;
            changed.caret = Some(Caret {
                block,
                offset: at + 1,
            });
            return Ok(changed);
        }
        let made = current.split(found, at)?;
        self.restructure(id, path, made)
    }

    fn join(&mut self, id: String, block: usize) -> Result<Changed, EpubError> {
        let previous = block
            .checked_sub(1)
            .ok_or(EpubError::Refused("there is no block before the first"))?;
        let path = self.info(&id)?.path.clone();
        let state = self.text_state(&path)?;
        let current = Chapter::read(&state.bytes, depth(&self.limits), &path)?;
        let second = state.chapter.locate(&state.texts, block, &current)?;
        let first = state.chapter.locate(&state.texts, previous, &current)?;
        let made = current.join(first, second)?;
        self.restructure(id, path, made)
    }

    /// Takes a chapter whose blocks were split or joined, as one step.
    fn restructure(
        &mut self,
        id: String,
        path: String,
        made: Restructured,
    ) -> Result<Changed, EpubError> {
        let changed = Changed {
            chapters: vec![id],
            caret: Some(made.caret),
            ..Changed::default()
        };
        self.commit(vec![(path, bytes_state(made.bytes))], changed, None)
    }

    /// The package document with `changes` made.
    fn package_with(&self, changes: Vec<Change>) -> Result<(String, Option<State>), EpubError> {
        let bytes = self.package.write(changes)?;
        Ok((self.opf_path.clone(), bytes_state(bytes)))
    }

    fn contents(&self) -> Result<Vec<Toc>, EpubError> {
        Ok([self.toc(TocKind::Nav)?, self.toc(TocKind::Ncx)?]
            .into_iter()
            .flatten()
            .collect())
    }

    fn add_chapter(&mut self, at: usize, title: &str) -> Result<Changed, EpubError> {
        let title = title.trim();
        if title.is_empty() {
            return Err(EpubError::BadValue("an empty chapter name".to_owned()));
        }
        if at > self.chapters.len() {
            return Err(EpubError::BadValue(format!("chapter place {at}")));
        }
        let package = &self.package;
        let dir = self
            .chapters
            .first()
            .map_or(folder(&self.opf_path), |c| folder(&c.path))
            .to_owned();
        let join = |file: String| match dir.as_str() {
            "" => file,
            dir => format!("{dir}/{file}"),
        };
        let ids: Vec<&str> = package
            .markup
            .elements()
            .filter_map(|e| package.markup.attr(e, "id"))
            .collect();
        let (id, path) = (1..)
            .map(|n| (format!("chapter-{n}"), join(format!("chapter-{n}.xhtml"))))
            .find(|(id, path)| !ids.contains(&id.as_str()) && !self.name_taken(path))
            .ok_or(EpubError::Refused("no name is free for a new chapter"))?;
        let next = self.chapters.get(at).map(|c| c.path.clone());
        let markup = &package.markup;
        let prefix = markup.prefix(package.manifest);
        let href = crate::container::relative(folder(&self.opf_path), &path);
        let item =
            format!("<{prefix}item id=\"{id}\" href=\"{href}\" media-type=\"{XHTML_TYPE}\"/>");
        let itemref = format!("<{prefix}itemref idref=\"{id}\"/>");
        let place = self.chapters.get(at).and_then(|c| self.itemref(&c.id));
        let changes = vec![
            markup.append(package.manifest, &item),
            match place {
                Some(next) => markup.before(next, &itemref),
                None => markup.append(package.spine, &itemref),
            },
        ];
        let mut entries = vec![self.package_with(changes)?];
        for toc in self.contents()? {
            let point = toc.new_point(&path, title);
            entries.push((
                toc.path.clone(),
                bytes_state(toc.insert(&point, next.as_deref())?.bytes()?),
            ));
        }
        let chapter = new::chapter(title, &self.package.language);
        entries.push((path, bytes_state(chapter.into_bytes())));
        let changed = Changed {
            structure: true,
            added: Some(id),
            ..Changed::default()
        };
        self.commit(entries, changed, None)
    }

    /// The spine's element for a chapter.
    fn itemref(&self, id: &str) -> Option<Id> {
        self.package
            .spine_items
            .iter()
            .find(|r| r.idref == id)
            .map(|r| r.node)
    }

    fn rename_chapter(&mut self, id: &str, title: &str) -> Result<Changed, EpubError> {
        let title = title.trim();
        if title.is_empty() {
            return Err(EpubError::BadValue("an empty chapter name".to_owned()));
        }
        let at = self.position(id)?;
        let path = self.chapters[at].path.clone();
        let tocs = self.contents()?;
        if tocs.is_empty() {
            return Err(EpubError::Refused(
                "the book has no table of contents to name chapters in",
            ));
        }
        let mut entries = Entries::new();
        for toc in tocs {
            let renamed = match toc.rename(&path, title)? {
                Some(renamed) => renamed,
                None => {
                    let next =
                        self.next_listed(&toc, self.chapters[at + 1..].iter().map(|c| &c.path));
                    toc.insert(&toc.new_point(&path, title), next.as_deref())?
                }
            };
            entries.push((toc.path.clone(), bytes_state(renamed.bytes()?)));
        }
        let changed = Changed {
            structure: true,
            ..Changed::default()
        };
        self.commit(entries, changed, None)
    }

    /// The first of `paths` the contents has an entry for.
    fn next_listed<'a>(
        &self,
        toc: &Toc,
        mut paths: impl Iterator<Item = &'a String>,
    ) -> Option<String> {
        let points = toc.points();
        paths
            .find(|p| points.iter().any(|q| q.target.as_ref() == Some(p)))
            .cloned()
    }

    fn position(&self, id: &str) -> Result<usize, EpubError> {
        self.chapters
            .iter()
            .position(|c| c.id == id)
            .ok_or_else(|| EpubError::NoChapter(id.to_owned()))
    }

    fn move_chapter(&mut self, id: &str, to: usize) -> Result<Changed, EpubError> {
        let from = self.position(id)?;
        if to >= self.chapters.len() {
            return Err(EpubError::BadValue(format!("chapter place {to}")));
        }
        if to == from {
            return Ok(Changed::default());
        }
        let mut order: Vec<(String, String)> = self
            .chapters
            .iter()
            .map(|c| (c.id.clone(), c.path.clone()))
            .collect();
        let moved = order.remove(from);
        order.insert(to, moved.clone());
        let package = &self.package;
        let markup = &package.markup;
        let element = self
            .itemref(id)
            .ok_or_else(|| EpubError::NoChapter(id.to_owned()))?;
        let written = markup.source[markup.node(element).span.clone()].to_owned();
        let mut changes = vec![Change {
            span: markup.line_span(element),
            text: String::new(),
        }];
        changes.push(
            match order.get(to + 1).and_then(|(next, _)| self.itemref(next)) {
                Some(next) => markup.before(next, &written),
                None => markup.append(package.spine, &written),
            },
        );
        let mut entries = vec![self.package_with(changes)?];
        for toc in self.contents()? {
            let (without, taken) = toc.remove(&moved.1, false)?;
            if taken.is_empty() {
                continue;
            }
            let next = self.next_listed(&without, order[to + 1..].iter().map(|(_, p)| p));
            let moved = without.insert(&taken, next.as_deref())?;
            entries.push((toc.path.clone(), bytes_state(moved.bytes()?)));
        }
        let changed = Changed {
            structure: true,
            ..Changed::default()
        };
        self.commit(entries, changed, None)
    }

    fn delete_chapter(&mut self, id: &str) -> Result<Changed, EpubError> {
        let at = self.position(id)?;
        if self.chapters.len() == 1 {
            return Err(EpubError::Refused("a book keeps at least one chapter"));
        }
        let path = self.chapters[at].path.clone();
        let package = &self.package;
        if package.nav().and_then(|n| n.path.as_ref()) == Some(&path) {
            return Err(EpubError::Refused("the contents page cannot be deleted"));
        }
        let markup = &package.markup;
        let gone = |node: Id| Change {
            span: markup.line_span(node),
            text: String::new(),
        };
        let mut changes: Vec<Change> = package
            .spine_items
            .iter()
            .filter(|r| r.idref == id)
            .map(|r| gone(r.node))
            .collect();
        let item = package
            .item(id)
            .ok_or_else(|| EpubError::NoChapter(id.to_owned()))?;
        changes.push(gone(item.node));
        let mut entries: Entries = Vec::new();
        // The same file may be listed again under another id.
        let shared = package
            .items
            .iter()
            .any(|i| i.id != id && i.path.as_ref() == Some(&path));
        if !shared {
            entries.push((path.clone(), Some(State::Gone)));
        }
        // A media overlay only this chapter named goes with it.
        if let Some(overlay) = markup.attr(item.node, "media-overlay") {
            let named = |other: &crate::package::Item| {
                other.id != id && markup.attr(other.node, "media-overlay") == Some(overlay)
            };
            if !package.items.iter().any(named) {
                if let Some(smil) = package.item(overlay) {
                    changes.push(gone(smil.node));
                    if let Some(path) = &smil.path {
                        entries.push((path.clone(), Some(State::Gone)));
                    }
                }
            }
        }
        // What names the removed item by its id goes, or stops naming it.
        let refines = format!("#{id}");
        changes.extend(
            markup
                .elements()
                .filter(|&e| markup.attr(e, "refines") == Some(refines.as_str()))
                .map(gone),
        );
        changes.extend(
            package
                .items
                .iter()
                .filter(|i| i.id != id && markup.attr(i.node, "fallback") == Some(id))
                .filter_map(|i| markup.remove_attr(i.node, "fallback")),
        );
        // EPUB 2's guide leads into chapters too.
        let base = folder(&self.opf_path);
        changes.extend(
            markup
                .elements()
                .filter(|&e| markup.name(e) == "reference")
                .filter(|&e| {
                    markup
                        .attr(e, "href")
                        .is_some_and(|href| resolve(base, href) == path)
                })
                .map(gone),
        );
        entries.push(self.package_with(changes)?);
        let remaining: Vec<&str> = self
            .chapters
            .iter()
            .filter(|c| c.id != id)
            .map(|c| c.path.as_str())
            .collect();
        for toc in self.contents()? {
            let (mut without, _) = toc.remove(&path, true)?;
            if without.points().is_empty() {
                // A table of contents lists something: the first chapter left.
                if let Some(first) = remaining.first() {
                    let point = without.new_point(first, &self.name_of(first)?);
                    without = without.insert(&point, None)?;
                }
            }
            entries.push((toc.path.clone(), bytes_state(without.bytes()?)));
        }
        let changed = Changed {
            structure: true,
            ..Changed::default()
        };
        self.commit(entries, changed, None)
    }

    /// What to call a chapter the contents does not name: its first block of
    /// text, else the book's title.
    fn name_of(&self, path: &str) -> Result<String, EpubError> {
        let state = self.text_state(path)?;
        Ok(state
            .chapter
            .edited_blocks(&state.texts)?
            .into_iter()
            .map(|b| b.text)
            .find(|t| !visible(t).is_empty())
            .unwrap_or_else(|| self.package.title.clone()))
    }

    fn set_metadata(
        &mut self,
        title: Option<String>,
        authors: Option<Vec<String>>,
        language: Option<String>,
    ) -> Result<Changed, EpubError> {
        let package: &Package = &self.package;
        let mut changes = Vec::new();
        if let Some(title) = title.as_deref().map(str::trim) {
            if title.is_empty() {
                return Err(EpubError::BadValue("an empty title".to_owned()));
            }
            if title != package.title {
                changes.push(package.set_dublin("title", title));
            }
        }
        if let Some(language) = language.as_deref().map(str::trim) {
            if !new::is_language(language) {
                return Err(EpubError::BadValue(format!("the language {language}")));
            }
            if language != package.language {
                changes.push(package.set_dublin("language", language));
            }
        }
        if let Some(authors) = authors {
            let authors: Vec<String> = authors
                .iter()
                .map(|a| a.trim().to_owned())
                .filter(|a| !a.is_empty())
                .collect();
            if authors != package.authors {
                changes.extend(package.set_authors(&authors));
            }
        }
        if changes.is_empty() {
            return Ok(Changed::default());
        }
        let mut entries = vec![self.package_with(changes)?];
        // EPUB 2's readers show the NCX's own copy of the title.
        if let Some(title) = title.as_deref().map(str::trim) {
            if let Some(toc) = self.toc(TocKind::Ncx)? {
                if let Some(toc) = toc.retitle(title)? {
                    entries.push((toc.path.clone(), bytes_state(toc.bytes()?)));
                }
            }
        }
        let changed = Changed {
            metadata: true,
            ..Changed::default()
        };
        self.commit(entries, changed, None)
    }

    /// Every place `query` stands in the text of the book, in reading order.
    pub fn find(&self, query: &str, options: FindOptions) -> Result<Vec<Match>, EpubError> {
        let mut found = Vec::new();
        if query.is_empty() {
            return Ok(found);
        }
        for info in &self.chapters {
            let state = self.text_state(&info.path)?;
            for (block, read) in state
                .chapter
                .edited_blocks(&state.texts)?
                .iter()
                .enumerate()
            {
                if matches!(read.kind, BlockKind::Picture | BlockKind::Rule) {
                    continue;
                }
                found.extend(matches_in(&read.text, query, options).into_iter().map(
                    |(from, to)| Match {
                        found: read.text.get(from..to).map(str::to_owned),
                        chapter: info.id.clone(),
                        block,
                        from,
                        to,
                    },
                ));
            }
        }
        Ok(found)
    }

    /// Puts `with` in place of every one of `matches`, as one step; nothing
    /// changes where one of them cannot be replaced.
    pub fn replace(&mut self, matches: &[Match], with: &str) -> Result<Changed, EpubError> {
        let mut by_chapter: BTreeMap<&str, Spans> = BTreeMap::new();
        for found in matches {
            by_chapter
                .entry(&found.chapter)
                .or_default()
                .entry(found.block)
                .or_default()
                .push((found.from, found.to, found.found.as_deref()));
        }
        let mut entries = Entries::new();
        let mut changed = Changed::default();
        for (id, blocks) in by_chapter {
            let path = self.info(id)?.path.clone();
            let mut state = self.text_state(&path)?;
            for (block, mut spans) in blocks {
                let mut text = text_of(&state.chapter, &state.texts, block)
                    .ok_or(EpubError::NoBlock(block))?;
                // From the end, so that the earlier places stay where they are.
                spans.sort_unstable_by(|a, b| b.cmp(a));
                let mut until = text.len();
                for (from, to, found) in spans {
                    let here = text.get(from..to).filter(|_| to <= until);
                    // The block may have changed since the words were found.
                    let stale = found.is_some_and(|words| here != Some(words));
                    if here.is_none() || stale {
                        return Err(EpubError::BadValue(format!("the place {from}..{to}")));
                    }
                    text.replace_range(from..to, with);
                    until = from;
                }
                if state.chapter.base_text(block).as_deref() == Some(text.as_str()) {
                    state.texts.remove(&block);
                } else {
                    state.texts.insert(block, text);
                }
            }
            state.bytes = match state.texts.is_empty() {
                true => state.original.clone(),
                false => Arc::new(state.chapter.write(&state.texts)?),
            };
            changed.chapters.push(id.to_owned());
            entries.push((path, Some(State::Text(Box::new(state)))));
        }
        if entries.is_empty() {
            return Ok(changed);
        }
        self.commit(entries, changed, None)
    }
}

/// Where `query` stands in `text`, as byte ranges that do not overlap.
fn matches_in(text: &str, query: &str, options: FindOptions) -> Vec<(usize, usize)> {
    let fold = |c: char| -> Vec<char> {
        match options.match_case {
            true => vec![c],
            false => c.to_lowercase().collect(),
        }
    };
    let wanted: Vec<char> = query.chars().flat_map(fold).collect();
    let word = |c: Option<char>| c.is_some_and(|c| c.is_alphanumeric() || c == '_');
    let mut found = Vec::new();
    let mut from = 0;
    while from < text.len() {
        let mut at = from;
        let mut seen = 0;
        for c in text[from..].chars() {
            if seen >= wanted.len() {
                break;
            }
            let folded = fold(c);
            if !wanted[seen..].starts_with(&folded) {
                break;
            }
            seen += folded.len();
            at += c.len_utf8();
        }
        let whole = !options.whole_word
            || (!word(text[..from].chars().next_back()) && !word(text[at..].chars().next()));
        if seen == wanted.len() && whole {
            found.push((from, at));
            from = at;
        } else {
            from += text[from..].chars().next().map_or(1, char::len_utf8);
        }
    }
    found
}
