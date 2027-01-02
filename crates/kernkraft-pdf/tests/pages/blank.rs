// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

use std::process::Command;

use kernkraft_fs::NoProgress;
use kernkraft_pdf::write::{compact, WriteOptions};
use kernkraft_pdf::{insert_blank_pages, new_document, PageSize, PdfError};

use super::*;

fn sizes(document: &Document) -> Vec<(f64, f64)> {
    (1..=document.page_count().unwrap())
        .map(|n| {
            let view = document.page_geometry(n).unwrap();
            (view.width, view.height)
        })
        .collect()
}

/// `bytes` pass `qpdf --check` where qpdf is installed.
fn check_with_qpdf(bytes: &[u8]) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("blank.pdf");
    std::fs::write(&path, bytes).unwrap();
    match Command::new("qpdf").arg("--check").arg(&path).output() {
        Ok(out) => assert!(
            out.status.success(),
            "{}{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        ),
        Err(error) => eprintln!("qpdf is not run: {error}"),
    }
}

#[test]
fn a_blank_document_is_valid_and_reopens() {
    let document = new_document(PageSize::A4, 3, &OPTIONS).unwrap();
    assert_eq!(sizes(&document), [(595.276, 841.89); 3]);
    let bytes = compact(&document, &WriteOptions { seed: [7; 32] }, &NoProgress).unwrap();
    check_with_qpdf(&bytes);
    let again = open(&bytes);
    assert_eq!(sizes(&again), [(595.276, 841.89); 3]);
    assert!(again.diagnostics().is_empty(), "{:?}", again.diagnostics());
}

#[test]
fn a_blank_page_takes_its_neighbours_size() {
    // Page 2 of the nested tree is turned a quarter, so it shows its sides
    // swapped.
    let document = open(&nested_pdf());
    let before = sizes(&document);
    // Before page 1: page 1's size. After page 2: page 2's.
    let first = insert_blank_pages(&document, 1, 1, None).unwrap();
    assert_eq!(sizes(&first)[0], before[0]);
    assert_eq!(sizes(&first)[1..], before[..]);
    let middle = insert_blank_pages(&document, 3, 2, None).unwrap();
    assert_eq!(
        sizes(&middle),
        [before[0], before[1], before[1], before[1], before[2]]
    );
    let last = insert_blank_pages(&document, 4, 1, None).unwrap();
    assert_eq!(sizes(&last)[3], before[2]);
    for made in [first, middle, last] {
        let again = reopen(&made);
        assert_eq!(sizes(&again), sizes(&made));
        check_with_qpdf(&compact(&made, &WriteOptions { seed: [7; 32] }, &NoProgress).unwrap());
    }
}

#[test]
fn a_given_size_wins_and_the_other_pages_stay() {
    let document = open(&pdf_n(2));
    let made = insert_blank_pages(&document, 2, 1, Some(PageSize::A4)).unwrap();
    let again = reopen(&made);
    assert_eq!(again.page_count().unwrap(), 3);
    for (new, old) in [(1, 1), (3, 2)] {
        assert_eq!(again.page_id(new).unwrap(), document.page_id(old).unwrap());
    }
    assert_eq!(sizes(&made)[1], (595.276, 841.89));
    assert_eq!(made.page(2).unwrap().rotate, 0);
    assert!(again.page(2).unwrap().dictionary.get(b"Contents").is_none());
    assert_eq!(markers(&document), ["P1", "P2"]);
}

#[test]
fn pages_keep_their_labels_around_a_new_one() {
    let document = open(&features("").bytes);
    let made = insert_blank_pages(&document, 3, 1, None).unwrap();
    assert_eq!(labels(&made).unwrap(), ["i", "A-1", "A-2", "A-2"]);
    assert_eq!(labels(&reopen(&made)).unwrap(), ["i", "A-1", "A-2", "A-2"]);
    let first = insert_blank_pages(&document, 1, 1, None).unwrap();
    assert_eq!(labels(&first).unwrap(), ["i", "i", "A-1", "A-2"]);
}

#[test]
fn places_counts_and_sizes_out_of_range_are_refused() {
    let document = open(&pdf_n(2));
    for (at, count) in [(0, 1), (4, 1), (1, 0), (1, u32::MAX)] {
        assert!(
            insert_blank_pages(&document, at, count, None).is_err(),
            "{at} {count}"
        );
    }
    for (width, height) in [
        (0.0, 100.0),
        (100.0, f64::NAN),
        (2.0, 100.0),
        (100.0, 14401.0),
    ] {
        assert!(matches!(
            PageSize::new(width, height),
            Err(PdfError::Invalid(_))
        ));
    }
    assert!(new_document(PageSize::A4, 0, &OPTIONS).is_err());
}
