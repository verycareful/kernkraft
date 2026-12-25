// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Comments on slides, of both kinds: the newer threads (MS-PPTX, the 2018/8
//! schema: authors, comment lists, replies and their state) and the older
//! comments (ECMA-376 Part 1, 19.4), whose replies are named by
//! `threadingInfo` (MS-PPTX, 2012). A deck keeps the kind it has.

use std::collections::BTreeMap;

use kernkraft_opc::{Name, NodeId, PartName, Relationship, Target, XmlDoc};

use crate::deck::{Part, SlideId};
use crate::xml;
use crate::{Deck, PptxError};

use super::slides::{before, escape, graft};
use super::{guid, relate, Changed, Drafts, EditSession, RELATIONSHIPS};

const NEWER: &str = "http://schemas.microsoft.com/office/powerpoint/2018/8/main";
const THREADS: &str = "http://schemas.microsoft.com/office/powerpoint/2012/main";
const SECOND: &str = "http://schemas.microsoft.com/office/powerpoint/2010/main";
const COMMANDS: &str = "http://schemas.microsoft.com/office/powerpoint/2013/main/command";
/// The relationships of the newer comments (MS-PPTX 2.1).
const NEWER_COMMENTS: &str = "http://schemas.microsoft.com/office/2018/10/relationships/comments";
const NEWER_AUTHORS: &str = "http://schemas.microsoft.com/office/2018/10/relationships/authors";
const NEWER_LIST_TYPE: &str = "application/vnd.ms-powerpoint.comments+xml";
const NEWER_AUTHORS_TYPE: &str = "application/vnd.ms-powerpoint.authors+xml";
const OLDER_LIST_TYPE: &str =
    "application/vnd.openxmlformats-officedocument.presentationml.comments+xml";
const OLDER_AUTHORS_TYPE: &str =
    "application/vnd.openxmlformats-officedocument.presentationml.commentAuthors+xml";
/// The extensions that hold a slide's comment list, its creation id, and the
/// thread of an older comment (MS-PPTX 2.2).
const COMMENT_URI: &str = "{6950BFC3-D8DA-4A85-94F7-54DA5524770B}";
const CREATION_URI: &str = "{BB962C8B-B14F-4D97-AF65-F5344CB8AC3E}";
const THREAD_URI: &str = "{C676402C-5697-4E1C-873F-D02D1690AC5C}";
/// EMU in a point, and the eighths of a point older places are written in
/// (MS-OI29500, 19.4.5).
const EMU: f64 = xml::EMU_PER_POINT;
const EIGHTHS: f64 = 8.0;

/// Which kind of comments a deck uses.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub enum ThreadKind {
    /// Threads that are answered and resolved.
    Modern,
    /// Comments with replies, but no state.
    Classic,
}

#[derive(Debug, Clone, PartialEq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Reply {
    /// Names the reply in an operation.
    pub id: String,
    pub author: String,
    pub initials: String,
    /// As the file writes it (`xsd:dateTime`).
    pub created: String,
    /// A line for each paragraph.
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Comment {
    /// Names the comment in an operation.
    pub id: String,
    pub author: String,
    pub initials: String,
    pub created: String,
    pub text: String,
    /// Older comments are never resolved.
    pub resolved: bool,
    /// Where the comment is marked, in slide points.
    pub position: Option<(f64, f64)>,
    pub replies: Vec<Reply>,
}

#[derive(Debug, Clone, serde::Deserialize)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum CommentOp {
    /// A new comment of the deck's kind, by `author`.
    Add {
        author: String,
        #[serde(default)]
        initials: Option<String>,
        text: String,
        #[serde(default)]
        at: Option<(f64, f64)>,
    },
    /// An answer to `comment`, of the same kind.
    Reply {
        comment: String,
        author: String,
        #[serde(default)]
        initials: Option<String>,
        text: String,
    },
    /// Rewrites a comment or a reply.
    Edit { comment: String, text: String },
    /// Takes away a reply, or a comment and its replies.
    Delete { comment: String },
    /// Marks a newer thread done, or not.
    Resolve { comment: String, resolved: bool },
}

impl CommentOp {
    pub(super) fn name(&self) -> &'static str {
        match self {
            CommentOp::Add { .. } => "comment",
            CommentOp::Reply { .. } => "reply",
            CommentOp::Edit { .. } => "editComment",
            CommentOp::Delete { .. } => "deleteComment",
            CommentOp::Resolve { .. } => "resolveComment",
        }
    }
}

fn newer(relationship: &Relationship) -> bool {
    relationship.kind == NEWER_COMMENTS
}

fn older(relationship: &Relationship) -> bool {
    relationship.kind.ends_with("/relationships/comments") && !newer(relationship)
}

/// Whether a relationship leads to comments of either kind.
pub(super) fn is_comments(kind: &str) -> bool {
    kind == NEWER_COMMENTS || kind.ends_with("/relationships/comments")
}

fn target(relationship: &Relationship) -> Option<&PartName> {
    match &relationship.target {
        Target::Part(part) => Some(part),
        Target::External(_) | Target::Broken(_) => None,
    }
}

fn kids<'a>(doc: &'a XmlDoc, node: NodeId, local: &'a str) -> impl Iterator<Item = NodeId> + 'a {
    doc.children(node)
        .filter(move |&c| xml::local(doc, c) == local)
}

fn kid(doc: &XmlDoc, node: NodeId, local: &str) -> Option<NodeId> {
    doc.children(node).find(|&c| xml::local(doc, c) == local)
}

fn value(doc: &XmlDoc, node: NodeId, name: &str) -> String {
    xml::attr(doc, node, name).unwrap_or_default().to_owned()
}

fn plain(local: &str) -> Name<'_> {
    Name {
        namespace: None,
        prefix: "",
        local,
    }
}

/// The words of a newer comment's text body.
fn words(doc: &XmlDoc, comment: NodeId) -> String {
    let Some(body) = kid(doc, comment, "txBody") else {
        return String::new();
    };
    kids(doc, body, "p")
        .map(|p| crate::shapes::paragraph_text(doc, p))
        .collect::<Vec<_>>()
        .join("\n")
}

/// The text body of a newer comment that says `text`.
fn text_body(text: &str) -> String {
    let paragraphs: String = text
        .split('\n')
        .map(|line| {
            if line.is_empty() {
                "<a:p/>".to_owned()
            } else {
                format!("<a:p><a:r><a:t>{}</a:t></a:r></a:p>", escape(line))
            }
        })
        .collect();
    format!(
        "<p188:txBody xmlns:p188=\"{NEWER}\"><a:bodyPr/><a:lstStyle/>{paragraphs}</p188:txBody>"
    )
}

/// Author names by id, with their initials.
type Authors = BTreeMap<String, (String, String)>;

fn authors_of(doc: &XmlDoc) -> Authors {
    doc.children(doc.root())
        .map(|a| {
            (
                value(doc, a, "id"),
                (value(doc, a, "name"), value(doc, a, "initials")),
            )
        })
        .collect()
}

/// The initials of a name: the first letter of each word.
fn initials_of(name: &str) -> String {
    name.split_whitespace()
        .filter_map(|word| word.chars().next())
        .flat_map(char::to_uppercase)
        .collect()
}

fn newer_reply(doc: &XmlDoc, node: NodeId, authors: &Authors) -> Reply {
    let (author, initials) = authors
        .get(&value(doc, node, "authorId"))
        .cloned()
        .unwrap_or_default();
    Reply {
        id: value(doc, node, "id"),
        author,
        initials,
        created: value(doc, node, "created"),
        text: words(doc, node),
    }
}

fn read_newer(doc: &XmlDoc, authors: &Authors, out: &mut Vec<Comment>) {
    for node in kids(doc, doc.root(), "cm") {
        let reply = newer_reply(doc, node, authors);
        let position = kid(doc, node, "pos")
            .and_then(|p| Some((xml::points(doc, p, "x")?, xml::points(doc, p, "y")?)));
        let replies = kid(doc, node, "replyLst")
            .map(|list| {
                kids(doc, list, "reply")
                    .map(|r| newer_reply(doc, r, authors))
                    .collect()
            })
            .unwrap_or_default();
        out.push(Comment {
            id: reply.id,
            author: reply.author,
            initials: reply.initials,
            created: reply.created,
            text: reply.text,
            resolved: matches!(xml::attr(doc, node, "status"), Some("resolved" | "closed")),
            position,
            replies,
        });
    }
}

/// An older comment's name: its author's id and its number.
fn older_id(doc: &XmlDoc, node: NodeId) -> String {
    format!(
        "{}:{}",
        value(doc, node, "authorId"),
        value(doc, node, "idx")
    )
}

/// The older comment another answers, where it answers one.
fn parent_of(doc: &XmlDoc, node: NodeId) -> Option<String> {
    let extensions = kid(doc, node, "extLst")?;
    let found = kids(doc, extensions, "ext")
        .filter_map(|e| kid(doc, e, "threadingInfo"))
        .find_map(|t| kid(doc, t, "parentCm"))?;
    Some(older_id(doc, found))
}

fn read_older(doc: &XmlDoc, authors: &Authors, out: &mut Vec<Comment>) {
    let mut replies = Vec::new();
    for node in kids(doc, doc.root(), "cm") {
        let (author, initials) = authors
            .get(&value(doc, node, "authorId"))
            .cloned()
            .unwrap_or_default();
        let reply = Reply {
            id: older_id(doc, node),
            author,
            initials,
            created: value(doc, node, "dt"),
            text: kid(doc, node, "text")
                .map(|t| doc.text(t))
                .unwrap_or_default(),
        };
        match parent_of(doc, node) {
            Some(parent) => replies.push((parent, reply)),
            None => {
                let place = |p: NodeId, name: &str| {
                    xml::number::<i64>(doc, p, name).map(|v| v as f64 / EIGHTHS)
                };
                out.push(Comment {
                    id: reply.id,
                    author: reply.author,
                    initials: reply.initials,
                    created: reply.created,
                    text: reply.text,
                    resolved: false,
                    position: kid(doc, node, "pos")
                        .and_then(|p| Some((place(p, "x")?, place(p, "y")?))),
                    replies: Vec::new(),
                });
            }
        }
    }
    for (parent, reply) in replies {
        match out.iter_mut().find(|c| c.id == parent) {
            Some(comment) => comment.replies.push(reply),
            // A reply whose comment is gone stands on its own.
            None => out.push(Comment {
                id: reply.id,
                author: reply.author,
                initials: reply.initials,
                created: reply.created,
                text: reply.text,
                resolved: false,
                position: None,
                replies: Vec::new(),
            }),
        }
    }
}

impl Deck {
    /// The part of a kind the presentation relates to.
    fn related(&self, wanted: impl Fn(&Relationship) -> bool) -> Option<PartName> {
        self.presentation
            .part
            .rels
            .iter()
            .find(|r| wanted(r))
            .and_then(target)
            .cloned()
    }

    fn comment_authors(&self, kind: ThreadKind) -> Result<Authors, PptxError> {
        let name = self.related(|r| match kind {
            ThreadKind::Modern => r.kind == NEWER_AUTHORS,
            ThreadKind::Classic => r.kind.ends_with("/commentAuthors"),
        });
        Ok(match name {
            Some(name) => authors_of(&self.part(&name)?.doc),
            None => Authors::new(),
        })
    }

    /// The kind of comment this deck writes: the one it has, the newer where
    /// it has none.
    pub fn comment_kind(&self) -> Result<ThreadKind, PptxError> {
        if self.related(|r| r.kind == NEWER_AUTHORS).is_some() {
            return Ok(ThreadKind::Modern);
        }
        if self
            .related(|r| r.kind.ends_with("/commentAuthors"))
            .is_some()
        {
            return Ok(ThreadKind::Classic);
        }
        Ok(ThreadKind::Modern)
    }

    /// The comments of a slide, with their replies, in the order the file has.
    pub fn comments(&self, slide: SlideId) -> Result<Vec<Comment>, PptxError> {
        let part = self.part(self.slide_part(slide)?)?;
        let mut out = Vec::new();
        for relationship in &part.rels {
            let Some(name) = target(relationship) else {
                continue;
            };
            if newer(relationship) {
                let authors = self.comment_authors(ThreadKind::Modern)?;
                read_newer(&self.part(name)?.doc, &authors, &mut out);
            } else if older(relationship) {
                let authors = self.comment_authors(ThreadKind::Classic)?;
                read_older(&self.part(name)?.doc, &authors, &mut out);
            }
        }
        Ok(out)
    }
}

/// Where a comment or a reply stands in a slide's comment parts.
struct Found {
    part: PartName,
    kind: ThreadKind,
    node: NodeId,
    /// The thread it answers, where it is a reply.
    parent: Option<NodeId>,
}

/// The element of a list that `id` names.
fn find(doc: &XmlDoc, kind: ThreadKind, id: &str) -> Option<(NodeId, Option<NodeId>)> {
    let root = doc.root();
    match kind {
        ThreadKind::Modern => {
            for comment in kids(doc, root, "cm") {
                if value(doc, comment, "id") == id {
                    return Some((comment, None));
                }
                let reply = kid(doc, comment, "replyLst")
                    .and_then(|l| kids(doc, l, "reply").find(|&r| value(doc, r, "id") == id));
                if let Some(reply) = reply {
                    return Some((reply, Some(comment)));
                }
            }
            None
        }
        ThreadKind::Classic => {
            let node = kids(doc, root, "cm").find(|&c| older_id(doc, c) == id)?;
            let parent = parent_of(doc, node)
                .and_then(|p| kids(doc, root, "cm").find(|&c| older_id(doc, c) == p));
            Some((node, parent))
        }
    }
}

/// The `extLst` of `parent`, made at its end where there is none.
fn extensions(doc: &mut XmlDoc, parent: NodeId) -> Result<NodeId, PptxError> {
    if let Some(found) = xml::child(doc, parent, "extLst") {
        return Ok(found);
    }
    let at = doc.children(parent).count();
    Ok(graft(doc, parent, at, "<p:extLst/>")?[0])
}

fn extension(doc: &XmlDoc, parent: NodeId, uri: &str) -> Option<NodeId> {
    let list = xml::child(doc, parent, "extLst")?;
    kids(doc, list, "ext").find(|&e| xml::attr(doc, e, "uri") == Some(uri))
}

/// Takes the extension `uri` from `parent`, and its list where that was all.
fn drop_extension(doc: &mut XmlDoc, parent: NodeId, uri: &str) -> Result<(), PptxError> {
    let Some(found) = extension(doc, parent, uri) else {
        return Ok(());
    };
    doc.remove(found)?;
    if let Some(list) = xml::child(doc, parent, "extLst") {
        if doc.children(list).next().is_none() {
            doc.remove(list)?;
        }
    }
    Ok(())
}

/// Takes a slide's mark of its newer comments away.
pub(super) fn unmark(doc: &mut XmlDoc) -> Result<(), PptxError> {
    let top = doc.root();
    drop_extension(doc, top, COMMENT_URI)
}

impl EditSession {
    /// The time a new comment carries, as `xsd:dateTime`.
    fn moment(&self) -> String {
        let now = self.deck.options.now.unwrap_or_else(|| {
            jiff::ZonedDateTime::now()
                .with_time_zone(jiff::tz::TimeZone::UTC)
                .datetime()
        });
        now.strftime("%Y-%m-%dT%H:%M:%S.%3f").to_string()
    }

    /// Puts a new part in the package, holding `root` and nothing more.
    fn fresh_part(
        &mut self,
        like: &str,
        content_type: &str,
        root: &str,
    ) -> Result<PartName, PptxError> {
        let name = if self.deck.package.part(&PartName::new(like)?).is_err() {
            PartName::new(like)?
        } else {
            self.deck.free_name(like)?
        };
        let strict = xml::is_strict(&self.deck.presentation.part.doc);
        let base = |transitional: &'static str, other: &'static str| {
            if strict {
                other
            } else {
                transitional
            }
        };
        let text = format!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n<{root} xmlns:a=\"{}\" xmlns:r=\"{}\" \
             xmlns:p=\"{}\" xmlns:p188=\"{NEWER}\"></{root}>",
            base(
                "http://schemas.openxmlformats.org/drawingml/2006/main",
                "http://purl.oclc.org/ooxml/drawingml/main"
            ),
            RELATIONSHIPS[usize::from(strict)],
            base(
                "http://schemas.openxmlformats.org/presentationml/2006/main",
                "http://purl.oclc.org/ooxml/presentationml/main"
            ),
        );
        self.deck
            .package
            .set_part(name.clone(), content_type, text.into_bytes())?;
        Ok(name)
    }

    /// The presentation's part of the authors of comments of a kind, made
    /// where there is none.
    fn author_part(
        &mut self,
        drafts: &mut Drafts,
        kind: ThreadKind,
    ) -> Result<PartName, PptxError> {
        let presentation = self.deck.presentation.part.name.clone();
        let draft = self.draft_part(drafts, &presentation)?;
        let strict = xml::is_strict(&draft.doc);
        let older_kind = format!("{}/commentAuthors", RELATIONSHIPS[usize::from(strict)]);
        let wanted = |r: &&Relationship| match kind {
            ThreadKind::Modern => r.kind == NEWER_AUTHORS,
            ThreadKind::Classic => r.kind.ends_with("/commentAuthors"),
        };
        if let Some(found) = draft.rels.iter().find(wanted).and_then(target) {
            return Ok(found.clone());
        }
        let (relationship, name) = match kind {
            ThreadKind::Modern => (
                NEWER_AUTHORS.to_owned(),
                self.fresh_part("/ppt/authors.xml", NEWER_AUTHORS_TYPE, "p188:authorLst")?,
            ),
            ThreadKind::Classic => (
                older_kind,
                self.fresh_part(
                    "/ppt/commentAuthors.xml",
                    OLDER_AUTHORS_TYPE,
                    "p:cmAuthorLst",
                )?,
            ),
        };
        let draft = self.draft_part(drafts, &presentation)?;
        relate(draft, relationship, Target::Part(name.clone()));
        Ok(name)
    }

    /// The id of the author `name`, added where the deck has none so named.
    fn author(
        &mut self,
        drafts: &mut Drafts,
        kind: ThreadKind,
        name: &str,
        initials: Option<&str>,
    ) -> Result<String, PptxError> {
        if name.trim().is_empty() {
            return Err(PptxError::BadValue("an author with no name".to_owned()));
        }
        let part = self.author_part(drafts, kind)?;
        let doc = &mut self.draft_part(drafts, &part)?.doc;
        let root = doc.root();
        let found = doc
            .children(root)
            .find(|&a| xml::attr(doc, a, "name") == Some(name));
        if let Some(found) = found {
            return Ok(value(doc, found, "id"));
        }
        let initials = initials.map_or_else(|| initials_of(name), str::to_owned);
        let (name, initials) = (escape(name), escape(&initials));
        let at = doc.children(root).count();
        let (id, element) = match kind {
            ThreadKind::Modern => {
                let id = guid();
                let element = format!(
                    "<p188:author xmlns:p188=\"{NEWER}\" id=\"{id}\" name=\"{name}\" initials=\"{initials}\" \
                     userId=\"{name}\" providerId=\"None\"/>"
                );
                (id, element)
            }
            ThreadKind::Classic => {
                let number = doc
                    .children(root)
                    .filter_map(|a| xml::number::<u32>(doc, a, "id"))
                    .max()
                    .map_or(0, |n| n.saturating_add(1));
                let colour = doc.children(root).count();
                let element = format!(
                    "<p:cmAuthor id=\"{number}\" name=\"{name}\" initials=\"{initials}\" lastIdx=\"0\" clrIdx=\"{colour}\"/>"
                );
                (number.to_string(), element)
            }
        };
        graft(doc, root, at, &element)?;
        Ok(id)
    }

    /// The next number of an older comment by `author`, counted in the
    /// authors' part.
    fn next_index(&mut self, drafts: &mut Drafts, author: &str) -> Result<u32, PptxError> {
        let part = self.author_part(drafts, ThreadKind::Classic)?;
        let doc = &mut self.draft_part(drafts, &part)?.doc;
        let found = doc
            .children(doc.root())
            .find(|&a| xml::attr(doc, a, "id") == Some(author))
            .ok_or(PptxError::BadPosition)?;
        let index = xml::number::<u32>(doc, found, "lastIdx")
            .unwrap_or(0)
            .saturating_add(1);
        doc.set_attr(found, plain("lastIdx"), &index.to_string())?;
        Ok(index)
    }

    /// The number a slide is known by beside its id, given where it has none.
    fn creation_id(&mut self, drafts: &mut Drafts, slide: SlideId) -> Result<u32, PptxError> {
        let doc = &mut self.drafted(drafts, slide)?.doc;
        let content = xml::child(doc, doc.root(), "cSld").ok_or(PptxError::BadPosition)?;
        let held = extension(doc, content, CREATION_URI)
            .and_then(|e| kid(doc, e, "creationId"))
            .and_then(|c| xml::number(doc, c, "val"));
        if let Some(id) = held {
            return Ok(id);
        }
        let random = guid();
        let id = u32::from_str_radix(random.get(1..9).unwrap_or("1"), 16).unwrap_or(1);
        let list = extensions(doc, content)?;
        let at = doc.children(list).count();
        graft(
            doc,
            list,
            at,
            &format!("<p:ext uri=\"{CREATION_URI}\"><p14:creationId xmlns:p14=\"{SECOND}\" val=\"{id}\"/></p:ext>"),
        )?;
        Ok(id)
    }

    /// The slide's comment list of a kind, made where there is none.
    fn comment_list(
        &mut self,
        drafts: &mut Drafts,
        slide: SlideId,
        kind: ThreadKind,
    ) -> Result<PartName, PptxError> {
        let wanted: fn(&Relationship) -> bool = match kind {
            ThreadKind::Modern => newer,
            ThreadKind::Classic => older,
        };
        let draft = self.drafted(drafts, slide)?;
        if let Some(found) = draft.rels.iter().find(|r| wanted(r)).and_then(target) {
            return Ok(found.clone());
        }
        let strict = xml::is_strict(&draft.doc);
        let (relationship, name) = match kind {
            ThreadKind::Modern => {
                let creation = self.creation_id(drafts, slide)?;
                let like = format!("/ppt/comments/modernComment_{:X}_{creation:X}.xml", slide.0);
                (
                    NEWER_COMMENTS.to_owned(),
                    self.fresh_part(&like, NEWER_LIST_TYPE, "p188:cmLst")?,
                )
            }
            ThreadKind::Classic => (
                format!("{}/comments", RELATIONSHIPS[usize::from(strict)]),
                self.fresh_part("/ppt/comments/comment1.xml", OLDER_LIST_TYPE, "p:cmLst")?,
            ),
        };
        let draft = self.drafted(drafts, slide)?;
        let id = relate(draft, relationship, Target::Part(name.clone()));
        if kind == ThreadKind::Modern {
            let doc = &mut draft.doc;
            let top = doc.root();
            let list = extensions(doc, top)?;
            let at = doc.children(list).count();
            graft(
                doc,
                list,
                at,
                &format!("<p:ext uri=\"{COMMENT_URI}\"><p188:commentRel xmlns:p188=\"{NEWER}\" r:id=\"{id}\"/></p:ext>"),
            )?;
        }
        Ok(name)
    }

    fn find_comment(
        &mut self,
        drafts: &mut Drafts,
        slide: SlideId,
        id: &str,
    ) -> Result<Found, PptxError> {
        let lists: Vec<(PartName, ThreadKind)> = self
            .drafted(drafts, slide)?
            .rels
            .iter()
            .filter_map(|r| {
                let kind = if newer(r) {
                    ThreadKind::Modern
                } else if older(r) {
                    ThreadKind::Classic
                } else {
                    return None;
                };
                Some((target(r)?.clone(), kind))
            })
            .collect();
        for (part, kind) in lists {
            let doc = &self.draft_part(drafts, &part)?.doc;
            if let Some((node, parent)) = find(doc, kind, id) {
                return Ok(Found {
                    part,
                    kind,
                    node,
                    parent,
                });
            }
        }
        Err(PptxError::BadValue(format!("no comment {id}")))
    }

    /// An older comment, answering `parent` where it is a reply.
    fn older_comment(
        &mut self,
        drafts: &mut Drafts,
        list: &PartName,
        author: &str,
        text: &str,
        at: (f64, f64),
        parent: Option<NodeId>,
    ) -> Result<(), PptxError> {
        let index = self.next_index(drafts, author)?;
        let moment = self.moment();
        let doc = &mut self.draft_part(drafts, list)?.doc;
        let root = doc.root();
        let thread = match parent {
            Some(parent) => format!(
                "<p:extLst><p:ext uri=\"{THREAD_URI}\"><p15:threadingInfo xmlns:p15=\"{THREADS}\">\
                 <p15:parentCm authorId=\"{}\" idx=\"{}\"/></p15:threadingInfo></p:ext></p:extLst>",
                escape(&value(doc, parent, "authorId")),
                escape(&value(doc, parent, "idx"))
            ),
            None => String::new(),
        };
        let count = doc.children(root).count();
        graft(
            doc,
            root,
            count,
            &format!(
                "<p:cm authorId=\"{}\" dt=\"{moment}\" idx=\"{index}\"><p:pos x=\"{}\" y=\"{}\"/><p:text>{}</p:text>{thread}</p:cm>",
                escape(author),
                (at.0 * EIGHTHS).round() as i64,
                (at.1 * EIGHTHS).round() as i64,
                escape(text),
            ),
        )?;
        Ok(())
    }

    fn add_comment(
        &mut self,
        drafts: &mut Drafts,
        slide: SlideId,
        author: (&str, Option<&str>),
        text: &str,
        at: Option<(f64, f64)>,
    ) -> Result<(), PptxError> {
        let kind = self.deck.comment_kind()?;
        let author = self.author(drafts, kind, author.0, author.1)?;
        let list = self.comment_list(drafts, slide, kind)?;
        if kind == ThreadKind::Classic {
            let at = at.unwrap_or((0.0, 0.0));
            return self.older_comment(drafts, &list, &author, text, at, None);
        }
        let creation = self.creation_id(drafts, slide)?;
        let moment = self.moment();
        let place = at.map_or_else(String::new, |(x, y)| {
            format!(
                "<p188:pos x=\"{}\" y=\"{}\"/>",
                (x * EMU).round() as i64,
                (y * EMU).round() as i64
            )
        });
        let doc = &mut self.draft_part(drafts, &list)?.doc;
        let root = doc.root();
        let count = doc.children(root).count();
        graft(
            doc,
            root,
            count,
            &format!(
                "<p188:cm xmlns:p188=\"{NEWER}\" id=\"{}\" authorId=\"{}\" created=\"{moment}\">\
                 <pc:sldMkLst xmlns:pc=\"{COMMANDS}\"><pc:docMk/><pc:sldMk cId=\"{creation}\" sldId=\"{}\"/></pc:sldMkLst>\
                 {place}{}</p188:cm>",
                guid(),
                escape(&author),
                slide.0,
                text_body(text),
            ),
        )?;
        Ok(())
    }

    fn reply_comment(
        &mut self,
        drafts: &mut Drafts,
        slide: SlideId,
        to: &str,
        author: (&str, Option<&str>),
        text: &str,
    ) -> Result<(), PptxError> {
        let found = self.find_comment(drafts, slide, to)?;
        let author = self.author(drafts, found.kind, author.0, author.1)?;
        // A reply to a reply answers the same thread.
        let thread = found.parent.unwrap_or(found.node);
        if found.kind == ThreadKind::Classic {
            let at = {
                let doc = &self.draft_part(drafts, &found.part)?.doc;
                let place = kid(doc, thread, "pos");
                let read = |name| {
                    place
                        .and_then(|p| xml::number::<i64>(doc, p, name))
                        .map_or(0.0, |v| v as f64 / EIGHTHS)
                };
                (read("x"), read("y"))
            };
            return self.older_comment(drafts, &found.part, &author, text, at, Some(thread));
        }
        let moment = self.moment();
        let doc = &mut self.draft_part(drafts, &found.part)?.doc;
        let list = match kid(doc, thread, "replyLst") {
            Some(list) => list,
            None => {
                let at = before(doc, thread, &["txBody", "extLst"]);
                graft(
                    doc,
                    thread,
                    at,
                    &format!("<p188:replyLst xmlns:p188=\"{NEWER}\"/>"),
                )?[0]
            }
        };
        let count = doc.children(list).count();
        graft(
            doc,
            list,
            count,
            &format!(
                "<p188:reply xmlns:p188=\"{NEWER}\" id=\"{}\" authorId=\"{}\" created=\"{moment}\">{}</p188:reply>",
                guid(),
                escape(&author),
                text_body(text),
            ),
        )?;
        Ok(())
    }

    fn edit_comment(
        &mut self,
        drafts: &mut Drafts,
        slide: SlideId,
        id: &str,
        text: &str,
    ) -> Result<(), PptxError> {
        let found = self.find_comment(drafts, slide, id)?;
        let doc = &mut self.draft_part(drafts, &found.part)?.doc;
        match found.kind {
            ThreadKind::Classic => {
                let words = kid(doc, found.node, "text").ok_or(PptxError::BadPosition)?;
                doc.set_text(words, text)?;
            }
            ThreadKind::Modern => {
                let at = match kid(doc, found.node, "txBody") {
                    Some(old) => {
                        let at = doc.children(found.node).position(|c| c == old).unwrap_or(0);
                        doc.remove(old)?;
                        at
                    }
                    None => before(doc, found.node, &["extLst"]),
                };
                graft(doc, found.node, at, &text_body(text))?;
            }
        }
        Ok(())
    }

    fn delete_comment(
        &mut self,
        drafts: &mut Drafts,
        slide: SlideId,
        id: &str,
    ) -> Result<(), PptxError> {
        let found = self.find_comment(drafts, slide, id)?;
        let doc = &mut self.draft_part(drafts, &found.part)?.doc;
        let root = doc.root();
        match found.kind {
            ThreadKind::Modern => {
                doc.remove(found.node)?;
                if let Some(thread) = found.parent {
                    if let Some(list) = kid(doc, thread, "replyLst") {
                        if doc.children(list).next().is_none() {
                            doc.remove(list)?;
                        }
                    }
                }
            }
            ThreadKind::Classic => {
                let gone = older_id(doc, found.node);
                let answers: Vec<NodeId> = kids(doc, root, "cm")
                    .filter(|&c| parent_of(doc, c).as_ref() == Some(&gone))
                    .collect();
                for node in answers.into_iter().chain([found.node]) {
                    doc.remove(node)?;
                }
            }
        }
        if doc.children(root).next().is_some() {
            return Ok(());
        }
        // The slide lets go of a list with nothing in it.
        let part = self.drafted(drafts, slide)?;
        part.rels
            .retain(|r| target(r) != Some(&found.part) || !is_comments(&r.kind));
        if found.kind == ThreadKind::Modern {
            unmark(&mut part.doc)?;
        }
        Ok(())
    }

    fn resolve_comment(
        &mut self,
        drafts: &mut Drafts,
        slide: SlideId,
        id: &str,
        resolved: bool,
    ) -> Result<(), PptxError> {
        let found = self.find_comment(drafts, slide, id)?;
        if found.kind == ThreadKind::Classic {
            return Err(PptxError::Unsupported(
                "older comments have no resolved state".to_owned(),
            ));
        }
        if found.parent.is_some() {
            return Err(PptxError::BadValue("a reply is not resolved".to_owned()));
        }
        let doc = &mut self.draft_part(drafts, &found.part)?.doc;
        if resolved {
            doc.set_attr(found.node, plain("status"), "resolved")?;
        } else {
            doc.remove_attr(found.node, None, "status");
        }
        Ok(())
    }

    pub(super) fn draft_comment(
        &mut self,
        drafts: &mut Drafts,
        changed: &mut Changed,
        slide: SlideId,
        op: &CommentOp,
    ) -> Result<(), PptxError> {
        if slide.is_design() {
            return Err(PptxError::NoSlide(slide.0));
        }
        self.deck.slide_part(slide)?;
        changed.comments.push(slide);
        match op {
            CommentOp::Add {
                author,
                initials,
                text,
                at,
            } => self.add_comment(drafts, slide, (author, initials.as_deref()), text, *at),
            CommentOp::Reply {
                comment,
                author,
                initials,
                text,
            } => self.reply_comment(drafts, slide, comment, (author, initials.as_deref()), text),
            CommentOp::Edit { comment, text } => self.edit_comment(drafts, slide, comment, text),
            CommentOp::Delete { comment } => self.delete_comment(drafts, slide, comment),
            CommentOp::Resolve { comment, resolved } => {
                self.resolve_comment(drafts, slide, comment, *resolved)
            }
        }
    }

    /// Points the newer comments of a copied slide at the copy.
    pub(super) fn anchor_comments(
        &mut self,
        drafts: &mut Drafts,
        part: &PartName,
        slide: SlideId,
    ) -> Result<(), PptxError> {
        let lists: Vec<PartName> = {
            let copy: &Part = self.draft_part(drafts, part)?;
            copy.rels
                .iter()
                .filter(|r| newer(r))
                .filter_map(|r| target(r).cloned())
                .collect()
        };
        for list in lists {
            let doc = &mut self.draft_part(drafts, &list)?.doc;
            let mut open = vec![doc.root()];
            while let Some(node) = open.pop() {
                if xml::local(doc, node) == "sldMk" {
                    doc.set_attr(node, plain("sldId"), &slide.0.to_string())?;
                }
                open.extend(doc.children(node));
            }
        }
        Ok(())
    }
}
