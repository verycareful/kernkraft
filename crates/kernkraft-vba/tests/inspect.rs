// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! What a project is reported to hold before a macro of it runs.

mod support;

use kernkraft_vba::{inspect, ModuleKind, Notice, NoticeKind};
use support::{module, project};

fn found(source: &str) -> Vec<(NoticeKind, u32, String)> {
    notices(ModuleKind::Standard, source)
}

fn notices(kind: ModuleKind, source: &str) -> Vec<(NoticeKind, u32, String)> {
    inspect(&project(vec![module("Module1", kind, source)]))
        .into_iter()
        .map(
            |Notice {
                 kind, line, name, ..
             }| (kind, line, name),
        )
        .collect()
}

fn refused(line: u32, name: &str) -> (NoticeKind, u32, String) {
    (NoticeKind::Refused, line, name.to_owned())
}

#[test]
fn a_plain_macro_has_nothing_to_report() {
    let source = "Dim command As String\n\
                  Sub Main()\n\
                  ' Shell and CreateObject in a comment\n\
                  command = \"Kill the lights\"\n\
                  MsgBox command & Chr(13) & Chr$(34) & command\n\
                  ActivePresentation.Slides(1).Shapes(1).TextFrame.TextRange.Text = \"Save\"\n\
                  Close = 1\n\
                  End Sub\n";
    assert_eq!(found(source), []);
}

#[test]
fn automatic_entries_are_named() {
    let source = "Sub Auto_Open()\nEnd Sub\n\
                  Public Sub OnSlideShowPageChange(w As Object)\nEnd Sub\n\
                  Sub Helper_one()\nEnd Sub\n";
    let auto = |line, name: &str| (NoticeKind::Automatic, line, name.to_owned());
    assert_eq!(
        found(source),
        [auto(1, "Auto_Open"), auto(3, "OnSlideShowPageChange")]
    );
    // A control's event in a slide's module runs when the control is used.
    assert_eq!(
        notices(
            ModuleKind::Document,
            "Private Sub CommandButton1_Click()\nEnd Sub\n"
        ),
        [auto(1, "CommandButton1_Click")]
    );
}

#[test]
fn calls_that_would_be_refused_are_listed_with_their_lines() {
    let source = "Declare PtrSafe Function Beep Lib \"kernel32\" (ByVal f As Long) As Long\n\
                  Sub Main()\n\
                  Set o = CreateObject(\"WScript.Shell\")\n\
                  Shell \"calc\"\n\
                  x = Environ$(\"HOME\")\n\
                  Open \"a.txt\" For Output As #1\n\
                  Print #1, x\n\
                  Close #1\n\
                  Kill \"a.txt\"\n\
                  ActivePresentation.SaveAs \"b.pptx\"\n\
                  Presentations.Open \"c.pptx\"\n\
                  ActivePresentation.Slides(1).Shapes.AddPicture \"d.png\", 0, -1, 0, 0\n\
                  If x = \"\" Then Name \"a\" As \"b\"\n\
                  Get #1, , x\n\
                  End Sub\n";
    assert_eq!(
        found(source),
        [
            refused(1, "Declare"),
            refused(3, "CreateObject"),
            refused(4, "Shell"),
            refused(5, "Environ"),
            refused(6, "Open"),
            refused(7, "Print #"),
            refused(8, "Close"),
            refused(9, "Kill"),
            refused(10, "SaveAs"),
            refused(11, "Presentations.Open"),
            refused(12, "AddPicture"),
            refused(13, "Name"),
            refused(14, "Get"),
        ]
    );
}

#[test]
fn text_spelt_out_in_character_codes_is_reported() {
    let spelt = "Chr(112) & Chr(111) & Chr(119) & Chr(101) & ";
    let source = format!(
        "Sub Main()\n\
         a = {spelt}\"\"\n\
         a = a & ChrW(114) & ChrW(115) & ChrW(104) & ChrW(101)\n\
         b = StrReverse(\"llehs\")\n\
         End Sub\n"
    );
    assert_eq!(
        found(&source),
        [
            (NoticeKind::HiddenText, 2, "Chr".to_owned()),
            (NoticeKind::HiddenText, 4, "StrReverse".to_owned()),
        ]
    );
}

#[test]
fn a_module_that_does_not_split_into_tokens_is_reported() {
    assert_eq!(
        found("Sub Main()\nx = \"open\nEnd Sub\n"),
        [(NoticeKind::Unreadable, 2, "Module1".to_owned())]
    );
}
