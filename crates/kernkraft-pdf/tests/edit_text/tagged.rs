// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Tagged text in form XObjects (`src/edit_text/tagged.rs`; ISO 32000-1,
//! 14.7.4.2, Table 324): the marked-content references of the edited page
//! name the copy of the form, those of other pages the form itself.
//!
//! One form (object 70) shows "Hello" under `MCID` 0 at y 700 and is drawn
//! on both pages. Page 1 also shows "Upper" at y 750, under `MCID` 0 of
//! its own content. The tree lists the form's text of page 1 before
//! "Upper", against the order of the page, so the order the text layer
//! reads says whether the tree still names the form's text.

use super::*;
use kernkraft_pdf::doc::Document;
use kernkraft_pdf::syntax::{Dictionary, ObjectId, Value};
use kernkraft_pdf::{delete_text_block, edit_text, EditBlocker, Editability, TextEdit};

const SECOND_PAGE: u32 = 12;
const SECOND_CONTENT: u32 = 13;
const FORM: u32 = 70;
/// The element of the form's text of page 1, its indirect reference, and
/// the element whose direct reference names the form's text of page 2.
const FIRST_ELEMENT: u32 = 82;
const FIRST_REFERENCE: u32 = 84;
const SECOND_ELEMENT: u32 = 83;

const RESOURCES: &str = "/Resources << /XObject << /Fm1 70 0 R >> /Font << /F1 60 0 R >> >>";
const FORM_TEXT: &[u8] = b"/P << /MCID 0 >> BDC BT /F1 10 Tf 100 700 Td (Hello) Tj ET EMC";
const UPPER: &str = "/P << /MCID 0 >> BDC BT /F1 10 Tf 100 750 Td (Upper) Tj ET EMC";

fn id(number: u32) -> ObjectId {
    ObjectId {
        number,
        generation: 0,
    }
}

/// The tree: the form's text of page 1 (element 82, through the indirect
/// reference 84, which takes its page from the element), "Upper" (element
/// 85) and the form's text of page 2 (element 83, through a direct
/// reference with its own `Pg`). `second_reference` is that reference.
fn tree(second_reference: &str) -> Vec<(u32, Vec<u8>)> {
    vec![
        (
            80,
            b"<< /Type /StructTreeRoot /K 81 0 R /ParentTree 90 0 R >>".to_vec(),
        ),
        (
            81,
            b"<< /Type /StructElem /S /Document /P 80 0 R /K [82 0 R 85 0 R 83 0 R] >>".to_vec(),
        ),
        (
            FIRST_ELEMENT,
            b"<< /Type /StructElem /S /P /P 81 0 R /Pg 10 0 R /K 84 0 R >>".to_vec(),
        ),
        (
            FIRST_REFERENCE,
            b"<< /Type /MCR /Stm 70 0 R /MCID 0 >>".to_vec(),
        ),
        (
            85,
            b"<< /Type /StructElem /S /P /P 81 0 R /Pg 10 0 R /K 0 >>".to_vec(),
        ),
        (
            SECOND_ELEMENT,
            format!("<< /Type /StructElem /S /P /P 81 0 R /K {second_reference} >>").into_bytes(),
        ),
        (90, b"<< /Nums [0 [85 0 R] 5 [82 0 R]] >>".to_vec()),
    ]
}

/// Two pages that draw the form, page 1 with `first` and page 2 with
/// `second` as their content; the tree's reference to the form's text of
/// page 2 is `second_reference`.
fn two_pages(first: &str, second: &str, second_reference: &str) -> Fixture {
    let mut objects: Vec<(u32, Vec<u8>)> = vec![
        (
            1,
            b"<< /Type /Catalog /Pages 2 0 R /StructTreeRoot 80 0 R \
              /MarkInfo << /Marked true >> >>"
                .to_vec(),
        ),
        (
            2,
            format!(
                "<< /Type /Pages /Kids [{PAGE} 0 R {SECOND_PAGE} 0 R] /Count 2 \
                 /MediaBox [0 0 612 792] >>"
            )
            .into_bytes(),
        ),
        (
            PAGE,
            format!(
                "<< /Type /Page /Parent 2 0 R /Contents {CONTENT} 0 R {RESOURCES} \
                 /StructParents 0 >>"
            )
            .into_bytes(),
        ),
        (CONTENT, stream("", first.as_bytes())),
        (
            SECOND_PAGE,
            format!("<< /Type /Page /Parent 2 0 R /Contents {SECOND_CONTENT} 0 R {RESOURCES} >>")
                .into_bytes(),
        ),
        (SECOND_CONTENT, stream("", second.as_bytes())),
        (60, COURIER.to_vec()),
        (
            FORM,
            stream(
                "/Type /XObject /Subtype /Form /BBox [0 0 612 792] \
                 /Resources << /Font << /F1 60 0 R >> >> /StructParents 5",
                FORM_TEXT,
            ),
        ),
    ];
    objects.extend(tree(second_reference));
    table_file(&borrowed(&objects), "/Root 1 0 R")
}

/// The fixture of the module: each page draws the form once.
fn shared_form() -> Fixture {
    two_pages(
        &format!("{UPPER} /Fm1 Do"),
        "/Fm1 Do",
        "<< /Type /MCR /Pg 12 0 R /Stm 70 0 R /MCID 0 >>",
    )
}

fn dictionary(doc: &Document, number: u32) -> Dictionary {
    doc.required(id(number))
        .unwrap()
        .dictionary()
        .cloned()
        .unwrap()
}

fn reference(dictionary: &Dictionary, key: &[u8]) -> ObjectId {
    match dictionary.get(key).map(|o| o.value()) {
        Some(Value::Reference(id)) => *id,
        other => panic!(
            "{} is not a reference: {other:?}",
            String::from_utf8_lossy(key)
        ),
    }
}

/// The form `Stm` names in the direct reference that element 83 holds.
fn second_stm(doc: &Document) -> ObjectId {
    let element = dictionary(doc, SECOND_ELEMENT);
    let Some(Value::Dictionary(mcr)) = element.get(b"K").map(|o| o.value()) else {
        panic!("element 83 holds no direct reference");
    };
    reference(mcr, b"Stm")
}

/// The form page 1 invokes as `KernForm1`: the copy an edit wrote.
fn copy_on_first_page(doc: &Document) -> ObjectId {
    let page = dictionary(doc, PAGE);
    let Some(Value::Dictionary(resources)) = page.get(b"Resources").map(|o| o.value()) else {
        panic!("page 1 has no resources of its own");
    };
    let Some(Value::Dictionary(xobjects)) = resources.get(b"XObject").map(|o| o.value()) else {
        panic!("page 1 has no XObject resources");
    };
    reference(xobjects, b"KernForm1")
}

fn hello(doc: &Document, page: u32) -> kernkraft_pdf::text::TextBlock {
    doc.text_page(page, &NoProgress)
        .unwrap()
        .blocks
        .into_iter()
        .find(|block| block.lines[0].text() == "Hello")
        .unwrap()
}

#[test]
fn the_tree_orders_the_text_of_the_form() {
    let doc = shared_form().open();
    let page = doc.text_page(1, &NoProgress).unwrap();
    assert!(page.tagged);
    assert_eq!(page.text(), "Hello\n\nUpper");
}

#[test]
fn an_edit_points_the_reference_of_its_page_at_the_copy() {
    let doc = shared_form().open();
    let block = hello(&doc, 1);
    assert_eq!(
        doc.text_block_editability(1, &block, &NoProgress).unwrap(),
        Editability::Editable
    );
    let edited = edit_text(&doc, 1, &block, &TextEdit::new("Howdy"), &NoProgress).unwrap();
    let copy = copy_on_first_page(&edited.document);
    assert_ne!(copy, id(FORM));
    // The indirect reference of page 1 names the copy; the direct one of
    // page 2 still names the form, which page 2 still draws.
    let first = dictionary(&edited.document, FIRST_REFERENCE);
    assert_eq!(reference(&first, b"Stm"), copy);
    assert_eq!(second_stm(&edited.document), id(FORM));
    // The copy keeps the form's key in the parent tree.
    let copied = edited.document.required(copy).unwrap();
    let entries = &copied.stream().unwrap().dictionary;
    assert_eq!(
        entries.get(b"StructParents").map(|o| o.value()),
        Some(&Value::Integer(5))
    );
}

#[test]
fn the_edited_text_keeps_its_place_in_the_reading_order() {
    let doc = shared_form().open();
    let block = hello(&doc, 1);
    let edited = edit_text(&doc, 1, &block, &TextEdit::new("Howdy"), &NoProgress).unwrap();
    let mut extractor = kernkraft_pdf::text::TextExtractor::new(&edited.document).unwrap();
    let first = extractor.page(1, &NoProgress).unwrap();
    assert!(first.tagged);
    // Text the tree did not name would follow "Upper".
    assert_eq!(first.text(), "Howdy\n\nUpper");
    assert_eq!(extractor.page(2, &NoProgress).unwrap().text(), "Hello");
}

#[test]
fn an_edit_on_the_second_page_rewrites_the_element_that_holds_its_reference() {
    let doc = shared_form().open();
    let block = hello(&doc, 2);
    let edited = edit_text(&doc, 2, &block, &TextEdit::new("Howdy"), &NoProgress).unwrap();
    let copy = second_stm(&edited.document);
    assert_ne!(copy, id(FORM));
    let first = dictionary(&edited.document, FIRST_REFERENCE);
    assert_eq!(reference(&first, b"Stm"), id(FORM));
    // The element keeps the rest of what it says.
    let element = dictionary(&edited.document, SECOND_ELEMENT);
    assert_eq!(reference(&element, b"P"), id(81));
    let Some(Value::Dictionary(mcr)) = element.get(b"K").map(|o| o.value()) else {
        panic!("element 83 holds no direct reference");
    };
    assert_eq!(reference(mcr, b"Pg"), id(SECOND_PAGE));
    assert_eq!(
        mcr.get(b"MCID").map(|o| o.value()),
        Some(&Value::Integer(0))
    );
    assert_eq!(
        edited.document.text_page(2, &NoProgress).unwrap().text(),
        "Howdy"
    );
}

#[test]
fn a_deletion_points_the_reference_at_the_copy() {
    let doc = shared_form().open();
    let block = hello(&doc, 1);
    let edited = delete_text_block(&doc, 1, &block, &NoProgress).unwrap();
    let copy = copy_on_first_page(&edited);
    let first = dictionary(&edited, FIRST_REFERENCE);
    assert_eq!(reference(&first, b"Stm"), copy);
    assert_eq!(second_stm(&edited), id(FORM));
}

#[test]
fn a_form_drawn_twice_on_the_page_is_refused() {
    let fixture = two_pages(
        &format!("{UPPER} q /Fm1 Do Q q 1 0 0 1 0 -100 cm /Fm1 Do Q"),
        "/Fm1 Do",
        "<< /Type /MCR /Pg 12 0 R /Stm 70 0 R /MCID 0 >>",
    );
    let doc = fixture.open();
    let block = hello(&doc, 1);
    assert_eq!(
        doc.text_block_editability(1, &block, &NoProgress).unwrap(),
        Editability::Blocked(EditBlocker::TaggedFormContent)
    );
}

#[test]
fn a_form_drawn_twice_on_another_page_is_editable() {
    let fixture = two_pages(
        &format!("{UPPER} /Fm1 Do"),
        "q /Fm1 Do Q q 1 0 0 1 0 -100 cm /Fm1 Do Q",
        "<< /Type /MCR /Pg 12 0 R /Stm 70 0 R /MCID 0 >>",
    );
    let doc = fixture.open();
    let block = hello(&doc, 1);
    assert_eq!(
        doc.text_block_editability(1, &block, &NoProgress).unwrap(),
        Editability::Editable
    );
}

#[test]
fn a_reference_to_the_form_that_names_no_page_is_refused() {
    let fixture = two_pages(
        &format!("{UPPER} /Fm1 Do"),
        "/Fm1 Do",
        "<< /Type /MCR /Stm 70 0 R /MCID 0 >>",
    );
    let doc = fixture.open();
    let block = hello(&doc, 1);
    assert_eq!(
        doc.text_block_editability(1, &block, &NoProgress).unwrap(),
        Editability::Blocked(EditBlocker::TaggedFormContent)
    );
}
