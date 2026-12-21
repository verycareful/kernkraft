// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Colours from the ports of CodeMirror's legacy modes: a sample per language, with the
//! classes Kern Desktop showed for the same text.

use kernkraft_code::{highlight, Class, LEGACY_LANGUAGES};

fn classes(language: &str, source: &str) -> Vec<(String, Class)> {
    let units: Vec<u16> = source.encode_utf16().collect();
    highlight(language, source, 0, units.len())
        .into_iter()
        .map(|s| (String::from_utf16_lossy(&units[s.start..s.end]), s.class))
        .collect()
}

#[track_caller]
fn expect(language: &str, source: &str, want: &[(&str, Class)]) {
    let found = classes(language, source);
    for (text, class) in want {
        assert!(
            found.iter().any(|(t, c)| c == class && t == text),
            "{language}: {text:?} as {class:?} in {found:?}"
        );
    }
}

#[test]
fn brainfuck() {
    expect(
        "brainfuck",
        "+[->.<] add one\n",
        &[
            ("+", Class::Keyword),
            ("[", Class::Punctuation),
            (">", Class::Constant),
            ("add", Class::Comment),
        ],
    );
}

#[test]
fn pgp() {
    let source = "-----BEGIN PGP MESSAGE-----\nVersion: 1\n\nhQEMA+x=\n-----END PGP MESSAGE-----\n";
    expect(
        "pgp",
        source,
        &[
            ("-----BEGIN PGP MESSAGE-----", Class::Tag),
            ("Version:", Class::Constant),
            (" 1", Class::String),
            ("-----END PGP MESSAGE-----", Class::Tag),
        ],
    );
    expect(
        "pgp",
        "-----BEGIN A-----\n\nab\n-----END B-----\n",
        &[("-----END B-----", Class::Invalid)],
    );
}

#[test]
fn rpm() {
    expect(
        "rpm-spec",
        "# note\nName: kern\n%build\nmake %{?_smp_mflags} $RPM_BUILD_ROOT\n",
        &[
            ("# note", Class::Comment),
            ("Name:", Class::Heading),
            ("%build", Class::Constant),
            ("%{?_smp_mflags}", Class::Function),
            ("$RPM_BUILD_ROOT", Class::Function),
        ],
    );
    expect(
        "rpm-changes",
        "-------------------\nMon Jan  1 10:00:00 UTC 2026 - me@example.com\n",
        &[
            ("-------------------", Class::Tag),
            ("me@example.com", Class::String),
        ],
    );
}

#[test]
fn solr() {
    expect(
        "solr",
        "title:\"kern app\" AND year:2026\n",
        &[
            ("title", Class::Property),
            ("\"kern app\"", Class::String),
            ("AND", Class::Operator),
            ("2026", Class::Number),
        ],
    );
}

#[test]
fn spreadsheet() {
    expect(
        "spreadsheet",
        "=SUM(A1, \"x\")\n",
        &[
            ("SUM", Class::Keyword),
            ("\"x\"", Class::String),
            ("(", Class::Punctuation),
        ],
    );
}

#[test]
fn z80() {
    expect(
        "z80",
        "start:\n  ld a, 0ffh ; load\n  jp nz, start\n",
        &[
            ("ld", Class::Keyword),
            ("a", Class::Variable),
            ("0ffh", Class::Number),
            ("; load", Class::Comment),
            ("nz", Class::Variable),
        ],
    );
}

#[test]
fn every_mode_survives_odd_input() {
    let odd = "\u{feff}é😀\t\"unterminated\n[[[[ ((( '\\\n\r\n\n%{ $ \\\\ ]]]]\n";
    for id in LEGACY_LANGUAGES {
        let units = odd.encode_utf16().count();
        for s in highlight(id, odd, 0, units) {
            assert!(s.start < s.end && s.end <= units, "{id}: {s:?}");
        }
    }
}
