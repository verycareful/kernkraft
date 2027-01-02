// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! The tables of contents: the `toc` nav of an EPUB 3 navigation document
//! (EPUB 3.3 section 7) and EPUB 2's NCX. Both are kept in step when
//! chapters are added, renamed, moved and deleted.

use percent_encoding::percent_decode_str;
use std::collections::HashMap;
use std::ops::Range;

use crate::charset::{self, Decoded};
use crate::container::{folder, relative, resolve};
use crate::markup::{self, escape, Change, Dialect, Id, Markup};
use crate::EpubError;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum TocKind {
    Nav,
    Ncx,
}

pub(crate) struct Toc {
    pub path: String,
    pub kind: TocKind,
    markup: Markup,
    decoded: Decoded,
    depth: usize,
}

/// An entry of a table of contents or another list of places.
#[derive(Debug, Clone)]
pub(crate) struct Point {
    pub node: Id,
    /// The entry it leads to.
    pub target: Option<String>,
    /// The place within the target, as the link's fragment names it.
    pub anchor: Option<String>,
    pub label: String,
}

fn dialect(kind: TocKind) -> Dialect {
    match kind {
        TocKind::Nav => Dialect::Html,
        TocKind::Ncx => Dialect::Xml,
    }
}

fn plain(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

impl Toc {
    pub fn read(bytes: &[u8], path: &str, kind: TocKind, depth: usize) -> Result<Toc, EpubError> {
        let mut decoded = charset::decode_keeping(bytes);
        let source = std::mem::take(&mut decoded.text);
        let markup = Markup::parse(source, dialect(kind), depth, path)?;
        Ok(Toc {
            path: path.to_owned(),
            kind,
            markup,
            decoded,
            depth,
        })
    }

    /// The list the chapters are in: the `toc` nav, or the `navMap`.
    fn contents(&self) -> Option<Id> {
        let markup = &self.markup;
        match self.kind {
            TocKind::Ncx => markup.first("navmap"),
            TocKind::Nav => {
                let navs: Vec<Id> = markup
                    .elements()
                    .filter(|&e| markup.name(e) == "nav")
                    .collect();
                navs.iter()
                    .copied()
                    .find(|&n| {
                        markup
                            .attr_local(n, "type")
                            .is_some_and(|t| t.split_whitespace().any(|t| t == "toc"))
                    })
                    .or(navs.first().copied())
            }
        }
    }

    /// The element an entry is.
    fn is_point(&self, id: Id) -> bool {
        match self.kind {
            TocKind::Nav => self.markup.name(id) == "li",
            TocKind::Ncx => matches!(
                self.markup.name(id).as_str(),
                "navpoint" | "pagetarget" | "navtarget"
            ),
        }
    }

    fn point(&self, node: Id) -> Point {
        let markup = &self.markup;
        let base = folder(&self.path);
        let (link, label) = match self.kind {
            TocKind::Nav => {
                let link = markup.children_named(node, "a").next();
                (
                    link.and_then(|a| markup.attr(a, "href")),
                    // A heading that leads nowhere is a `span`.
                    link.or_else(|| markup.children_named(node, "span").next())
                        .map(|a| plain(&markup.text(a))),
                )
            }
            TocKind::Ncx => (
                markup
                    .children_named(node, "content")
                    .next()
                    .and_then(|c| markup.attr(c, "src")),
                markup
                    .children_named(node, "navlabel")
                    .next()
                    .map(|l| plain(&markup.text(l))),
            ),
        };
        let link = link.filter(|href| !href.contains(':') && !href.starts_with('#'));
        Point {
            node,
            anchor: link
                .and_then(|href| href.split_once('#'))
                .map(|(_, fragment)| {
                    percent_decode_str(fragment)
                        .decode_utf8_lossy()
                        .into_owned()
                })
                .filter(|fragment| !fragment.is_empty()),
            target: link.map(|href| resolve(base, href)),
            label: charset::shown(&label.unwrap_or_default()),
        }
    }

    /// The entries under `under`, in the order of the source.
    fn points_under(&self, under: Id) -> Vec<Point> {
        self.markup
            .elements()
            .filter(|&e| self.is_point(e) && self.markup.ancestors(e).skip(1).any(|a| a == under))
            .map(|e| self.point(e))
            .collect()
    }

    /// The entries of the table of contents.
    pub fn points(&self) -> Vec<Point> {
        self.contents()
            .map(|c| self.points_under(c))
            .unwrap_or_default()
    }

    /// How many entries an entry lies inside.
    pub(crate) fn level(&self, node: Id) -> usize {
        self.markup
            .ancestors(node)
            .skip(1)
            .filter(|&a| self.is_point(a))
            .count()
    }

    /// Every entry of every list, the page list and landmarks too.
    fn all_points(&self) -> Vec<Point> {
        let markup = &self.markup;
        let lists: Vec<Id> = markup
            .elements()
            .filter(|&e| match self.kind {
                TocKind::Nav => markup.name(e) == "nav",
                TocKind::Ncx => {
                    matches!(markup.name(e).as_str(), "navmap" | "pagelist" | "navlist")
                }
            })
            .collect();
        lists.iter().flat_map(|&l| self.points_under(l)).collect()
    }

    fn reparse(&self, changes: Vec<Change>) -> Result<Toc, EpubError> {
        let no_place = || EpubError::NoPlace {
            entry: self.path.clone(),
        };
        let source = markup::splice(&self.markup.source, changes).ok_or_else(no_place)?;
        let markup = Markup::parse(source, dialect(self.kind), self.depth, &self.path)?;
        Ok(Toc {
            path: self.path.clone(),
            kind: self.kind,
            markup,
            decoded: Decoded {
                bom: self.decoded.bom,
                charset: self.decoded.charset,
                kept: self.decoded.kept,
                text: String::new(),
            },
            depth: self.depth,
        })
    }

    /// The document as bytes, its play order renumbered.
    pub fn bytes(&self) -> Result<Vec<u8>, EpubError> {
        let renumbered = self.reparse(self.play_order())?;
        self.decoded
            .encode(&renumbered.markup.source)
            .ok_or_else(|| EpubError::NoPlace {
                entry: self.path.clone(),
            })
    }

    /// Changes that number the NCX's entries in order; entries that lead to
    /// the same place share a number (the DAISY NCX, `playOrder`).
    fn play_order(&self) -> Vec<Change> {
        if self.kind != TocKind::Ncx {
            return Vec::new();
        }
        let markup = &self.markup;
        let mut places: Vec<String> = Vec::new();
        let mut changes = Vec::new();
        for element in markup.elements() {
            let Some(written) = markup.attr(element, "playOrder") else {
                continue;
            };
            let src = markup
                .children_named(element, "content")
                .next()
                .and_then(|c| markup.attr(c, "src"))
                .unwrap_or_default()
                .to_owned();
            let number = match places.iter().position(|p| *p == src) {
                Some(at) => at + 1,
                None => {
                    places.push(src);
                    places.len()
                }
            };
            if written != number.to_string() {
                changes.push(markup.set_attr(element, "playOrder", &number.to_string()));
            }
        }
        changes
    }

    /// The first entry that leads to `entry`.
    fn first_to(&self, entry: &str) -> Option<Point> {
        self.points()
            .into_iter()
            .find(|p| p.target.as_deref() == Some(entry))
    }

    /// Changes the label of the first entry that leads to `entry`; `None`
    /// where none does.
    pub fn rename(&self, entry: &str, title: &str) -> Result<Option<Toc>, EpubError> {
        let Some(point) = self.first_to(entry) else {
            return Ok(None);
        };
        let markup = &self.markup;
        let label = match self.kind {
            TocKind::Nav => markup.children_named(point.node, "a").next(),
            TocKind::Ncx => markup
                .children_named(point.node, "navlabel")
                .next()
                .and_then(|l| markup.children_named(l, "text").next()),
        };
        match label {
            Some(label) => Ok(Some(self.reparse(vec![markup.set_text(label, title)])?)),
            None => Ok(None),
        }
    }

    /// The NCX with the book's title in its `docTitle`; `None` where it has
    /// none or it is that already.
    pub fn retitle(&self, title: &str) -> Result<Option<Toc>, EpubError> {
        let markup = &self.markup;
        let text = markup
            .first("doctitle")
            .and_then(|d| markup.children_named(d, "text").next());
        match text.filter(|&t| markup.text(t) != title) {
            Some(text) => Ok(Some(self.reparse(vec![markup.set_text(text, title)])?)),
            None => Ok(None),
        }
    }

    /// A new entry that leads to `entry`, as written source.
    pub fn new_point(&self, entry: &str, title: &str) -> String {
        let href = escape(&relative(folder(&self.path), entry));
        let title = escape(title);
        let sample = self.points().first().map(|p| self.markup.prefix(p.node));
        let prefix = sample.unwrap_or_else(|| {
            self.contents()
                .map(|c| self.markup.prefix(c))
                .unwrap_or_default()
        });
        match self.kind {
            TocKind::Nav => {
                format!("<{prefix}li><{prefix}a href=\"{href}\">{title}</{prefix}a></{prefix}li>")
            }
            TocKind::Ncx => {
                let taken: Vec<&str> = self
                    .markup
                    .elements()
                    .filter_map(|e| self.markup.attr(e, "id"))
                    .collect();
                let id = (1..)
                    .map(|n| format!("navpoint-{n}"))
                    .find(|id| !taken.contains(&id.as_str()))
                    .unwrap_or_default();
                format!(
                    "<{prefix}navPoint id=\"{id}\" playOrder=\"0\"><{prefix}navLabel><{prefix}text>{title}\
                     </{prefix}text></{prefix}navLabel><{prefix}content src=\"{href}\"/></{prefix}navPoint>"
                )
            }
        }
    }

    /// Puts written entries before the first entry that leads to `before`,
    /// or at the end.
    pub fn insert(&self, points: &str, before: Option<&str>) -> Result<Toc, EpubError> {
        let markup = &self.markup;
        if let Some(point) = before.and_then(|b| self.first_to(b)) {
            return self.reparse(vec![markup.before(point.node, points)]);
        }
        let list = self.contents().and_then(|c| match self.kind {
            TocKind::Nav => markup.children_named(c, "ol").next(),
            TocKind::Ncx => Some(c),
        });
        let list = list.ok_or_else(|| EpubError::Malformed {
            entry: self.path.clone(),
            why: "it has no list of contents".to_owned(),
        })?;
        self.reparse(vec![markup.append(list, points)])
    }

    /// Takes out every entry that leads to `entry`, leaving entries under
    /// them that lead elsewhere in their place. Gives the toc without them
    /// and, from the table of contents, the entries taken, as written.
    pub fn remove(&self, entry: &str, everywhere: bool) -> Result<(Toc, String), EpubError> {
        let mut toc = self.reparse(Vec::new())?;
        let mut taken = String::new();
        loop {
            let points = if everywhere {
                toc.all_points()
            } else {
                toc.points()
            };
            // Every entry that does not lie in one already taken goes at
            // once: one parse for each would take the square of their number.
            let mut found: Vec<Id> = points
                .iter()
                .filter(|p| p.target.as_deref() == Some(entry))
                .map(|p| p.node)
                .collect();
            found.sort_by_key(|&node| toc.markup.node(node).span.start);
            let mut end = 0;
            let mut from_list: HashMap<Id, usize> = HashMap::new();
            let mut changes = Vec::new();
            for node in found {
                let span = toc.markup.node(node).span.clone();
                if span.start < end {
                    continue;
                }
                if let Some(list) = toc
                    .markup
                    .node(node)
                    .parent
                    .filter(|_| toc.kind == TocKind::Nav)
                {
                    let held = toc.markup.children_named(list, "li").count();
                    let gone = from_list.entry(list).or_default();
                    // The last entry of a list goes alone, which takes the
                    // list with it.
                    if *gone > 0 && *gone + 1 >= held {
                        continue;
                    }
                    *gone += 1;
                }
                end = span.end;
                let (own, change) = toc.detach(node, entry);
                taken.push_str(&own);
                changes.push(change);
            }
            if changes.is_empty() {
                return Ok((toc, taken));
            }
            toc = toc.reparse(changes)?;
        }
    }

    /// An entry with the entries under it that lead to `entry` too, and the
    /// change that takes it out, leaving the others in its place.
    fn detach(&self, node: Id, entry: &str) -> (String, Change) {
        let markup = &self.markup;
        let inside = self.points_under(node);
        let span = markup.node(node).span.clone();
        if inside.iter().all(|p| p.target.as_deref() == Some(entry)) {
            return (markup.source[span].to_owned(), self.removal(node));
        }
        let mut kept = Vec::new();
        let own = self.split(node, entry, &mut kept);
        (
            own,
            Change {
                span,
                text: kept.join(&markup.indent(node)),
            },
        )
    }

    /// `node` as written, without the entries under it that lead elsewhere
    /// than `entry`, which are added to `others` in the order of the source.
    fn split<'a>(&'a self, node: Id, entry: &str, others: &mut Vec<&'a str>) -> String {
        let markup = &self.markup;
        let span = markup.node(node).span.clone();
        let source = &markup.source[span.clone()];
        let within = |s: Range<usize>| s.start - span.start..s.end - span.start;
        let mine = |c: Id| self.point(c).target.as_deref() == Some(entry);
        let lists: Vec<Id> = match self.kind {
            TocKind::Nav => markup.children_named(node, "ol").collect(),
            TocKind::Ncx => vec![node],
        };
        let mut changes = Vec::new();
        for list in lists {
            let name = match self.kind {
                TocKind::Nav => "li",
                TocKind::Ncx => "navpoint",
            };
            let items: Vec<Id> = markup.children_named(list, name).collect();
            // A list with nothing to keep goes whole.
            let whole = self.kind == TocKind::Nav && !items.iter().any(|&c| mine(c));
            if whole {
                changes.push(Change {
                    span: within(markup.line_span(list)),
                    text: String::new(),
                });
            }
            for c in items {
                if !whole && mine(c) {
                    changes.push(Change {
                        span: within(markup.node(c).span.clone()),
                        text: self.split(c, entry, others),
                    });
                    continue;
                }
                others.push(&markup.source[markup.node(c).span.clone()]);
                if !whole {
                    changes.push(Change {
                        span: within(markup.line_span(c)),
                        text: String::new(),
                    });
                }
            }
        }
        markup::splice(source, changes).unwrap_or_else(|| source.to_owned())
    }

    /// The change that takes an entry out, with the list it was alone in and
    /// the heading that list was under.
    fn removal(&self, node: Id) -> Change {
        let markup = &self.markup;
        let mut gone = node;
        if self.kind == TocKind::Nav {
            while let Some(list) = markup.node(gone).parent.filter(|&p| markup.name(p) == "ol") {
                let alone = markup.children_named(list, "li").count() == 1;
                let Some(holder) = markup.node(list).parent.filter(|&p| markup.name(p) == "li")
                else {
                    break;
                };
                if !alone {
                    break;
                }
                // A list under a link goes; a heading goes with its list.
                if markup.children_named(holder, "a").next().is_some() {
                    gone = list;
                    break;
                }
                gone = holder;
            }
        }
        Change {
            span: markup.line_span(gone),
            text: String::new(),
        }
    }
}
