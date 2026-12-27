// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Pages written as a PDF, read and drawn again by kernkraft's own reader.

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::sync::Arc;

use common::{fill, grouped, rect, square, with_effect};
use kernkraft_fs::NoProgress;
use kernkraft_pdf::doc::{Document, OpenOptions};
use kernkraft_pdf::file::ReadLimits;
use kernkraft_pdf::render::{render_page, RenderOptions};
use kernkraft_scene::{
    write_pdf, Adjust, Bitmap, BlendMode, Cap, Compound, Crop, Dash, Effect, EndKind, EndSize,
    Face, Glyph, Join, Layer, LayerId, LineEnd, Paint, Painter, Path, PdfDocument, PdfLink,
    PdfObject, PdfPage, PdfTag, PdfTarget, Pixels, Rgba, Space, Step, Stops, Stroke, TextSpan,
    Transform,
};
use kernkraft_typeset::fonts::{FontRequest, FontSet};

const WIDTH: f64 = 200.0;
const HEIGHT: f64 = 150.0;
const RED: Rgba = Rgba::opaque(200, 30, 30);
const BLUE: Rgba = Rgba::opaque(20, 60, 200);

fn painter() -> Painter {
    Painter::cpu(1 << 24)
}

fn page(steps: Vec<Step>) -> PdfPage {
    PdfPage {
        width: WIDTH,
        height: HEIGHT,
        objects: vec![PdfObject {
            steps,
            place: Transform::default(),
            clip: None,
            tag: PdfTag::Text,
        }],
        links: Vec::new(),
        bookmark: None,
    }
}

fn written(pages: Vec<PdfPage>) -> (Vec<u8>, Document) {
    let document = PdfDocument {
        pages,
        title: Some("A deck".to_owned()),
        language: Some("en-GB".to_owned()),
    };
    let bytes = write_pdf(&document, &mut painter(), &NoProgress).unwrap();
    let options = OpenOptions {
        limits: ReadLimits {
            max_object_elements: 1 << 20,
            max_xref_entries: 1 << 20,
            max_object_stream_bytes: 1 << 26,
        },
        cached_objects: 64,
        cached_object_streams: 4,
        max_diagnostics: 100,
        memory_open_limit: 0,
    };
    let read = Document::from_bytes(bytes.clone(), &options, "").unwrap();
    (bytes, read)
}

fn text_of(document: &Document, number: u32) -> String {
    document.text_page(number, &NoProgress).unwrap().text()
}

fn face_of(fonts: &FontSet, family: &str) -> Arc<Face> {
    let chosen = fonts
        .choose(&FontRequest {
            family,
            bold: false,
            italic: false,
            text: "Kern",
            language: None,
        })
        .unwrap();
    fonts.face(chosen[0].1).unwrap()
}

/// `said` set letter by letter, each with its own span.
fn words(face: &Arc<Face>, said: &str, y: f64) -> Step {
    let (data, index) = face.program();
    let program = kernkraft_font::Program::parse(data, index).unwrap();
    let size = 16.0;
    // The bundled stand-in for Calibri is drawn on this em.
    let em = 2048.0;
    let mut x = 10.0;
    let glyphs = said
        .char_indices()
        .map(|(at, c)| {
            let id = program.glyph_by_unicode(c).unwrap();
            let glyph = Glyph {
                id,
                x,
                y,
                size,
                turn_about: None,
                text: TextSpan {
                    start: at as u32,
                    end: (at + c.len_utf8()) as u32,
                },
            };
            x += f64::from(program.advance(id).unwrap()) / em * size;
            glyph
        })
        .collect();
    Step::Glyphs {
        face: face.clone(),
        glyphs,
        text: said.into(),
        paint: Paint::Solid(Rgba::BLACK),
        transform: Transform::default(),
    }
}

#[test]
fn text_in_the_pdf_can_be_found() {
    let fonts = FontSet::new(Vec::new(), Arc::default());
    let face = face_of(&fonts, "Calibri");
    // One glyph that stands for two characters, and two that stand for one
    // cluster, as ligatures and conjuncts do.
    let Step::Glyphs { mut glyphs, .. } = words(&face, "xyz", 90.0) else {
        unreachable!()
    };
    let said = "fiab";
    glyphs[0].text = TextSpan { start: 0, end: 2 };
    glyphs[1].text = TextSpan { start: 2, end: 4 };
    glyphs[2].text = TextSpan { start: 2, end: 4 };
    let joined = Step::Glyphs {
        face: face.clone(),
        glyphs,
        text: said.into(),
        paint: Paint::Solid(Rgba::BLACK),
        transform: Transform::default(),
    };
    let (_, read) = written(vec![page(vec![words(&face, "Kern deck", 40.0), joined])]);
    let found = text_of(&read, 1);
    assert!(found.contains("Kern deck"), "{found:?}");
    assert!(found.contains("fiab"), "{found:?}");
}

#[test]
fn text_under_a_blur_can_still_be_found() {
    let fonts = FontSet::new(Vec::new(), Arc::default());
    let face = face_of(&fonts, "Calibri");
    let blurred = with_effect(
        vec![words(&face, "soft", 40.0)],
        Effect::Blur { radius: 2.0 },
    );
    let (_, read) = written(vec![page(vec![blurred])]);
    assert!(text_of(&read, 1).contains("soft"));
}

/// The directory of a copy of Carlito whose `fsType` forbids embedding.
fn restricted_font() -> (tempfile::TempDir, std::path::PathBuf) {
    let source = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../kernkraft-typeset/fonts/Carlito-Regular.ttf"
    );
    let mut data = std::fs::read(source).unwrap();
    let number = |d: &[u8], at: usize| u32::from_be_bytes(d[at..at + 4].try_into().unwrap());
    let tables = usize::from(u16::from_be_bytes([data[4], data[5]]));
    let os2 = (0..tables)
        .map(|t| 12 + t * 16)
        .find(|&at| &data[at..at + 4] == b"OS/2")
        .map(|at| number(&data, at + 8) as usize)
        .unwrap();
    data[os2 + 8..os2 + 10].copy_from_slice(&2u16.to_be_bytes());
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("restricted.ttf");
    std::fs::write(&path, data).unwrap();
    (dir, path)
}

#[test]
fn a_font_that_forbids_embedding_becomes_outlines() {
    let (_dir, path) = restricted_font();
    let list = kernkraft_font::FontList::index(&[path], &NoProgress).unwrap();
    let fonts = FontSet::new(Vec::new(), Arc::new(list));
    let face = face_of(&fonts, "Carlito");
    let (_, read) = written(vec![page(vec![words(&face, "Kern", 60.0)])]);
    assert_eq!(text_of(&read, 1).trim(), "");
    let drawn = render_page(&read, 1, &RenderOptions::default(), &NoProgress).unwrap();
    assert!(drawn.rgba.chunks(4).any(|p| p[0] < 128), "no letters drawn");
}

fn stops(from: Rgba, to: Rgba) -> Stops {
    Stops {
        list: vec![(0.0, from), (1.0, to)],
        space: Space::Srgb,
    }
}

/// One of everything PDF is asked to say.
fn everything() -> Vec<Step> {
    let see_through = Rgba { a: 40, ..BLUE };
    let picture = Arc::new(Bitmap {
        width: 2,
        height: 2,
        rgba: [
            [255, 0, 0, 255],
            [0, 255, 0, 255],
            [0, 0, 255, 255],
            [0, 0, 0, 128],
        ]
        .concat(),
    });
    let mut line = Path::new();
    line.move_to((10.0, 130.0));
    line.line_to((90.0, 130.0));
    let stroke = Stroke {
        width: 4.0,
        cap: Cap::Flat,
        join: Join::Round,
        dash: Dash::Solid,
        compound: Compound::Single,
        head: None,
        tail: Some(LineEnd {
            kind: EndKind::Triangle,
            width: EndSize::Medium,
            length: EndSize::Medium,
        }),
    };
    let dashed = Stroke {
        dash: Dash::Dash,
        tail: None,
        ..stroke.clone()
    };
    let mut second = Path::new();
    second.move_to((10.0, 142.0));
    second.line_to((90.0, 142.0));
    vec![
        square(0.0, 0.0, 250.0, Rgba::WHITE),
        square(5.0, 5.0, 30.0, RED),
        fill(
            Path::rect(rect(40.0, 5.0, 50.0, 30.0)),
            Paint::Linear {
                from: (40.0, 0.0),
                to: (90.0, 0.0),
                stops: stops(RED, see_through),
            },
        ),
        fill(
            Path::ellipse(rect(95.0, 5.0, 45.0, 30.0)),
            Paint::Radial {
                inner: rect(117.5, 20.0, 0.0, 0.0),
                outer: rect(95.0, 5.0, 45.0, 30.0),
                stops: stops(RED, BLUE),
            },
        ),
        fill(
            Path::rect(rect(145.0, 5.0, 50.0, 30.0)),
            Paint::Rect {
                inner: rect(165.0, 17.0, 10.0, 6.0),
                outer: rect(145.0, 5.0, 50.0, 30.0),
                stops: stops(RED, BLUE),
            },
        ),
        fill(
            Path::rect(rect(5.0, 40.0, 40.0, 30.0)),
            Paint::PathGradient {
                outline: Path::rect(rect(5.0, 40.0, 40.0, 30.0)),
                centre: (25.0, 55.0),
                stops: stops(RED, BLUE),
            },
        ),
        fill(
            Path::rect(rect(50.0, 40.0, 40.0, 30.0)),
            Paint::Pattern {
                rows: [0xF0, 0xF0, 0xF0, 0xF0, 0x0F, 0x0F, 0x0F, 0x0F],
                cell: 1.5,
                foreground: RED,
                background: Rgba::WHITE,
            },
        ),
        Step::Image {
            image: picture,
            placement: Transform {
                xx: 40.0,
                yy: 30.0,
                x0: 95.0,
                y0: 40.0,
                ..Transform::default()
            },
            crop: Crop::default(),
            adjust: Adjust::default(),
        },
        grouped(
            vec![
                square(145.0, 40.0, 30.0, RED),
                square(160.0, 50.0, 30.0, BLUE),
            ],
            0.5,
            BlendMode::Normal,
            None,
            Vec::new(),
        ),
        with_effect(
            vec![square(100.0, 85.0, 35.0, BLUE)],
            Effect::OuterShadow {
                blur: 3.0,
                distance: 8.0,
                direction: 45.0,
                colour: Rgba {
                    a: 160,
                    ..Rgba::BLACK
                },
                transform: Transform::default(),
            },
        ),
        Step::Stroke {
            path: line,
            paint: Paint::Solid(RED),
            stroke,
        },
        Step::Stroke {
            path: second,
            paint: Paint::Solid(BLUE),
            stroke: dashed,
        },
    ]
}

#[test]
fn the_pdf_drawn_matches_the_slide_drawn() {
    let steps = everything();
    let layer = Layer::new(LayerId(1), steps.clone()).unwrap();
    let mut pixels = Pixels::default();
    painter()
        .paint(
            &[layer],
            1.0,
            Some(rect(0.0, 0.0, WIDTH, HEIGHT)),
            &mut pixels,
            &NoProgress,
        )
        .unwrap();
    let (_, read) = written(vec![page(steps)]);
    let drawn = render_page(&read, 1, &RenderOptions::default(), &NoProgress).unwrap();
    assert_eq!((drawn.width, drawn.height), (pixels.width, pixels.height));
    let mut total = 0u64;
    let mut far = Vec::new();
    for (place, (a, b)) in pixels.data.chunks(4).zip(drawn.rgba.chunks(4)).enumerate() {
        let most = (0..3).map(|i| a[i].abs_diff(b[i])).max().unwrap();
        total += u64::from(most);
        // Edges are smoothed differently by the two.
        if most > 40 {
            far.push((place % 200, place / 200));
        }
    }
    let count = (pixels.data.len() / 4) as f64;
    let mean = total as f64 / count;
    assert!(mean < 2.5, "mean difference {mean}, far {far:?}");
    assert!(
        (far.len() as f64) < count * 0.01,
        "{} far: {far:?}",
        far.len()
    );
}

#[test]
fn the_outline_and_links_are_written() {
    let mut first = page(vec![square(0.0, 0.0, 10.0, RED)]);
    first.bookmark = Some("Opening".to_owned());
    first.links = vec![
        PdfLink {
            area: rect(10.0, 20.0, 30.0, 40.0),
            target: PdfTarget::Page(1),
        },
        PdfLink {
            area: rect(50.0, 20.0, 30.0, 40.0),
            target: PdfTarget::Address("https://example.org/a?b=1".to_owned()),
        },
    ];
    let mut second = page(vec![square(0.0, 0.0, 10.0, BLUE)]);
    second.objects[0].tag = PdfTag::Figure("A blue square".to_owned());
    second.bookmark = Some("Close".to_owned());
    let (bytes, read) = written(vec![first, second]);
    let outline = read.outline().unwrap();
    let titles: Vec<&str> = outline.iter().map(|i| i.title.text.as_str()).collect();
    assert_eq!(titles, ["Opening", "Close"]);
    assert_eq!(read.links(1).unwrap().len(), 2);
    assert!(bytes.starts_with(b"%PDF-"));
}

#[test]
fn a_page_is_painted_as_its_steps_are() {
    let steps = everything();
    let layer = Layer::new(LayerId(1), steps.clone()).unwrap();
    let mut pixels = Pixels::default();
    painter()
        .paint(
            &[layer],
            2.0,
            Some(rect(0.0, 0.0, WIDTH, HEIGHT)),
            &mut pixels,
            &NoProgress,
        )
        .unwrap();
    let drawn = painter()
        .paint_page(&page(steps), 2.0, &NoProgress)
        .unwrap();
    assert_eq!((drawn.width, drawn.height), (pixels.width, pixels.height));
    let apart = pixels
        .data
        .iter()
        .zip(&drawn.data)
        .filter(|(a, b)| a.abs_diff(**b) > 2)
        .count();
    assert_eq!(apart, 0);
}
