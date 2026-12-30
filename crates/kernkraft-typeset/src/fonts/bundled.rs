// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! The fonts compiled into the crate, and the Microsoft families they stand
//! in for.

/// A bundled family: regular, bold, italic and bold italic, in that order.
struct Family {
    name: &'static str,
    faces: [&'static [u8]; 4],
}

macro_rules! family {
    ($name:literal, $file:literal) => {
        Family {
            name: $name,
            faces: [
                include_bytes!(concat!("../../fonts/", $file, "-Regular.ttf")),
                include_bytes!(concat!("../../fonts/", $file, "-Bold.ttf")),
                include_bytes!(concat!("../../fonts/", $file, "-Italic.ttf")),
                include_bytes!(concat!("../../fonts/", $file, "-BoldItalic.ttf")),
            ],
        }
    };
}

/// The bundled font with an OpenType `MATH` table. It has one style, which
/// serves them all: mathematics takes its bold and italic letters from the
/// Mathematical Alphanumeric Symbols.
const MATHS: &[u8] = include_bytes!("../../fonts/STIXTwoMath-Regular.ttf");

/// The name of the maths font.
const MATHS_FAMILY: &str = "STIX Two Math";

/// The Microsoft family the maths font stands in for.
const CAMBRIA_MATH: &str = "Cambria Math";

static FAMILIES: [Family; 6] = [
    family!("Liberation Sans", "LiberationSans"),
    family!("Liberation Serif", "LiberationSerif"),
    family!("Liberation Mono", "LiberationMono"),
    family!("Carlito", "Carlito"),
    family!("Caladea", "Caladea"),
    Family {
        name: MATHS_FAMILY,
        faces: [MATHS; 4],
    },
];

/// The Microsoft families a bundled one has the letter widths of.
const SAME_WIDTHS: [(&str, &str); 5] = [
    ("Calibri", "Carlito"),
    ("Cambria", "Caladea"),
    ("Arial", "Liberation Sans"),
    ("Times New Roman", "Liberation Serif"),
    ("Courier New", "Liberation Mono"),
];

fn style(bold: bool, italic: bool) -> usize {
    usize::from(bold) | usize::from(italic) << 1
}

/// The bundled face of `family`.
pub(super) fn face(family: &str, bold: bool, italic: bool) -> Option<&'static [u8]> {
    FAMILIES
        .iter()
        .find(|f| f.name.eq_ignore_ascii_case(family))
        .map(|f| f.faces[style(bold, italic)])
}

/// The bundled face with the letter widths of `family`.
pub(super) fn same_widths(family: &str, bold: bool, italic: bool) -> Option<&'static [u8]> {
    SAME_WIDTHS
        .iter()
        .find(|(of, _)| of.eq_ignore_ascii_case(family))
        .and_then(|(_, by)| face(by, bold, italic))
}

/// The bundled face closest to `Cambria Math` or to a variant of one of
/// those families, such as `Calibri Light`: its widths are near, not the same. A light family has no
/// bold face; PowerPoint thickens its letters and keeps their widths, so its
/// bold takes the regular face. A heavy one is bold to begin with.
pub(super) fn related(family: &str, bold: bool, italic: bool) -> Option<&'static [u8]> {
    if family.eq_ignore_ascii_case(CAMBRIA_MATH) {
        return face(MATHS_FAMILY, bold, italic);
    }
    let lower = family.to_lowercase();
    SAME_WIDTHS
        .iter()
        .find(|(of, _)| {
            lower
                .strip_prefix(&of.to_lowercase())
                .is_some_and(|rest| rest.starts_with(' '))
        })
        .and_then(|(_, by)| {
            let bold = (bold && !lower.ends_with(" light")) || heavy(family);
            face(by, bold, italic)
        })
}

/// Whether the family's name says it is heavier than bold, as `Arial Black`
/// does: its stand-in is then a bold face, whatever the text asks.
pub(super) fn heavy(family: &str) -> bool {
    let lower = family.to_lowercase();
    lower.ends_with(" black") || lower.ends_with(" heavy")
}

/// Every bundled face of a style.
pub(super) fn all(bold: bool, italic: bool) -> impl Iterator<Item = &'static [u8]> {
    FAMILIES.iter().map(move |f| f.faces[style(bold, italic)])
}
