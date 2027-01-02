// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! What the parser takes and what it refuses.

#![allow(clippy::unwrap_used)]

mod support;

use kernkraft_vba::VbaError;
use support::{output, printed};

fn refused_at(source: &str) -> u32 {
    match output(source) {
        Err(VbaError::Syntax { line, .. }) => line,
        other => panic!("expected a syntax error, got {other:?}\n{source}"),
    }
}

#[test]
fn the_written_forms_of_the_language_parse() {
    let source = "Attribute VB_Name = \"Module1\"
Option Explicit
Option Compare Text
DefInt I-K
Private Const Size As Long = 3, Name$ = \"q\" ' a comment
Public Enum Colour
    Red
    Green = 5
    Blue
End Enum
#If VBA7 Then
    Private Declare PtrSafe Sub Sleep Lib \"kernel32\" (ByVal ms As Long)
#Else
    this line is left out
#End If
Rem a remark
Sub Main()
    Dim total As Long, text$, k
    Static runs As Integer
    runs = runs + 1
    total = _
        Size + &HFF + &O17 + 1& + _
        2
    Debug.Print total; Green; Blue; Colour.Red; [Blue]; Name; #1/31/2020#
10  If total > 0 Then total = 0: Debug.Print \"one line\" Else Debug.Print \"else\"
    If total Then
    ElseIf Not total Then
        Debug.Print \"elseif\"
    Else
    End If
    text = \"say \"\"hi\"\"\"
    Debug.Print text; \"A\" = \"a\"; VBA.Strings.UCase$(\"x\"); 1.5E+2; .5
End Sub
";
    assert_eq!(
        output(source).unwrap(),
        [
            " 276  5  6  0  6 q1/31/2020",
            "one line",
            "elseif",
            "say \"hi\"TrueX 150  0.5 "
        ]
    );
}

#[test]
fn an_unknown_construct_is_an_error_with_its_line() {
    assert_eq!(refused_at("Sub Main()\n  x = 1 +\nEnd Sub"), 2);
    assert_eq!(refused_at("Sub Main()\n\n  Yield Return 4\nEnd Sub"), 3);
    assert_eq!(refused_at("Sub Main()\nEnd Sub\n\nfoo"), 4);
    assert_eq!(refused_at("Sub Main()\n  For i = 1 To 2\nEnd Sub"), 3);
    assert_eq!(refused_at("Sub Main()\n  s = \"open\nEnd Sub"), 2);
    assert_eq!(refused_at("Sub Main()\n  GoTo nowhere\nEnd Sub"), 2);
    assert_eq!(refused_at("Sub Main()\n  .Text = 1\nEnd Sub"), 2);
    assert_eq!(refused_at("Sub Main()\n  Exit For\nEnd Sub"), 2);
    assert_eq!(refused_at("Sub Main()\n#If Win64 Then\nEnd Sub"), 3);
}

#[test]
fn hostile_source_never_panics() {
    let pieces = [
        "Sub ", "Main", "()", "\n", "End Sub", "If ", "Then", " = ", "(", ")", "\"", "#", "&H",
        "_", ".", "!", ":", "For ", "Next", "x", "1e999", "With ", "[", "'", "é", "Dim ", " As ",
        "ReDim ", "Case", "Select ", "#If ", "-", "^", ",", " ",
    ];
    let mut seed = 7u32;
    for length in 0..1500 {
        let mut source = String::new();
        for _ in 0..length % 60 {
            seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12_345);
            source.push_str(pieces[(seed >> 16) as usize % pieces.len()]);
        }
        let _ = output(&source);
    }
    // Nesting and chains far past what any module holds.
    for source in [
        format!(
            "Sub Main()\n x = {}1{}\nEnd Sub",
            "(".repeat(20_000),
            ")".repeat(20_000)
        ),
        format!("Sub Main()\n x = {}1\nEnd Sub", "-".repeat(50_000)),
        format!("Sub Main()\n x = a{}\nEnd Sub", ".b".repeat(50_000)),
        format!("Sub Main()\n{}End Sub", "If 1 Then\n".repeat(20_000)),
        format!("Sub Main()\n{}x = 1\nEnd Sub", "If 1 Then ".repeat(20_000)),
        format!("Sub Main()\n x = {}1\nEnd Sub", "#".repeat(100_000)),
        format!(
            "Sub Main()\n x = {}a Is B\nEnd Sub",
            "TypeOf ".repeat(100_000)
        ),
        format!("Sub Main()\n ReDim a{}(1)\nEnd Sub", ".b".repeat(200_000)),
        format!("Sub Main()\n x = {}True\nEnd Sub", "Not ".repeat(50_000)),
    ] {
        assert!(matches!(output(&source), Err(VbaError::Syntax { .. })));
    }
    // A long chain of one operator is no deeper than a short one.
    let chain = format!("x = 0{}\nDebug.Print x", " + 1".repeat(5000));
    assert_eq!(printed(&chain), [" 5000 "]);
}
