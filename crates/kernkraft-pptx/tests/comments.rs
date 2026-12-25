// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Comments of both kinds: the newer threads (MS-PPTX, the 2018/8 schema) and
//! the older ones (ECMA-376 Part 1, 19.4) with their replies (MS-PPTX,
//! `threadingInfo`).

#![allow(clippy::unwrap_used)]

mod common;

use std::collections::BTreeMap;
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};

use common::{Builder, Slide, P};
use jiff::civil::datetime;
use kernkraft_fs::NoProgress;
use kernkraft_pptx::{
    Comment, CommentOp, Deck, EditSession, Look, Op, OpenOptions, SlideId, SlideOp, ThreadKind,
};

const SLIDE: SlideId = SlideId(256);
const P188: &str = "http://schemas.microsoft.com/office/powerpoint/2018/8/main";
const P15: &str = "http://schemas.microsoft.com/office/powerpoint/2012/main";
const ANN: &str = "{11111111-1111-4111-8111-111111111111}";
const FIRST: &str = "{22222222-2222-4222-8222-222222222222}";
const REPLY: &str = "{33333333-3333-4333-8333-333333333333}";
const COMMENTS_2018: &str = "http://schemas.microsoft.com/office/2018/10/relationships/comments";
const AUTHORS_2018: &str = "http://schemas.microsoft.com/office/2018/10/relationships/authors";

fn body(text: &str) -> String {
    format!(
        "<p188:txBody><a:bodyPr/><a:lstStyle/><a:p><a:r><a:t>{text}</a:t></a:r></a:p></p188:txBody>"
    )
}

/// A deck with one newer thread on its slide.
fn modern() -> Builder {
    let mut slide = Slide::with("");
    slide.rels = vec![(
        "rId2".to_owned(),
        COMMENTS_2018.to_owned(),
        "../comments/modernComment_100_1.xml".to_owned(),
    )];
    let mut builder = Builder::new(vec![slide]);
    builder.presentation_rels = vec![(
        "rId20".to_owned(),
        AUTHORS_2018.to_owned(),
        "authors.xml".to_owned(),
    )];
    let authors = format!(
        "<p188:authorLst xmlns:p188=\"{P188}\"><p188:author id=\"{ANN}\" name=\"Ann Lee\" initials=\"AL\" userId=\"Ann Lee\" providerId=\"None\"/></p188:authorLst>"
    );
    let comments = format!(
        "<p188:cmLst xmlns:a=\"{}\" xmlns:p188=\"{P188}\"><p188:cm id=\"{FIRST}\" authorId=\"{ANN}\" created=\"2026-01-02T03:04:05.006\">\
         <pc:sldMkLst xmlns:pc=\"http://schemas.microsoft.com/office/powerpoint/2013/main/command\"><pc:docMk/><pc:sldMk cId=\"1\" sldId=\"256\"/></pc:sldMkLst>\
         <p188:pos x=\"127000\" y=\"254000\"/><p188:replyLst><p188:reply id=\"{REPLY}\" authorId=\"{ANN}\" created=\"2026-01-02T03:05:00\">{}</p188:reply></p188:replyLst>{}</p188:cm></p188:cmLst>",
        common::A,
        body("It is fine."),
        body("Wider?"),
    );
    builder.parts = vec![
        ("ppt/authors.xml".to_owned(), authors.into_bytes()),
        (
            "ppt/comments/modernComment_100_1.xml".to_owned(),
            comments.into_bytes(),
        ),
    ];
    builder
}

/// A deck with one older comment on its slide.
fn classic() -> Builder {
    let mut slide = Slide::with("");
    slide.rels = vec![(
        "rId2".to_owned(),
        "comments".to_owned(),
        "../comments/comment1.xml".to_owned(),
    )];
    let mut builder = Builder::new(vec![slide]);
    builder.presentation_rels = vec![(
        "rId20".to_owned(),
        "commentAuthors".to_owned(),
        "commentAuthors.xml".to_owned(),
    )];
    let authors = format!(
        "<p:cmAuthorLst xmlns:p=\"{P}\"><p:cmAuthor id=\"0\" name=\"Ann Lee\" initials=\"AL\" lastIdx=\"1\" clrIdx=\"0\"/></p:cmAuthorLst>"
    );
    // A place in eighths of a point (MS-OI29500, 19.4.5).
    let comments = format!(
        "<p:cmLst xmlns:p=\"{P}\"><p:cm authorId=\"0\" dt=\"2026-01-02T03:04:05.006\" idx=\"1\"><p:pos x=\"80\" y=\"160\"/><p:text>Wider?</p:text></p:cm></p:cmLst>"
    );
    builder.parts = vec![
        ("ppt/commentAuthors.xml".to_owned(), authors.into_bytes()),
        (
            "ppt/comments/comment1.xml".to_owned(),
            comments.into_bytes(),
        ),
    ];
    builder
}

fn options() -> OpenOptions {
    OpenOptions {
        now: Some(datetime(2026, 3, 4, 5, 6, 7, 0)),
        ..OpenOptions::default()
    }
}

fn session(builder: &Builder) -> EditSession {
    EditSession::new(builder.open_with(&options()))
}

fn comments(edit: &EditSession) -> Vec<Comment> {
    edit.deck().comments(SLIDE).unwrap()
}

fn apply(edit: &mut EditSession, op: CommentOp) {
    let changed = edit.apply(Op::Comment { slide: SLIDE, op }).unwrap();
    assert_eq!(changed.comments, [SLIDE]);
    // Nothing on the slide is drawn differently.
    assert!(changed.slides.is_empty() && changed.layers.is_empty());
}

fn reply(edit: &mut EditSession, to: &str, author: &str, text: &str) {
    apply(
        edit,
        CommentOp::Reply {
            comment: to.to_owned(),
            author: author.to_owned(),
            initials: None,
            text: text.to_owned(),
        },
    );
}

fn add(edit: &mut EditSession, author: &str, text: &str) {
    apply(
        edit,
        CommentOp::Add {
            author: author.to_owned(),
            initials: None,
            text: text.to_owned(),
            at: Some((72.0, 36.0)),
        },
    );
}

fn parts(path: &Path) -> BTreeMap<String, Vec<u8>> {
    let mut zip = zip::ZipArchive::new(fs::File::open(path).unwrap()).unwrap();
    (0..zip.len())
        .map(|at| {
            let mut entry = zip.by_index(at).unwrap();
            let mut data = Vec::new();
            entry.read_to_end(&mut data).unwrap();
            (entry.name().unwrap().into_owned(), data)
        })
        .collect()
}

fn saved(edit: &mut EditSession, name: &str) -> PathBuf {
    let path = PathBuf::from(env!("CARGO_TARGET_TMPDIR"))
        .join(format!("comments-{}-{name}.pptx", std::process::id()));
    edit.save_copy(&path, true, &[]).unwrap();
    path
}

fn reopen(path: &Path) -> EditSession {
    EditSession::new(Deck::open(path, &options(), &NoProgress).unwrap())
}

fn text(parts: &BTreeMap<String, Vec<u8>>, name: &str) -> String {
    String::from_utf8(parts[name].clone()).unwrap()
}

#[test]
fn newer_comments_are_read_with_their_replies() {
    let edit = session(&modern());
    assert_eq!(edit.deck().comment_kind().unwrap(), ThreadKind::Modern);
    let found = comments(&edit);
    assert_eq!(found.len(), 1);
    let one = &found[0];
    assert_eq!((one.id.as_str(), one.author.as_str()), (FIRST, "Ann Lee"));
    assert_eq!(one.initials, "AL");
    assert_eq!(one.text, "Wider?");
    assert_eq!(one.created, "2026-01-02T03:04:05.006");
    assert!(!one.resolved);
    // EMU to points.
    assert_eq!(one.position, Some((10.0, 20.0)));
    assert_eq!(one.replies.len(), 1);
    assert_eq!(one.replies[0].text, "It is fine.");
}

#[test]
fn older_comments_are_read() {
    let edit = session(&classic());
    assert_eq!(edit.deck().comment_kind().unwrap(), ThreadKind::Classic);
    let found = comments(&edit);
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].text, "Wider?");
    assert_eq!(found[0].author, "Ann Lee");
    assert_eq!(found[0].position, Some((10.0, 20.0)));
}

#[test]
fn a_reply_keeps_the_thread_kind_the_deck_uses() {
    let mut edit = session(&modern());
    reply(&mut edit, FIRST, "Bo Chen", "Agreed.");
    let path = saved(&mut edit, "modern-reply");
    let written = parts(&path);
    let list = text(&written, "ppt/comments/modernComment_100_1.xml");
    assert_eq!(list.matches("<p188:reply ").count(), 2, "{list}");
    let authors = text(&written, "ppt/authors.xml");
    assert!(
        authors.contains("name=\"Bo Chen\" initials=\"BC\""),
        "{authors}"
    );
    assert!(!written.keys().any(|k| k == "ppt/commentAuthors.xml"));
    let again = reopen(&path);
    let replies = &comments(&again)[0].replies;
    assert_eq!(replies.len(), 2);
    assert_eq!(
        (replies[1].author.as_str(), replies[1].text.as_str()),
        ("Bo Chen", "Agreed.")
    );
    assert_eq!(replies[1].created, "2026-03-04T05:06:07.000");

    let mut edit = session(&classic());
    let first = comments(&edit)[0].id.clone();
    reply(&mut edit, &first, "Bo Chen", "Agreed.");
    let path = saved(&mut edit, "classic-reply");
    let written = parts(&path);
    let list = text(&written, "ppt/comments/comment1.xml");
    assert!(list.contains("parentCm"), "{list}");
    assert!(list.contains(P15), "{list}");
    assert!(!written.keys().any(|k| k == "ppt/authors.xml"));
    let authors = text(&written, "ppt/commentAuthors.xml");
    assert!(authors.contains("name=\"Bo Chen\""), "{authors}");
    let again = reopen(&path);
    let found = comments(&again);
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].replies.len(), 1);
    assert_eq!(found[0].replies[0].author, "Bo Chen");
    assert_eq!(found[0].replies[0].text, "Agreed.");
}

#[test]
fn a_first_comment_is_of_the_newer_kind() {
    let mut edit = session(&Builder::new(vec![Slide::with("")]));
    add(&mut edit, "Ann Lee", "Check this.\nAnd that.");
    let path = saved(&mut edit, "first");
    let written = parts(&path);
    let slide = text(&written, "ppt/slides/slide1.xml");
    assert!(slide.contains("commentRel"), "{slide}");
    assert!(slide.contains("creationId"), "{slide}");
    let types = text(&written, "[Content_Types].xml");
    assert!(
        types.contains("application/vnd.ms-powerpoint.comments+xml"),
        "{types}"
    );
    assert!(
        types.contains("application/vnd.ms-powerpoint.authors+xml"),
        "{types}"
    );
    let rels = text(&written, "ppt/slides/_rels/slide1.xml.rels");
    assert!(rels.contains(COMMENTS_2018), "{rels}");
    let list = written
        .iter()
        .find(|(k, _)| k.starts_with("ppt/comments/modernComment_100_"))
        .map(|(_, v)| String::from_utf8(v.clone()).unwrap())
        .unwrap();
    // 72 pt and 36 pt.
    assert!(list.contains("x=\"914400\" y=\"457200\""), "{list}");
    assert!(list.contains("sldId=\"256\""), "{list}");
    let again = reopen(&path);
    assert_eq!(comments(&again)[0].text, "Check this.\nAnd that.");
}

#[test]
fn comments_are_resolved_edited_and_deleted() {
    let mut edit = session(&modern());
    apply(
        &mut edit,
        CommentOp::Resolve {
            comment: FIRST.to_owned(),
            resolved: true,
        },
    );
    assert!(comments(&edit)[0].resolved);
    apply(
        &mut edit,
        CommentOp::Edit {
            comment: REPLY.to_owned(),
            text: "It is not.".to_owned(),
        },
    );
    assert_eq!(comments(&edit)[0].replies[0].text, "It is not.");
    apply(
        &mut edit,
        CommentOp::Delete {
            comment: REPLY.to_owned(),
        },
    );
    assert!(comments(&edit)[0].replies.is_empty());
    apply(
        &mut edit,
        CommentOp::Delete {
            comment: FIRST.to_owned(),
        },
    );
    assert!(comments(&edit).is_empty());
    let written = parts(&saved(&mut edit, "deleted"));
    assert!(!written.contains_key("ppt/comments/modernComment_100_1.xml"));
    let slide = text(&written, "ppt/slides/slide1.xml");
    assert!(!slide.contains("commentRel"), "{slide}");

    let mut edit = session(&classic());
    let first = comments(&edit)[0].id.clone();
    let resolve = Op::Comment {
        slide: SLIDE,
        op: CommentOp::Resolve {
            comment: first,
            resolved: true,
        },
    };
    assert!(edit.apply(resolve).is_err());
}

#[test]
fn a_copied_slide_takes_its_comments_along() {
    let mut edit = session(&modern());
    edit.apply(Op::Slides(SlideOp::Duplicate {
        slides: vec![SLIDE],
    }))
    .unwrap();
    let copy = edit.deck().slides().nth(1).unwrap().id;
    let found = edit.deck().comments(copy).unwrap();
    assert_eq!(found[0].text, "Wider?");
    let written = parts(&saved(&mut edit, "copied"));
    let lists: Vec<String> = written
        .iter()
        .filter(|(k, _)| k.starts_with("ppt/comments/"))
        .map(|(_, v)| String::from_utf8(v.clone()).unwrap())
        .collect();
    assert_eq!(lists.len(), 2);
    let anchor = format!("sldId=\"{}\"", copy.0);
    assert!(lists.iter().any(|l| l.contains(&anchor)), "{lists:?}");
}

#[test]
fn undoing_comments_leaves_the_deck_as_read() {
    for builder in [modern(), classic(), Builder::new(vec![Slide::with("")])] {
        let mut edit = session(&builder);
        let original = parts(&builder.file());
        add(&mut edit, "Bo Chen", "One");
        let first = comments(&edit)[0].id.clone();
        reply(&mut edit, &first, "Ann Lee", "Two");
        while edit.undo().is_some() {}
        let written = parts(&saved(&mut edit, "undone"));
        assert_eq!(
            written.keys().collect::<Vec<_>>(),
            original.keys().collect::<Vec<_>>()
        );
        for (name, data) in &original {
            assert_eq!(&written[name], data, "{name}");
        }
    }
}

#[test]
fn a_slide_pasted_into_another_deck_leaves_its_comments() {
    let mut from = session(&modern());
    let data = from.copy_slides(&[SLIDE]).unwrap();
    let mut edit = session(&Builder::new(vec![Slide::with("")]));
    let changed = edit
        .apply(Op::Slides(SlideOp::Paste {
            at: 1,
            data,
            look: Look::Target,
        }))
        .unwrap();
    let pasted = changed.slides[0];
    assert!(edit.deck().comments(pasted).unwrap().is_empty());
    let written = parts(&saved(&mut edit, "pasted"));
    assert!(!written.keys().any(|k| k.starts_with("ppt/comments/")));
    let slide = text(&written, "ppt/slides/slide2.xml");
    assert!(!slide.contains("commentRel"), "{slide}");
}
