// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Comments as the older comment lists of PresentationML and their authors
//! (ECMA-376 Part 1, 19.4).

use std::collections::BTreeSet;

use crate::comments::Comment;
use crate::write::shapes::{Aim, Relations};
use crate::write::xml::{escape, NAMESPACES, PROLOG};
use crate::write::{Builder, Made, KINDS, MAIN_PART};

const AUTHORS_PART: &str = "/ppt/commentAuthors.xml";

/// An author of the deck's comments, as the list of authors takes it.
pub(super) struct Author {
    name: String,
    initials: String,
    colour: u32,
    /// The numbers the author's comments have taken.
    taken: BTreeSet<u32>,
    /// The greatest number the file says the author has used.
    seed: u32,
}

impl Author {
    /// The comment's number: its own where no comment of the author's has
    /// it, else the next.
    fn number(&mut self, wanted: i32) -> u32 {
        let number = u32::try_from(wanted)
            .ok()
            .filter(|n| *n > 0 && !self.taken.contains(n))
            .unwrap_or_else(|| self.taken.last().copied().unwrap_or(0).saturating_add(1));
        self.taken.insert(number);
        number
    }

    fn last(&self) -> u32 {
        self.taken.last().copied().unwrap_or(0).max(self.seed)
    }
}

impl<'a, 'b: 'a> Builder<'a, 'b> {
    /// The place of the comment's author among the deck's, added where new.
    fn comment_author(&mut self, comment: &Comment) -> usize {
        if let Some(found) = self.authors.iter().position(|a| a.name == comment.author) {
            return found;
        }
        let held = self
            .source
            .document
            .comment_authors
            .get(&comment.author)
            .copied();
        let next = u32::try_from(self.authors.len()).unwrap_or(u32::MAX);
        self.authors.push(Author {
            name: comment.author.clone(),
            initials: comment.initials.clone(),
            colour: held
                .and_then(|h| u32::try_from(h.colour).ok())
                .unwrap_or(next),
            taken: BTreeSet::new(),
            seed: held.and_then(|h| u32::try_from(h.seed).ok()).unwrap_or(0),
        });
        self.authors.len() - 1
    }

    /// Writes the comment list of the slide at place `n`, related from it.
    pub(super) fn comments(&mut self, n: usize, comments: &[Comment], relations: &mut Relations) {
        if comments.is_empty() {
            return;
        }
        let mut list = String::new();
        for comment in comments {
            let author = self.comment_author(comment);
            let number = self.authors[author].number(comment.index);
            let created = comment
                .created
                .as_ref()
                .map_or_else(String::new, |at| format!(" dt=\"{at}\""));
            // A place in an older comment is in eighths of a point, which
            // are master units.
            list += &format!(
                "<p:cm authorId=\"{author}\"{created} idx=\"{number}\"><p:pos x=\"{}\" y=\"{}\"/><p:text>{}</p:text></p:cm>",
                comment.anchor.0,
                comment.anchor.1,
                escape(&comment.text)
            );
        }
        let name = format!("/ppt/comments/comment{}.xml", n + 1);
        self.parts.push(Made {
            name: name.clone(),
            content_type: format!("{KINDS}.comments+xml"),
            text: format!("{PROLOG}<p:cmLst {NAMESPACES}>{list}</p:cmLst>"),
            relations: Vec::new(),
        });
        relations.add("comments", &name);
    }

    /// Writes the list of authors, related from the presentation, where any
    /// comment was written.
    pub(super) fn comment_authors(&mut self) {
        if self.authors.is_empty() {
            return;
        }
        let list: String = self
            .authors
            .iter()
            .enumerate()
            .map(|(id, a)| {
                format!(
                    "<p:cmAuthor id=\"{id}\" name=\"{}\" initials=\"{}\" lastIdx=\"{}\" clrIdx=\"{}\"/>",
                    escape(&a.name),
                    escape(&a.initials),
                    a.last(),
                    a.colour
                )
            })
            .collect();
        self.parts.push(Made {
            name: AUTHORS_PART.to_owned(),
            content_type: format!("{KINDS}.commentAuthors+xml"),
            text: format!("{PROLOG}<p:cmAuthorLst {NAMESPACES}>{list}</p:cmAuthorLst>"),
            relations: Vec::new(),
        });
        if let Some(presentation) = self.parts.iter_mut().find(|p| p.name == MAIN_PART) {
            presentation
                .relations
                .push(("commentAuthors", Aim::Part(AUTHORS_PART.to_owned())));
        }
    }
}
