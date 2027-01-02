// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Text formatting made record by record, as it comes out in the deck.

#![allow(clippy::unwrap_used)]

mod common;

use common::*;

const PLACE: [i16; 4] = [576, 576, 4032, 1728];
const SLIDE: &str = "/ppt/slides/slide1.xml";

/// The formatting of two bulleted paragraphs of `length` characters each,
/// the closing break counted, whose characters are in groups 0 and 1.
fn two_bulleted(length: u32) -> Vec<u8> {
    let mut data = words(&[2 * length]);
    data.extend(0_u16.to_le_bytes());
    data.extend(words(&[1]));
    data.extend(1_u16.to_le_bytes());
    for group in 0_u16..2 {
        data.extend(words(&[length, 0x0400]));
        data.extend((group << 10).to_le_bytes());
    }
    atom(0, 0, 0x0FA1, &data)
}

#[test]
fn numbered_paragraphs_are_numbered() {
    let spec = ShapeSpec {
        kind: 202,
        id: 2049,
        flags: 0xA00,
        anchor: Some(PLACE),
        textbox: vec![text_header(4), text_chars("One\rTwo"), two_bulleted(4)],
        // A lower-case Roman numeral and a period from three, then a mark.
        client_data: vec![pp9(&[numbering(&[Some((6, 3)), None])])],
        ..ShapeSpec::default()
    };
    let mut made = presentation(vec![slide(&[shape(&spec)], &[])]);
    let (deck, lost) = read(&made.bytes()).unwrap();
    assert_eq!(lost, []);
    let xml = saved(deck, SLIDE);
    let paragraphs: Vec<&str> = xml.split("<a:p>").skip(1).collect();
    assert!(
        paragraphs[0].contains("<a:buAutoNum type=\"romanLcPeriod\" startAt=\"3\"/>"),
        "{xml}"
    );
    assert!(paragraphs[1].contains("<a:buChar "), "{xml}");
}

#[test]
fn text_kept_in_the_slide_list_is_numbered_from_the_document() {
    let frame = ShapeSpec {
        kind: 202,
        id: 2049,
        flags: 0xA00,
        anchor: Some(PLACE),
        // The first of the slide list's texts for this slide.
        textbox: vec![atom(0, 0, 0x0F9E, &words(&[0]))],
        ..ShapeSpec::default()
    };
    // A header for that text of slide 256, then an arabic numeral and a
    // parenthesis for its first group.
    let entry = [
        atom(0, 0, 0x0FAF, &words(&[256, 1])),
        numbering(&[Some((2, 1)), None]),
    ];
    let mut parts = Parts::default();
    parts.slides.push((
        3,
        256,
        vec![text_header(1), text_chars("One\rTwo"), two_bulleted(4)],
    ));
    parts.extra.push(pp9(&[container(0, 0x0FAE, &entry)]));
    let mut made = Made::default();
    made.add(DOCUMENT, document(&parts));
    made.add(MASTER, main_master(&[], &[]));
    made.add(3, slide(&[shape(&frame)], &[]));
    let (deck, _) = read(&made.bytes()).unwrap();
    let xml = saved(deck, SLIDE);
    let paragraphs: Vec<&str> = xml.split("<a:p>").skip(1).collect();
    assert!(
        paragraphs[0].contains("<a:buAutoNum type=\"arabicParenR\"/>"),
        "{xml}"
    );
    assert!(paragraphs[1].contains("<a:buChar "), "{xml}");
}

#[test]
fn runs_rulers_and_fields_are_kept() {
    // Paragraph: centred. First four characters: bold, 32 point, the scheme's
    // title colour. The rest: an sRGB colour.
    let mut styles = words(&[7]);
    styles.extend(0_u16.to_le_bytes());
    styles.extend(words(&[0x0800]));
    styles.extend(1_u16.to_le_bytes());
    styles.extend(words(&[4, 0x0006_0001]));
    styles.extend(1_u16.to_le_bytes());
    styles.extend(32_u16.to_le_bytes());
    styles.extend([0, 0, 0, 3]);
    styles.extend(words(&[3, 0x0004_0000]));
    styles.extend([0x12, 0x34, 0x56, 0xFE]);
    // The ruler's margin and indent of the first level.
    let mut ruler = words(&[(1 << 3) | (1 << 8)]);
    ruler.extend(shorts(&[576, 288]));
    let spec = ShapeSpec {
        kind: 202,
        id: 2049,
        flags: 0xA00,
        anchor: Some(PLACE),
        textbox: vec![
            text_header(4),
            text_chars("Page *"),
            atom(0, 0, 0x0FA1, &styles[..]),
            atom(0, 0, 0x0FD8, &words(&[5])),
            atom(0, 0, 0x0FA6, &ruler),
        ],
        ..ShapeSpec::default()
    };
    let mut made = presentation(vec![slide(&[shape(&spec)], &[])]);
    let (deck, lost) = read(&made.bytes()).unwrap();
    assert_eq!(lost, []);
    let xml = saved(deck, SLIDE);
    for part in [
        "marL=\"914400\" indent=\"-457200\" algn=\"ctr\"",
        "sz=\"3200\" b=\"1\"",
        "<a:schemeClr val=\"tx2\">",
        "<a:srgbClr val=\"123456\">",
        "type=\"slidenum\"",
    ] {
        assert!(xml.contains(part), "{part} in {xml}");
    }
}

#[test]
fn a_master_styles_its_text_and_a_slide_may_keep_its_own_colours() {
    // Body text of the master: one level, 24 point.
    let mut style = shorts(&[1]);
    style.extend(words(&[0, 0x0002_0000]));
    style.extend(24_u16.to_le_bytes());
    let style = atom(0, 1, 0x0FA3, &style);
    let mut own = SCHEME;
    own[0] = 0x00AB_CDEF;
    // A slide that follows the master's objects but not its colours.
    let slide = container(
        0,
        0x03EE,
        &[
            slide_atom(7, MASTER_ID, 0x1),
            drawing(&[textbox(2049, PLACE, "Text")], None),
            scheme_atom(own),
        ],
    );
    let mut parts = Parts::default();
    parts.slides.push((3, 256, Vec::new()));
    let mut made = Made::default();
    made.add(DOCUMENT, document(&parts));
    made.add(MASTER, main_master(&[], &[style]));
    made.add(3, slide);
    let (deck, lost) = read(&made.bytes()).unwrap();
    assert_eq!(lost, []);
    let xml = saved(deck, "/ppt/slideMasters/slideMaster1.xml");
    let body = xml.split("<p:bodyStyle>").nth(1).unwrap();
    assert!(body.contains("sz=\"2400\""), "{xml}");
    let (deck, _) = read(&made.bytes()).unwrap();
    let theme = saved(deck, "/ppt/theme/themeOverride1.xml");
    assert!(theme.contains("ABCDEF"), "{theme}");
}

#[test]
fn text_outside_placeholders_takes_the_documents_style() {
    // "Other" text: the document gives it 24 point, the main master 18.
    let sized = |points: u16| {
        let mut style = shorts(&[1]);
        style.extend(words(&[0, 0x0002_0000]));
        style.extend(points.to_le_bytes());
        atom(0, 4, 0x0FA3, &style)
    };
    let mut parts = Parts {
        environment: vec![sized(24)],
        ..Parts::default()
    };
    parts.slides.push((3, 256, Vec::new()));
    let mut made = Made::default();
    made.add(DOCUMENT, document(&parts));
    made.add(MASTER, main_master(&[], &[sized(18)]));
    made.add(3, slide(&[textbox(2049, PLACE, "Loose")], &[]));
    let (deck, _) = read(&made.bytes()).unwrap();
    let xml = saved(deck, "/ppt/presentation.xml");
    let defaults = xml.split("<p:defaultTextStyle>").nth(1).unwrap();
    assert!(defaults.contains("sz=\"2400\""), "{xml}");
    assert!(!defaults.contains("sz=\"1800\""), "{xml}");
}

#[test]
fn a_master_level_takes_what_it_leaves_unsaid_from_the_level_above() {
    // Body text: level 1 has a dash bullet and 20 % before it, level 2 says
    // only its margin.
    let mut style = shorts(&[2]);
    style.extend(words(&[(1 << 0) | (1 << 7) | (1 << 13)]));
    for v in [1_u16, u16::from(b'-'), 20] {
        style.extend(v.to_le_bytes());
    }
    style.extend(words(&[0, 1 << 8]));
    style.extend(576_u16.to_le_bytes());
    style.extend(words(&[0]));
    let style = atom(0, 1, 0x0FA3, &style);
    let mut parts = Parts::default();
    parts.slides.push((3, 256, Vec::new()));
    let mut made = Made::default();
    made.add(DOCUMENT, document(&parts));
    made.add(MASTER, main_master(&[], &[style]));
    made.add(3, slide(&[], &[]));
    let (deck, _) = read(&made.bytes()).unwrap();
    let xml = saved(deck, "/ppt/slideMasters/slideMaster1.xml");
    let body = xml.split("<p:bodyStyle>").nth(1).unwrap();
    let second = body.split("<a:lvl2pPr").nth(1).unwrap();
    let second = second.split("</a:lvl2pPr>").next().unwrap();
    assert!(second.contains("<a:buChar char=\"-\"/>"), "{second}");
    assert!(second.contains("<a:spcPct val=\"20000\"/>"), "{second}");
}

/// The property that holds the newer copy of a shape (MS-ODRAW section
/// 2.3.4.41).
const METRO_BLOB: u16 = 0x03A9;

/// The copy PowerPoint keeps: a package whose shape is written as DrawingML.
fn copy(paragraphs: &str) -> Vec<u8> {
    use std::io::Write;
    let shape = format!(
        "<p:sp xmlns:p=\"http://schemas.openxmlformats.org/presentationml/2006/main\" \
         xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\">\
         <p:txBody><a:bodyPr/>{paragraphs}</p:txBody></p:sp>"
    );
    let mut out = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    out.start_file("drs/shapexml.xml", zip::write::SimpleFileOptions::default())
        .unwrap();
    out.write_all(shape.as_bytes()).unwrap();
    out.finish().unwrap().into_inner()
}

/// A numbered box saying "One" and "Two words", with `blob` beside it.
fn boxed(blob: Vec<u8>) -> (String, usize) {
    let spec = ShapeSpec {
        kind: 202,
        id: 2049,
        flags: 0xA00,
        anchor: Some(PLACE),
        complex: vec![(METRO_BLOB, blob)],
        textbox: vec![text_header(4), text_chars("One\rTwo words")],
        ..ShapeSpec::default()
    };
    let mut made = presentation(vec![slide(&[shape(&spec)], &[])]);
    let (deck, lost) = read(&made.bytes()).unwrap();
    (saved(deck, SLIDE), lost.len())
}

fn said(text: &str, spacing: &str) -> String {
    format!("<a:r><a:rPr{spacing}/><a:t>{text}</a:t></a:r>")
}

#[test]
fn indents_and_letter_spacing_come_from_the_newer_copy() {
    let place = "<a:pPr marL=\"624078\" indent=\"-514350\"/>";
    let blob = copy(&format!(
        "<a:p>{place}{}</a:p><a:p><a:pPr marL=\"0\" indent=\"0\"/>{}{}</a:p>",
        said("One", ""),
        said("Two ", " spc=\"0\""),
        said("words", " spc=\"300\" b=\"1\""),
    ));
    let (xml, lost) = boxed(blob);
    assert_eq!(lost, 0);
    let paragraphs: Vec<&str> = xml.split("<a:p>").skip(1).collect();
    assert!(
        paragraphs[0].contains(" marL=\"624078\" indent=\"-514350\""),
        "{xml}"
    );
    assert!(paragraphs[1].contains(" marL=\"0\" indent=\"0\""), "{xml}");
    // The spaced word is a run of its own; only its spacing is taken.
    let spaced = paragraphs[1].split("<a:r>").nth(2).unwrap();
    assert!(spaced.starts_with("<a:rPr spc=\"300\""), "{xml}");
    assert!(spaced.contains("<a:t>words</a:t>"), "{xml}");
    assert!(!spaced.contains("b=\"1\""), "{xml}");
    assert!(!paragraphs[0].contains("spc="), "{xml}");
}

#[test]
fn a_copy_of_other_words_is_left_alone() {
    let blob = copy(&format!(
        "<a:p><a:pPr marL=\"624078\"/>{}</a:p><a:p>{}</a:p>",
        said("Won", " spc=\"300\""),
        said("Two words", ""),
    ));
    let (xml, lost) = boxed(blob);
    assert_eq!(lost, 0);
    assert!(!xml.contains("624078") && !xml.contains("spc="), "{xml}");
}

#[test]
fn a_copy_that_cannot_be_read_is_reported() {
    let (xml, lost) = boxed(b"PK\x03\x04 not a package".to_vec());
    assert_eq!(lost, 1);
    assert!(xml.contains("Two words"), "{xml}");
}

#[test]
fn a_title_masters_own_colours_are_its_layouts() {
    let mut own = SCHEME;
    own[0] = 0x00AB_CDEF;
    let title = container(
        0,
        0x03EE,
        &[
            slide_atom(2, MASTER_ID, 0x1),
            drawing(&[], None),
            scheme_atom(own),
        ],
    );
    let slide = container(
        0,
        0x03EE,
        &[
            slide_atom(0, MASTER_ID + 1, 0x7),
            drawing(&[], None),
            scheme_atom(own),
        ],
    );
    let mut parts = Parts::default();
    parts.masters.push((4, MASTER_ID + 1));
    parts.slides.push((3, 256, Vec::new()));
    let mut made = Made::default();
    made.add(DOCUMENT, document(&parts));
    made.add(MASTER, main_master(&[], &[]));
    made.add(4, title);
    made.add(3, slide);
    let (deck, _) = read(&made.bytes()).unwrap();
    let theme = saved(deck, "/ppt/theme/themeOverride1.xml");
    assert!(theme.contains("ABCDEF"), "{theme}");
    let (deck, _) = read(&made.bytes()).unwrap();
    let layout = saved(deck, "/ppt/slideLayouts/_rels/slideLayout1.xml.rels");
    assert!(layout.contains("themeOverride1.xml"), "{layout}");
}
