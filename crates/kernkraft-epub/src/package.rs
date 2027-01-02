// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! The package document (EPUB 3.3 section 5): the book's metadata, what it
//! holds and the order its chapters are read in. It is changed by replacing
//! characters in its source, so what Kern does not read stays as written.

use crate::charset::{self, Decoded};
use crate::container::{folder, resolve};
use crate::markup::{self, escape, Change, Dialect, Id, Markup};
use crate::EpubError;

pub(crate) const XHTML_TYPE: &str = "application/xhtml+xml";
pub(crate) const NCX_TYPE: &str = "application/x-dtbncx+xml";
pub(crate) const DC: &str = "http://purl.org/dc/elements/1.1/";

pub(crate) struct Item {
    pub node: Id,
    pub id: String,
    /// The entry the item names; `None` for one outside the container.
    pub path: Option<String>,
    pub media_type: String,
    pub properties: Vec<String>,
}

pub(crate) struct ItemRef {
    pub node: Id,
    pub idref: String,
    pub linear: bool,
}

pub(crate) struct Package {
    pub path: String,
    pub markup: Markup,
    decoded: Decoded,
    pub metadata: Id,
    pub manifest: Id,
    pub spine: Id,
    pub items: Vec<Item>,
    pub spine_items: Vec<ItemRef>,
    pub title: String,
    pub authors: Vec<String>,
    pub language: String,
    pub pages_right_to_left: Option<bool>,
}

/// The characters of an element as a reader sees them: white space collapsed.
fn plain(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

impl Package {
    pub fn read(bytes: &[u8], path: &str, depth: usize) -> Result<Package, EpubError> {
        let mut decoded = charset::decode_keeping(bytes);
        let source = std::mem::take(&mut decoded.text);
        let markup = Markup::parse(source, Dialect::Xml, depth, path)?;
        let missing = |what: &str| EpubError::Malformed {
            entry: path.to_owned(),
            why: format!("it has no {what}"),
        };
        let metadata = markup
            .first("metadata")
            .ok_or_else(|| missing("metadata"))?;
        let manifest = markup
            .first("manifest")
            .ok_or_else(|| missing("manifest"))?;
        let spine = markup.first("spine").ok_or_else(|| missing("spine"))?;
        let base = folder(path);
        let items = markup
            .children_named(manifest, "item")
            .filter_map(|node| {
                let id = markup.attr(node, "id")?.to_owned();
                let href = markup.attr(node, "href")?;
                Some(Item {
                    node,
                    id,
                    path: (!href.contains(':')).then(|| resolve(base, href)),
                    media_type: markup
                        .attr(node, "media-type")
                        .unwrap_or_default()
                        .to_owned(),
                    properties: markup
                        .attr(node, "properties")
                        .unwrap_or_default()
                        .split_whitespace()
                        .map(str::to_owned)
                        .collect(),
                })
            })
            .collect();
        let spine_items = markup
            .children_named(spine, "itemref")
            .filter_map(|node| {
                Some(ItemRef {
                    node,
                    idref: markup.attr(node, "idref")?.to_owned(),
                    linear: markup.attr(node, "linear") != Some("no"),
                })
            })
            .collect();
        let values = |name: &str| -> Vec<String> {
            markup
                .children_named(metadata, name)
                .map(|e| plain(&markup.text(e)))
                .filter(|v| !v.is_empty())
                .collect()
        };
        let pages_right_to_left = match markup.attr(spine, "page-progression-direction") {
            Some("rtl") => Some(true),
            Some("ltr") => Some(false),
            _ => None,
        };
        let title = values("title").into_iter().next().unwrap_or_default();
        let language = values("language").into_iter().next().unwrap_or_default();
        let authors: Vec<String> = values("creator")
            .iter()
            .map(|a| charset::shown(a))
            .collect();
        Ok(Package {
            path: path.to_owned(),
            markup,
            decoded,
            metadata,
            manifest,
            spine,
            items,
            spine_items,
            title: charset::shown(&title),
            authors,
            language,
            pages_right_to_left,
        })
    }

    pub fn item(&self, id: &str) -> Option<&Item> {
        self.items.iter().find(|i| i.id == id)
    }

    /// The navigation document (EPUB 3).
    pub fn nav(&self) -> Option<&Item> {
        self.items
            .iter()
            .find(|i| i.properties.iter().any(|p| p == "nav"))
    }

    /// The NCX (EPUB 2): the one the spine names, else the first.
    pub fn ncx(&self) -> Option<&Item> {
        self.markup
            .attr(self.spine, "toc")
            .and_then(|id| self.item(id))
            .filter(|i| i.media_type == NCX_TYPE)
            .or_else(|| self.items.iter().find(|i| i.media_type == NCX_TYPE))
    }

    /// Whether it is a package document of EPUB 3, which records when it was
    /// last changed.
    pub fn is_version_3(&self) -> bool {
        self.markup
            .first("package")
            .and_then(|p| self.markup.attr(p, "version"))
            .is_some_and(|v| v.starts_with('3'))
    }

    /// The document with `changes` made.
    pub fn write(&self, changes: Vec<Change>) -> Result<Vec<u8>, EpubError> {
        markup::splice(&self.markup.source, changes)
            .and_then(|source| self.decoded.encode(&source))
            .ok_or_else(|| EpubError::NoPlace {
                entry: self.path.clone(),
            })
    }

    /// A Dublin Core element with this value, written as the others are.
    fn dublin(&self, local: &str, value: &str) -> String {
        let written = self
            .markup
            .node(self.metadata)
            .children
            .iter()
            .copied()
            .find(|&c| {
                matches!(
                    self.markup.name(c).as_str(),
                    "title" | "identifier" | "language"
                )
            });
        let value = escape(value);
        match written.map(|c| self.markup.prefix(c)) {
            Some(prefix) => format!("<{prefix}{local}>{value}</{prefix}{local}>"),
            None => format!("<dc:{local} xmlns:dc=\"{DC}\">{value}</dc:{local}>"),
        }
    }

    /// Changes that make the first `title` or `language` element hold `value`.
    pub fn set_dublin(&self, local: &str, value: &str) -> Change {
        match self.markup.children_named(self.metadata, local).next() {
            Some(element) => self.markup.set_text(element, value),
            None => self
                .markup
                .append(self.metadata, &self.dublin(local, value)),
        }
    }

    /// Changes that put `authors` in place of the creators, with what
    /// refines a removed one.
    pub fn set_authors(&self, authors: &[String]) -> Vec<Change> {
        let markup = &self.markup;
        let old: Vec<Id> = markup.children_named(self.metadata, "creator").collect();
        let ids: Vec<String> = old
            .iter()
            .filter_map(|&c| markup.attr(c, "id").map(|id| format!("#{id}")))
            .collect();
        let refining = markup.children_named(self.metadata, "meta").filter(|&m| {
            markup
                .attr(m, "refines")
                .is_some_and(|r| ids.iter().any(|id| id == r))
        });
        let written: Vec<String> = authors.iter().map(|a| self.dublin("creator", a)).collect();
        let mut changes = Vec::new();
        match old.first() {
            Some(&first) if !written.is_empty() => changes.push(Change {
                span: markup.node(first).span.clone(),
                text: written.join(&markup.indent(first)),
            }),
            Some(&first) => changes.push(Change {
                span: markup.line_span(first),
                text: String::new(),
            }),
            None => {
                for author in &written {
                    changes.push(markup.append(self.metadata, author));
                }
            }
        }
        for element in old.iter().copied().skip(1).chain(refining) {
            changes.push(Change {
                span: markup.line_span(element),
                text: String::new(),
            });
        }
        changes
    }

    /// The change that records `when` as the time of the last change
    /// (EPUB 3.3 section 5.5.5).
    pub fn set_modified(&self, when: &str) -> Change {
        let markup = &self.markup;
        let held = markup.children_named(self.metadata, "meta").find(|&m| {
            markup.attr(m, "property") == Some("dcterms:modified")
                && markup.attr(m, "refines").is_none()
        });
        match held {
            Some(element) => markup.set_text(element, when),
            None => {
                let prefix = markup.prefix(self.metadata);
                markup.append(
                    self.metadata,
                    &format!("<{prefix}meta property=\"dcterms:modified\">{when}</{prefix}meta>"),
                )
            }
        }
    }
}
