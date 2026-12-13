// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Annotation steps on a tagged file, `testdata/tagged.pdf`, written by
//! `scripts/make-tagged-fixture.py`: ISO 32000-1, 14.7 (the structure
//! tree), 14.7.4.3 (`OBJR`) and 14.7.4.4 (the parent tree).
//!
//! After each step the file is saved by an incremental update (7.5.6). An
//! object the update does not write is served from the offset it had, in
//! bytes the update leaves as they were: that is what "byte for byte"
//! means here.

use super::*;
use kernkraft_fs::NoProgress;
use kernkraft_pdf::colour::Rgb;
use kernkraft_pdf::syntax::Object;
use kernkraft_pdf::text::TextExtractor;
use kernkraft_pdf::write::WriteOptions;
use kernkraft_pdf::{
    add_annotation, delete_annotation, edit_annotation, AnnotationEdit, EditSession, NewAnnotation,
    NewShape, SaveOptions,
};

/// The link annotation the structure tree names.
const LINK: u32 = 8;
/// Every object of the structure tree: the root, the elements, the object
/// reference, the parent tree, the identifier tree and the parent tree's
/// array for the page.
const TREE: [u32; 13] = [10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20, 21, 22];
/// The element holding the link: its text (MCID 4) and the `OBJR`.
const LINK_ELEMENT: u32 = 18;
const PARENT_TREE: u32 = 20;
/// The blocks in the order of the tags: the side note is painted second,
/// high on the page, and read last.
const TAGGED_ORDER: &str = "A tagged page\n\n\
                            The first paragraph of the page.\n\n\
                            The second paragraph follows it.\n\n\
                            Back to the top\n\n\
                            A side note, read last.";

/// The fixture as it is on disk, and a session on it.
struct Tagged {
    bytes: Vec<u8>,
    original: Document,
    session: EditSession,
}

fn tagged() -> Tagged {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../testdata/tagged.pdf");
    let bytes = std::fs::read(path).unwrap();
    let original = Document::from_bytes(bytes.clone(), &OPTIONS, "").unwrap();
    let session = EditSession::new(original.clone()).unwrap();
    Tagged {
        bytes,
        original,
        session,
    }
}

impl Tagged {
    /// The file a save of the session leaves, opened again.
    fn saved(&mut self) -> Document {
        let options = SaveOptions {
            write: WriteOptions { seed: [3; 32] },
            modified: WHEN,
        };
        let appended = self
            .session
            .append_since(self.bytes.len() as u64, &options, &NoProgress)
            .unwrap();
        let file = [self.bytes.as_slice(), &appended.bytes].concat();
        Document::from_bytes(file, &OPTIONS, "").unwrap()
    }

    /// Each of `numbers` is still the bytes the file had.
    fn assert_original(&self, saved: &Document, numbers: &[u32], step: &str) {
        for &number in numbers {
            assert_eq!(
                saved.file().entry(number),
                self.original.file().entry(number),
                "after {step}, object {number} was written again"
            );
        }
    }

    /// The structure tree is as it was, and so is what a new extractor
    /// reads.
    fn assert_untouched(&mut self, step: &str) {
        let saved = self.saved();
        self.assert_original(&saved, &TREE, step);
        assert_eq!(read(&saved), read(&self.original), "after {step}");
    }
}

/// The text and place of each block of page 1, in reading order, and
/// whether the order is the structure tree's.
fn read(document: &Document) -> (bool, String, Vec<Rect>) {
    let page = TextExtractor::new(document)
        .unwrap()
        .page(1, &NoProgress)
        .unwrap();
    let rects = page.blocks.iter().map(|block| block.rect).collect();
    (page.tagged, page.text(), rects)
}

/// One annotation of each kind the library writes, over the first
/// paragraph, and whether it has a line width.
fn each_kind() -> [(&'static str, NewShape, bool); 5] {
    let quads = vec![points_rect(72.0, 122.0, 250.0, 136.0)];
    [
        (
            "a highlight",
            NewShape::Highlight {
                quads: quads.clone(),
            },
            false,
        ),
        (
            "an underline",
            NewShape::Underline {
                quads: quads.clone(),
            },
            false,
        ),
        ("a strike out", NewShape::StrikeOut { quads }, false),
        (
            "an ink stroke",
            NewShape::Ink {
                strokes: vec![vec![point(72.0, 140.0), point(200.0, 150.0)]],
                width: 2.0,
            },
            true,
        ),
        (
            "a note",
            NewShape::Note {
                at: point(300.0, 130.0),
            },
            false,
        ),
    ]
}

const YELLOW: Rgb = Rgb {
    r: 1.0,
    g: 1.0,
    b: 0.0,
};

fn new_annotation(shape: NewShape) -> NewAnnotation {
    NewAnnotation {
        shape,
        colour: YELLOW,
        opacity: 1.0,
        contents: Some("added".to_string()),
        author: None,
        modified: WHEN,
    }
}

fn add(tagged: &mut Tagged, shape: NewShape) -> ObjectId {
    let added = add_annotation(tagged.session.document(), 1, &new_annotation(shape)).unwrap();
    tagged.session.push(added.document).unwrap();
    added.id
}

fn edit(tagged: &mut Tagged, annotation: ObjectId, change: &AnnotationEdit) {
    let edited = edit_annotation(tagged.session.document(), 1, annotation, change, &WHEN).unwrap();
    assert!(tagged.session.push(edited).unwrap());
}

fn remove(tagged: &mut Tagged, annotation: ObjectId) {
    let removed = delete_annotation(tagged.session.document(), 1, annotation).unwrap();
    assert!(tagged.session.push(removed).unwrap());
}

#[test]
fn the_fixture_is_read_in_the_order_of_its_tags() {
    let tagged = tagged();
    let (from_tree, text, blocks) = read(&tagged.original);
    assert!(from_tree);
    assert_eq!(text, TAGGED_ORDER);
    assert_eq!(blocks.len(), 5);
}

#[test]
fn adding_an_annotation_of_each_kind_leaves_the_tree_and_the_reading_order() {
    let mut tagged = tagged();
    for (kind, shape, _) in each_kind() {
        add(&mut tagged, shape);
        tagged.assert_untouched(&format!("adding {kind}"));
    }
    assert_eq!(tagged.saved().annotations(1).unwrap().len(), 6);
}

#[test]
fn changing_an_annotation_leaves_the_tree_and_the_reading_order() {
    let mut tagged = tagged();
    for (kind, shape, has_width) in each_kind() {
        let added = add(&mut tagged, shape);
        let change = AnnotationEdit {
            contents: Some("changed".to_string()),
            author: Some("someone".to_string()),
            colour: Some(Rgb {
                r: 0.0,
                g: 1.0,
                b: 0.0,
            }),
            opacity: Some(0.5),
            line_width: has_width.then_some(4.0),
            translate: Some(point(0.0, 20.0)),
        };
        edit(&mut tagged, added, &change);
        tagged.assert_untouched(&format!("changing {kind}"));
    }
    // The link is in the tree: its dictionary is written again and keeps
    // the `StructParent` the parent tree knows it by.
    edit(
        &mut tagged,
        id(LINK),
        &AnnotationEdit {
            contents: Some("changed".to_string()),
            ..Default::default()
        },
    );
    tagged.assert_untouched("changing the link");
    let link = dict(&tagged.saved(), LINK);
    assert_eq!(integer_of(&tagged.original, &link, "StructParent"), Some(1));
}

#[test]
fn removing_an_added_annotation_leaves_the_tree_and_the_reading_order() {
    let mut tagged = tagged();
    for (kind, shape, _) in each_kind() {
        let added = add(&mut tagged, shape);
        remove(&mut tagged, added);
        tagged.assert_untouched(&format!("removing {kind}"));
    }
    assert_eq!(annots_of(&tagged.saved()), [LINK]);
}

#[test]
fn removing_the_tagged_link_takes_its_object_reference_out_of_the_tree() {
    let mut tagged = tagged();
    remove(&mut tagged, id(LINK));
    let saved = tagged.saved();

    // The element keeps its text (MCID 4) and loses the `OBJR`.
    let element = dict(&saved, LINK_ELEMENT);
    assert_eq!(
        element.get(b"K").unwrap().value(),
        &Value::Array(vec![Object::new(Value::Integer(4))])
    );
    // The parent tree keeps the page's key 0 and loses the link's key 1.
    // A tree's root has no `Limits` (Table 37).
    let parents = dict(&saved, PARENT_TREE);
    assert_eq!(
        parents.get(b"Nums").unwrap().value(),
        &Value::Array(vec![
            Object::new(Value::Integer(0)),
            Object::new(Value::Reference(id(22))),
        ])
    );
    assert!(parents.get(b"Limits").is_none(), "{parents:?}");

    let rest: Vec<u32> = TREE
        .into_iter()
        .filter(|&number| number != LINK_ELEMENT && number != PARENT_TREE)
        .collect();
    tagged.assert_original(&saved, &rest, "removing the link");
    assert_eq!(read(&saved), read(&tagged.original));
}
