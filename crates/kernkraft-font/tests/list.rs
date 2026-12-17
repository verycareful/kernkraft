// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! The font list: indexing files, and choosing faces from it.
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::path::{Path, PathBuf};

use common::sfnt::{self, Glyph, SfntSpec};
use common::{Cs, Type1Spec};
use kernkraft_font::{FontError, FontList, Query};
use kernkraft_fs::{NoProgress, Progress};

struct Face {
    family: &'static str,
    weight: u16,
    italic: bool,
    mono: bool,
    chars: &'static [char],
}

fn font(f: &Face) -> Vec<u8> {
    let unicode = f
        .chars
        .iter()
        .enumerate()
        .map(|(i, &c)| (c as u16, i as u16 + 1))
        .collect();
    let glyphs = std::iter::once(Glyph {
        name: ".notdef",
        advance: 500,
        contours: vec![],
    })
    .chain(f.chars.iter().map(|_| Glyph {
        name: "g",
        advance: 500,
        contours: sfnt::triangle(),
    }))
    .collect();
    sfnt::build(&SfntSpec {
        family: f.family,
        weight: f.weight,
        italic: f.italic,
        fixed_pitch: f.mono,
        unicode,
        ..SfntSpec::new(glyphs)
    })
}

fn write(dir: &Path, name: &str, bytes: &[u8]) -> PathBuf {
    let p = dir.join(name);
    std::fs::write(&p, bytes).unwrap();
    p
}

fn query<'a>(families: &'a [&'a str], weight: u16, italic: bool) -> Query<'a> {
    Query {
        families,
        weight,
        italic,
        ..Query::default()
    }
}

fn names(faces: &[&kernkraft_font::FaceInfo]) -> Vec<(String, u16, bool)> {
    faces
        .iter()
        .map(|f| (f.families[0].clone(), f.weight, f.italic))
        .collect()
}

#[test]
fn a_face_is_indexed_by_name_style_pitch_and_coverage() {
    let dir = tempfile::tempdir().unwrap();
    let p = write(
        dir.path(),
        "a.ttf",
        &font(&Face {
            family: "Test Mono",
            weight: 700,
            italic: true,
            mono: true,
            chars: &['A', 'B', ' '],
        }),
    );
    let list = FontList::index(std::slice::from_ref(&p), &NoProgress).unwrap();
    assert!(list.skipped().is_empty());
    let [face] = list.faces() else {
        panic!("one face expected")
    };
    assert_eq!(face.path, p);
    assert_eq!(face.index, 0);
    assert_eq!(face.families, vec!["Test Mono".to_string()]);
    assert_eq!(face.full_name.as_deref(), Some("Test Sans Regular"));
    assert_eq!(face.postscript_name.as_deref(), Some("TestSans-Regular"));
    assert_eq!(
        (face.weight, face.width, face.italic, face.monospaced),
        (700, 5, true, true)
    );
    // U+0020 and U+0041..=U+0042.
    assert_eq!(
        face.coverage.as_ref().unwrap().ranges(),
        &[(0x20, 0x20), (0x41, 0x42)]
    );
    assert!(face.covers('A') && face.covers(' ') && !face.covers('C'));
}

#[test]
fn the_glyph_tables_are_never_read() {
    let dir = tempfile::tempdir().unwrap();
    let mut bytes = font(&Face {
        family: "Solid",
        weight: 400,
        italic: false,
        mono: false,
        chars: &['A'],
    });
    let (off, len) = sfnt::table(&bytes, b"glyf").unwrap();
    bytes[off..off + len].fill(0xFF);
    let (off, len) = sfnt::table(&bytes, b"hmtx").unwrap();
    bytes[off..off + len].fill(0xFF);
    let p = write(dir.path(), "a.ttf", &bytes);
    let list = FontList::index(&[p], &NoProgress).unwrap();
    assert_eq!(list.faces().len(), 1);
    assert!(list.skipped().is_empty());
}

#[test]
fn a_collection_gives_one_face_per_font() {
    let dir = tempfile::tempdir().unwrap();
    let a = font(&Face {
        family: "Duo One",
        weight: 400,
        italic: false,
        mono: false,
        chars: &['A'],
    });
    let b = font(&Face {
        family: "Duo Two",
        weight: 700,
        italic: false,
        mono: false,
        chars: &['B'],
    });
    let p = write(dir.path(), "duo.ttc", &sfnt::collection(&[a, b]));
    let list = FontList::index(&[p], &NoProgress).unwrap();
    let got: Vec<(u32, &str, u16)> = list
        .faces()
        .iter()
        .map(|f| (f.index, f.families[0].as_str(), f.weight))
        .collect();
    assert_eq!(got, vec![(0, "Duo One", 400), (1, "Duo Two", 700)]);
    assert!(list.faces()[0].covers('A') && !list.faces()[0].covers('B'));
    assert!(list.faces()[1].covers('B'));
}

#[test]
fn files_that_cannot_be_indexed_are_listed_with_their_reason() {
    let dir = tempfile::tempdir().unwrap();
    let good = write(
        dir.path(),
        "good.ttf",
        &font(&Face {
            family: "Good",
            weight: 400,
            italic: false,
            mono: false,
            chars: &['A'],
        }),
    );
    let text = write(dir.path(), "notes.txt", b"hello there");
    let empty = write(dir.path(), "empty.ttf", b"");
    let missing = dir.path().join("missing.ttf");
    let folder = dir.path().join("folder");
    std::fs::create_dir(&folder).unwrap();
    let full = font(&Face {
        family: "Cut",
        weight: 400,
        italic: false,
        mono: false,
        chars: &['A'],
    });
    let cut = write(dir.path(), "cut.ttf", &full[..40]);
    // A name table whose length runs past the end of the file.
    let mut long = full.clone();
    let at = (0..u16::from_be_bytes([long[4], long[5]]) as usize)
        .map(|i| 12 + i * 16)
        .find(|&r| &long[r..r + 4] == b"name")
        .unwrap();
    long[at + 12..at + 16].copy_from_slice(&u32::MAX.to_be_bytes());
    let past = write(dir.path(), "past.ttf", &long);

    let list = FontList::index(
        &[
            good,
            text.clone(),
            empty.clone(),
            missing.clone(),
            folder.clone(),
            cut.clone(),
            past.clone(),
        ],
        &NoProgress,
    )
    .unwrap();
    assert_eq!(list.faces().len(), 1);
    let why = |p: &PathBuf| {
        list.skipped()
            .iter()
            .find(|s| &s.path == p)
            .map(|s| s.error.clone())
            .unwrap()
    };
    assert_eq!(why(&text), FontError::UnknownFormat);
    assert_eq!(why(&empty), FontError::UnknownFormat);
    assert_eq!(why(&folder), FontError::UnknownFormat);
    assert_eq!(
        why(&missing),
        FontError::Io {
            kind: std::io::ErrorKind::NotFound
        }
    );
    assert!(matches!(why(&cut), FontError::Sfnt(_)));
    assert_eq!(
        why(&past),
        FontError::Sfnt("a table runs past the end of the file")
    );
    assert_eq!(list.skipped().len(), 6);
}

#[test]
fn the_same_files_give_the_same_list_in_any_order() {
    let dir = tempfile::tempdir().unwrap();
    let mut paths = Vec::new();
    for (i, family) in ["Aa", "Bb", "Cc"].into_iter().enumerate() {
        paths.push(write(
            dir.path(),
            &format!("{i}.ttf"),
            &font(&Face {
                family,
                weight: 400,
                italic: false,
                mono: false,
                chars: &['A'],
            }),
        ));
    }
    let forward = FontList::index(&paths, &NoProgress).unwrap();
    paths.reverse();
    let backward = FontList::index(&paths, &NoProgress).unwrap();
    assert_eq!(forward, backward);
}

#[test]
fn each_list_made_has_its_own_id_and_a_clone_keeps_it() {
    let dir = tempfile::tempdir().unwrap();
    let path = write(
        dir.path(),
        "a.ttf",
        &font(&Face {
            family: "Aa",
            weight: 400,
            italic: false,
            mono: false,
            chars: &['A'],
        }),
    );
    let first = FontList::index(std::slice::from_ref(&path), &NoProgress).unwrap();
    let second = FontList::index(&[path], &NoProgress).unwrap();
    assert_eq!(first, second);
    assert_ne!(first.id(), second.id());
    assert_ne!(FontList::default().id(), FontList::default().id());
    assert_eq!(first.clone().id(), first.id());
}

struct Cancelled;
impl Progress for Cancelled {
    fn report(&self, _: u64, _: u64, _: &str) {}
    fn is_cancelled(&self) -> bool {
        true
    }
}

#[test]
fn a_cancel_stops_the_indexing() {
    let dir = tempfile::tempdir().unwrap();
    let p = write(
        dir.path(),
        "a.ttf",
        &font(&Face {
            family: "A",
            weight: 400,
            italic: false,
            mono: false,
            chars: &['A'],
        }),
    );
    assert_eq!(FontList::index(&[p], &Cancelled), Err(FontError::Cancelled));
}

fn family_set(dir: &Path) -> FontList {
    let faces = [
        (
            "sans-400.ttf",
            Face {
                family: "Test Sans",
                weight: 400,
                italic: false,
                mono: false,
                chars: &['A', 'B'],
            },
        ),
        (
            "sans-700.ttf",
            Face {
                family: "Test Sans",
                weight: 700,
                italic: false,
                mono: false,
                chars: &['A', 'B'],
            },
        ),
        (
            "sans-300.ttf",
            Face {
                family: "Test Sans",
                weight: 300,
                italic: false,
                mono: false,
                chars: &['A', 'B'],
            },
        ),
        (
            "sans-400i.ttf",
            Face {
                family: "Test Sans",
                weight: 400,
                italic: true,
                mono: false,
                chars: &['A', 'B'],
            },
        ),
        (
            "serif-400.ttf",
            Face {
                family: "Other Serif",
                weight: 400,
                italic: false,
                mono: false,
                chars: &['A', 'Z'],
            },
        ),
    ];
    let paths: Vec<PathBuf> = faces.iter().map(|(n, f)| write(dir, n, &font(f))).collect();
    FontList::index(&paths, &NoProgress).unwrap()
}

#[test]
fn best_follows_the_weight_search_order_within_a_family() {
    let dir = tempfile::tempdir().unwrap();
    let list = family_set(dir.path());
    let fam = ["Test Sans"];
    let pick = |w: u16, italic: bool| {
        let f = list.best(&query(&fam, w, italic)).unwrap();
        (f.weight, f.italic)
    };
    // Faces: 300, 400, 700 upright; 400 italic.
    assert_eq!(pick(400, false), (400, false));
    assert_eq!(pick(700, false), (700, false));
    assert_eq!(pick(300, false), (300, false));
    // Between 400 and 500 with no 500: 500 and up first (none up to 500), then
    // lighter descending: 400.
    assert_eq!(pick(500, false), (400, false));
    // Above 500: heavier first: 600 is wanted, 700 is the first heavier.
    assert_eq!(pick(600, false), (700, false));
    assert_eq!(pick(900, false), (700, false));
    // Below 400: lighter descending, then heavier: 350 -> 300.
    assert_eq!(pick(350, false), (300, false));
    assert_eq!(pick(100, false), (300, false));
    // Slant is chosen before weight: the italic face wins even when its
    // weight is farther.
    assert_eq!(pick(700, true), (400, true));
}

#[test]
fn family_names_compare_without_case_and_in_order() {
    let dir = tempfile::tempdir().unwrap();
    let list = family_set(dir.path());
    assert_eq!(
        list.best(&query(&["test sans"], 400, false))
            .unwrap()
            .families[0],
        "Test Sans"
    );
    assert_eq!(
        list.best(&query(&["TEST SANS"], 400, false))
            .unwrap()
            .families[0],
        "Test Sans"
    );
    assert_eq!(
        list.best(&query(&["Missing", "Other Serif", "Test Sans"], 400, false))
            .unwrap()
            .families[0],
        "Other Serif"
    );
    assert!(list.best(&query(&["Missing"], 400, false)).is_none());
    assert!(list.best(&query(&[], 400, false)).is_none());
}

#[test]
fn by_family_lists_each_family_closest_style_first_without_repeats() {
    let dir = tempfile::tempdir().unwrap();
    let list = family_set(dir.path());
    let got = names(&list.by_family(&query(
        &["Test Sans", "Other Serif", "test sans"],
        700,
        false,
    )));
    assert_eq!(
        got,
        vec![
            ("Test Sans".to_string(), 700, false),
            // 700 wanted, upright: then heavier (none), lighter descending.
            ("Test Sans".to_string(), 400, false),
            ("Test Sans".to_string(), 300, false),
            ("Test Sans".to_string(), 400, true),
            ("Other Serif".to_string(), 400, false),
        ]
    );
}

#[test]
fn covering_prefers_the_asked_families_then_any_face() {
    let dir = tempfile::tempdir().unwrap();
    let list = family_set(dir.path());
    let fam = ["Test Sans"];
    let q = query(&fam, 400, false);
    // 'A' is in Test Sans.
    assert_eq!(list.covering('A', &q).unwrap().families[0], "Test Sans");
    // 'Z' is only in Other Serif: found by falling back to the whole list.
    assert_eq!(list.covering('Z', &q).unwrap().families[0], "Other Serif");
    // Nothing has 'Q'.
    assert!(list.covering('Q', &q).is_none());
    // Asking for Other Serif first gives it for 'A' too, which it also has.
    let serif = ["Other Serif", "Test Sans"];
    assert_eq!(
        list.covering('A', &query(&serif, 400, false))
            .unwrap()
            .families[0],
        "Other Serif"
    );
    assert_eq!(
        list.covering('B', &query(&serif, 400, false))
            .unwrap()
            .families[0],
        "Test Sans"
    );
}

#[test]
fn covering_all_wants_one_face_with_every_character() {
    let dir = tempfile::tempdir().unwrap();
    let list = family_set(dir.path());
    let fam = ["Test Sans"];
    let q = query(&fam, 400, false);
    // 'Z' is only in Other Serif, which also has 'A': the families asked for
    // do not keep it out.
    assert_eq!(
        list.covering_all("AZ", &q).unwrap().families[0],
        "Other Serif"
    );
    // 'B' is only in Test Sans, so no face has 'B' and 'Z'.
    assert!(list.covering_all("BZ", &q).is_none());
}

#[test]
fn covering_most_takes_the_face_with_the_most_of_the_characters() {
    let dir = tempfile::tempdir().unwrap();
    let list = family_set(dir.path());
    let fam = ["Test Sans"];
    let q = query(&fam, 400, false);
    // Other Serif has 'A' and 'Z', Test Sans 'A' and 'B': two of the three
    // characters beat one, whatever families are asked for.
    assert_eq!(
        list.covering_most(&['A', 'Z', 'Q'], &q).unwrap().families[0],
        "Other Serif"
    );
}

#[test]
fn covering_most_breaks_a_tie_by_the_closest_style() {
    let dir = tempfile::tempdir().unwrap();
    let list = family_set(dir.path());
    let fam: [&str; 0] = [];
    // Every face of Test Sans has 'B': the wanted weight and slant decide.
    let bold = list
        .covering_most(&['B'], &query(&fam, 700, false))
        .unwrap();
    assert_eq!((bold.weight, bold.italic), (700, false));
    let italic = list.covering_most(&['B'], &query(&fam, 400, true)).unwrap();
    assert_eq!((italic.weight, italic.italic), (400, true));
}

#[test]
fn covering_most_takes_no_face_that_has_none_of_the_characters() {
    let dir = tempfile::tempdir().unwrap();
    let list = family_set(dir.path());
    let fam = ["Test Sans"];
    let q = query(&fam, 400, false);
    assert!(list.covering_most(&['Q'], &q).is_none());
    assert!(list.covering_most(&[], &q).is_none());
}

#[test]
fn a_type_1_file_is_listed_by_name_with_no_coverage() {
    let dir = tempfile::tempdir().unwrap();
    let spec = Type1Spec::new(vec![(
        ".notdef",
        Cs::new().with(&[0, 250], "hsbw").op("endchar"),
    )]);
    let p = write(dir.path(), "t1.pfa", &spec.hex());
    let list = FontList::index(&[p], &NoProgress).unwrap();
    let [face] = list.faces() else {
        panic!("one face expected")
    };
    assert_eq!(face.families, vec!["Test".to_string()]);
    assert_eq!(face.postscript_name.as_deref(), Some("TestFont"));
    assert!(face.italic, "ItalicAngle -12");
    assert!(face.monospaced);
    assert!(face.coverage.is_none());
    assert!(!face.covers('A'));
    // Found by family, never by coverage.
    assert!(list.best(&query(&["Test"], 400, false)).is_some());
    assert!(list.covering('A', &query(&["Test"], 400, false)).is_none());
}

// Named instances of a variable font (`fvar`, OpenType 1.9).

use common::sfnt::{Instance, Variable};
use kernkraft_font::Variations;

const BOLD_NAME: u16 = 256;
const BLACK_NAME: u16 = 257;
const BLACK_POSTSCRIPT_NAME: u16 = 258;

/// "Test Sans" with a weight axis from 400 to 900 and the named instances
/// Bold (700, no PostScript name) and Black (900, PostScript name
/// `Test-Black-PS`), and a glyph for `A`.
fn weight_font() -> Vec<u8> {
    axis_font(
        *b"wght",
        (400, 400, 900),
        &[
            (BOLD_NAME, 700, None),
            (BLACK_NAME, 900, Some(BLACK_POSTSCRIPT_NAME)),
        ],
    )
}

fn axis_font(
    tag: [u8; 4],
    range: (i32, i32, i32),
    instances: &[(u16, i32, Option<u16>)],
) -> Vec<u8> {
    let mut spec = SfntSpec::new(vec![
        Glyph {
            name: ".notdef",
            advance: 500,
            contours: vec![],
        },
        Glyph {
            name: "A",
            advance: 500,
            contours: sfnt::triangle(),
        },
    ]);
    spec.unicode = vec![('A' as u16, 1)];
    spec.extra_names = vec![
        (BOLD_NAME, "Bold"),
        (BLACK_NAME, "Black"),
        (BLACK_POSTSCRIPT_NAME, "Test-Black-PS"),
    ];
    spec.variable = Some(Variable {
        tag,
        min: range.0,
        default: range.1,
        max: range.2,
        moves: vec![],
        instances: instances
            .iter()
            .map(|&(name_id, value, postscript_name_id)| Instance {
                name_id,
                value,
                postscript_name_id,
            })
            .collect(),
    });
    sfnt::build(&spec)
}

#[test]
fn a_variable_font_is_its_default_face_and_one_face_per_named_instance() {
    let dir = tempfile::tempdir().unwrap();
    let path = write(dir.path(), "v.ttf", &weight_font());
    let list = FontList::index(std::slice::from_ref(&path), &NoProgress).unwrap();
    let faces = list.faces();
    assert_eq!(faces.len(), 3, "{faces:?}");
    // The default face is the font as it was always indexed.
    assert!(faces[0].instance.is_none());
    assert_eq!(faces[0].weight, 400);
    assert_eq!(
        faces[0].postscript_name.as_deref(),
        Some("TestSans-Regular")
    );
    // Then the instances, in the order of the `fvar` table.
    let bold = faces[1].instance.as_ref().unwrap();
    assert_eq!((bold.number, bold.subfamily.as_str()), (0, "Bold"));
    assert_eq!(bold.variations(), Variations::new().with(*b"wght", 700.0));
    let black = faces[2].instance.as_ref().unwrap();
    assert_eq!((black.number, black.subfamily.as_str()), (1, "Black"));
    for face in faces {
        assert_eq!(face.path, path);
        assert_eq!(face.index, 0);
        assert_eq!(face.families, vec!["Test Sans".to_string()]);
        assert!(face.covers('A'));
    }
}

#[test]
fn an_instance_has_the_weight_of_its_wght_value_and_a_postscript_name() {
    let dir = tempfile::tempdir().unwrap();
    let path = write(dir.path(), "v.ttf", &weight_font());
    let list = FontList::index(&[path], &NoProgress).unwrap();
    let faces = list.faces();
    assert_eq!((faces[1].weight, faces[2].weight), (700, 900));
    // The prefix and the subfamily name by Adobe TN 5902, or the name the
    // font gives the instance.
    assert_eq!(faces[1].postscript_name.as_deref(), Some("TestSans-Bold"));
    assert_eq!(faces[2].postscript_name.as_deref(), Some("Test-Black-PS"));
    assert_eq!(faces[1].full_name.as_deref(), Some("Test Sans Bold"));
}

#[test]
fn a_wanted_weight_is_matched_on_the_wght_axis_of_a_variable_font() {
    let dir = tempfile::tempdir().unwrap();
    let path = write(dir.path(), "v.ttf", &weight_font());
    let list = FontList::index(&[path], &NoProgress).unwrap();
    let families = ["Test Sans"];
    let best = |weight: u16| {
        let face = list.best(&query(&families, weight, false)).unwrap();
        (face.weight, face.instance.as_ref().map(|i| i.number))
    };
    assert_eq!(best(400), (400, None));
    assert_eq!(best(700), (700, Some(0)));
    assert_eq!(best(900), (900, Some(1)));
    // 800 is between the two: heavier first, as for any list of faces.
    assert_eq!(best(800), (900, Some(1)));
    // Every face of the family appears once, the closest first.
    let order = list.by_family(&query(&families, 700, false));
    assert_eq!(
        names(&order).iter().map(|n| n.1).collect::<Vec<_>>(),
        [700, 900, 400]
    );
}

#[test]
fn a_static_font_has_no_instance() {
    let dir = tempfile::tempdir().unwrap();
    let p = write(
        dir.path(),
        "s.ttf",
        &font(&Face {
            family: "Plain",
            weight: 400,
            italic: false,
            mono: false,
            chars: &['A'],
        }),
    );
    let list = FontList::index(&[p], &NoProgress).unwrap();
    assert!(list.faces().iter().all(|f| f.instance.is_none()));
}

#[test]
fn an_italic_axis_makes_its_instances_italic_and_a_width_axis_sets_their_width() {
    let dir = tempfile::tempdir().unwrap();
    let ital = write(
        dir.path(),
        "i.ttf",
        &axis_font(*b"ital", (0, 0, 1), &[(BOLD_NAME, 1, None)]),
    );
    let wdth = write(
        dir.path(),
        "w.ttf",
        &axis_font(
            *b"wdth",
            (50, 100, 200),
            &[(BOLD_NAME, 75, None), (BLACK_NAME, 200, None)],
        ),
    );
    let list = FontList::index(&[ital.clone(), wdth.clone()], &NoProgress).unwrap();
    let of = |path: &PathBuf| -> Vec<&kernkraft_font::FaceInfo> {
        list.faces().iter().filter(|f| &f.path == path).collect()
    };
    let i = of(&ital);
    assert!(!i[0].italic && i[1].italic);
    let w = of(&wdth);
    // 75 percent is class 3 (condensed in the OS/2 table) and 200 is 9.
    assert_eq!((w[0].width, w[1].width, w[2].width), (5, 3, 9));
}

#[test]
fn a_face_is_indexed_with_its_code_page_range() {
    let dir = tempfile::tempdir().unwrap();
    // Bits 18 (Chinese, simplified) and 20 (Chinese, traditional).
    let range = 1 << 18 | 1 << 20;
    let glyphs = vec![Glyph {
        name: ".notdef",
        advance: 500,
        contours: vec![],
    }];
    let bytes = sfnt::build(&SfntSpec {
        code_pages: range,
        ..SfntSpec::new(glyphs)
    });
    let path = write(dir.path(), "a.ttf", &bytes);
    let list = FontList::index(&[path], &NoProgress).unwrap();
    assert_eq!(list.faces()[0].code_page_range, range);
}

#[test]
fn in_style_order_lists_every_face_closest_style_first() {
    let dir = tempfile::tempdir().unwrap();
    let list = family_set(dir.path());
    let all = list.in_style_order(&query(&[], 700, false));
    assert_eq!(all.len(), list.faces().len());
    // Upright before italic, then by the weight search for 700.
    let slants: Vec<bool> = all.iter().map(|face| face.italic).collect();
    let mut sorted = slants.clone();
    sorted.sort_unstable();
    assert_eq!(slants, sorted);
    assert_eq!(all[0].weight, 700);
}
