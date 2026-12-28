// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Reading a macro project out of a compound file.

#![allow(clippy::unwrap_used)]

mod support;

#[path = "support/project_file.rs"]
mod project_file;

use kernkraft_opc::Limits;
use kernkraft_vba::{run, Control, ModuleKind, Project, VbaError};
use project_file::{file, file_in};
use support::Recorder;

#[test]
fn a_project_reads_and_runs() {
    let long = format!(
        "Attribute VB_Name = \"Module1\"\r\nSub Main()\r\n{}    Debug.Print n; \"\u{e9}\"\r\nEnd Sub\r\n",
        "    n = n + 1\r\n".repeat(400)
    );
    let mut modules = vec![
        ("Module1", true, ""),
        ("Score", false, "Attribute VB_Name = \"Score\"\r\n"),
        ("Slide1", false, ""),
    ];
    let mut data = file(&modules);
    let project = Project::read(data, &Limits::default()).unwrap();
    assert_eq!(project.name, "Quiz");
    assert_eq!(project.references, ["stdole"]);
    let kinds: Vec<(&str, ModuleKind)> = project
        .modules
        .iter()
        .map(|m| (m.name.as_str(), m.kind))
        .collect();
    assert_eq!(
        kinds,
        [
            ("Module1", ModuleKind::Standard),
            ("Score", ModuleKind::Class),
            ("Slide1", ModuleKind::Document)
        ]
    );
    modules[0].2 = &long;
    data = file(&modules);
    let mut project = Project::read(data, &Limits::default()).unwrap();
    // The writer stored UTF-8 bytes, which read as Windows-1252.
    assert_eq!(
        project.modules[0].source,
        long.replace('\u{e9}', "\u{c3}\u{a9}")
    );
    project.modules[0].source = long;
    let mut host = Recorder::default();
    run(&project, "Main", &mut host, &Control::new()).unwrap();
    assert_eq!(host.printed, [" 400 \u{e9}"]);
}

fn printing(literal: &[u8]) -> Vec<u8> {
    let mut source = b"Sub Main()\r\n    Debug.Print \"".to_vec();
    source.extend_from_slice(literal);
    source.extend_from_slice(b"\"\r\nEnd Sub\r\n");
    source
}

#[test]
fn a_project_in_a_windows_code_page_reads_and_runs() {
    // Bytes and characters from the tables Microsoft publishes for each code
    // page (unicode.org/Public/MAPPINGS/VENDORS/MICSFT/WindowsBestFit).
    let cases: [(u16, &[u8], &str); 14] = [
        (874, b"\xA1\xA2", "\u{e01}\u{e02}"),
        (932, b"\x82\xA0\x93\xFA", "\u{3042}\u{65e5}"),
        (936, b"\xD6\xD0\xCE\xC4", "\u{4e2d}\u{6587}"),
        (949, b"\xC7\xD1\xB1\xDB", "\u{d55c}\u{ae00}"),
        (950, b"\xA4\xA4\xA4\xE5", "\u{4e2d}\u{6587}"),
        (1250, b"\x8A\xB9", "\u{160}\u{105}"),
        (1251, b"\xC0\xE1\xA8", "\u{410}\u{431}\u{401}"),
        (1252, b"\x80\xE9", "\u{20ac}\u{e9}"),
        (1253, b"\xC1\xE2", "\u{391}\u{3b2}"),
        (1254, b"\xD0\xFD", "\u{11e}\u{131}"),
        (1255, b"\xE0\xE1", "\u{5d0}\u{5d1}"),
        (1256, b"\xC7\xC8", "\u{627}\u{628}"),
        (1257, b"\xE0\xF0", "\u{105}\u{161}"),
        (1258, b"\xD0\xF5", "\u{110}\u{1a1}"),
    ];
    for (code_page, bytes, text) in cases {
        let source = printing(bytes);
        let data = file_in(code_page, &[("Module1", true, &source)]);
        let project = Project::read(data, &Limits::default())
            .unwrap_or_else(|e| panic!("code page {code_page}: {e}"));
        let mut host = Recorder::default();
        run(&project, "Main", &mut host, &Control::new()).unwrap();
        assert_eq!(host.printed, [text], "code page {code_page}");
    }
}

#[test]
fn text_that_does_not_fit_its_code_page_is_an_error() {
    // A lead byte with nothing after it, and a byte 1253 gives no character.
    let cases: [(u16, &[u8]); 3] = [(932, b"\x82"), (1253, b"\xD2"), (65_001, b"\xC3")];
    for (code_page, bytes) in cases {
        let source = printing(bytes);
        let data = file_in(code_page, &[("Module1", true, &source)]);
        let refused = Project::read(data, &Limits::default()).unwrap_err();
        assert!(
            refused.to_string().contains(&code_page.to_string()),
            "code page {code_page}: {refused}"
        );
    }
    // A code page nothing here reads is named, unless the text is plain ASCII.
    let source = printing(b"\xE9");
    let data = file_in(708, &[("Module1", true, &source)]);
    let refused = Project::read(data, &Limits::default()).unwrap_err();
    assert!(refused.to_string().contains("708"), "{refused}");
    let source = printing(b"plain");
    let data = file_in(708, &[("Module1", true, &source)]);
    assert!(Project::read(data, &Limits::default()).is_ok());
}

#[test]
fn a_damaged_project_is_an_error() {
    let good = file(&[("Module1", true, "Sub Main()\r\nEnd Sub\r\n")]);
    assert!(Project::read(good.clone(), &Limits::default()).is_ok());
    for length in (0..good.len()).step_by(97) {
        let _ = Project::read(good[..length].to_vec(), &Limits::default());
    }
    let mut seed = 3u32;
    for _ in 0..3000 {
        let mut bad = good.clone();
        for _ in 0..4 {
            seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12_345);
            let at = (seed >> 8) as usize % bad.len();
            bad[at] = seed as u8;
        }
        let _ = Project::read(bad, &Limits::default());
    }
    assert!(matches!(
        Project::read(b"not a compound file".to_vec(), &Limits::default()),
        Err(VbaError::Project { .. })
    ));
}
