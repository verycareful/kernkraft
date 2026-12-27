// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Forms that macros in decks commonly use.

#![allow(clippy::unwrap_used)]

mod support;

use kernkraft_vba::{run, Control, ModuleKind, VbaError};
use support::{module, output, printed, project, Recorder};

#[test]
fn statics_nested_arrays_and_fractional_steps() {
    assert_eq!(
        output(
            "Private Type Question\n  text As String\n  tries As Long\nEnd Type
            Function NextNumber() As Long
              Static n As Long
              n = n + 1
              NextNumber = n
            End Function
            Sub Count(q As Question)
              q.tries = q.tries + 1
            End Sub
            Sub Main()
              Dim v, x As Double, s As String, qs(1 To 3) As Question
              NextNumber
              NextNumber
              Debug.Print NextNumber()
              v = Array(Array(1, 2), \"b\")
              v(0)(1) = 5
              Debug.Print v(0)(0); v(0)(1); UBound(v(0)); v(1)
              For x = 1 To 0 Step -0.25
                s = s & x & \" \"
              Next
              Debug.Print s
              Count qs(2)
              qs(2).text = \"Capital?\"
              With qs(2)
                Debug.Print .text; .tries
              End With
            End Sub"
        )
        .unwrap(),
        [" 3 ", " 1  5  1 b", "1 0.75 0.5 0.25 0 ", "Capital? 1 "]
    );
}

#[test]
fn a_with_block_can_be_left_by_a_jump_and_functions_return_objects() {
    assert_eq!(
        output(
            "Function Make() As Collection
              Set Make = New Collection
              Make.Add \"first\"
            End Function
            Sub Main()
              Dim i As Long
              For i = 1 To 3
                With Make()
                  If i = 2 Then GoTo skip
                  Debug.Print .Item(1); .Count; i
                End With
            skip:
              Next i
              Debug.Print Make()(1); Make.Count
            End Sub"
        )
        .unwrap(),
        ["first 1  1 ", "first 1  3 ", "first 1 "]
    );
}

#[test]
fn a_class_answers_through_the_interface_it_implements() {
    let project = project(vec![
        module(
            "Main",
            ModuleKind::Standard,
            "Sub Main()
              Dim s As IShape
              Set s = New Square
              Debug.Print s.Area(3); TypeOf s Is IShape; TypeName(s)
            End Sub",
        ),
        module(
            "IShape",
            ModuleKind::Class,
            "Public Function Area(side) As Double\nEnd Function",
        ),
        module(
            "Square",
            ModuleKind::Class,
            "Implements IShape
            Private Function IShape_Area(side) As Double
              IShape_Area = side * side
            End Function",
        ),
    ]);
    let mut host = Recorder::default();
    run(&project, "Main", &mut host, &Control::new()).unwrap();
    assert_eq!(host.printed, [" 9 TrueSquare"]);
}

#[test]
fn a_quiz_keeps_its_score_across_procedures() {
    assert_eq!(
        printed(
            "Dim score As Integer, answer As String
            Randomize
            answer = InputBox(\"6 x 7?\")
            Select Case Val(answer)
              Case 42: score = score + 1
              Case Else: MsgBox \"No\"
            End Select
            If MsgBox(\"Show score?\", vbYesNo + vbQuestion, \"Quiz\") = vbYes Then _
              Debug.Print \"Score: \" & score & \"/1\", Int(Rnd * 1) + 1"
        ),
        ["Score: 1/1     1 "]
    );
}

#[test]
fn members_of_the_host_chain_through_calls() {
    assert_eq!(
        printed(
            "Boxes(1).Text = \"a\"
            Boxes.Item(1).Text = Boxes(1).Text & \"b\"
            Debug.Print Boxes(1).Text"
        ),
        ["ab"]
    );
}

/// Values a hostile or careless macro builds must not take the app down.
#[test]
fn deep_and_long_values_are_errors_or_harmless() {
    // Arrays inside arrays, without end.
    assert!(matches!(
        output("Sub Main()\nDim v\nDo\nv = Array(v)\nLoop\nEnd Sub"),
        Err(VbaError::Runtime { number: 28, .. })
    ));
    assert!(matches!(
        output(
            "Sub Main()\nDim a(0), b\nDo\nb = a\nReDim c(0)\nc(0) = b\nb = c\n\
             a(0) = b\nLoop\nEnd Sub"
        ),
        Err(VbaError::Runtime { number: 28, .. })
    ));
    // Long chains of objects are let go one at a time.
    assert_eq!(
        printed(
            "Dim c As Collection, d As Collection, i As Long\n\
             Set c = New Collection\n\
             For i = 1 To 200000\nSet d = New Collection\nd.Add c\nSet c = d\nNext\n\
             Set c = Nothing : Set d = Nothing\nDebug.Print \"ok\""
        ),
        ["ok"]
    );
    let chain = |class: &str| {
        let project = project(vec![
            module(
                "Main",
                ModuleKind::Standard,
                "Sub Main()\nDim head As Node, n As Node, i As Long\n\
                 For i = 1 To 20000\nSet n = New Node\nSet n.after = head\nSet head = n\nNext\n\
                 Set n = Nothing\nSet head = Nothing\nDebug.Print \"ok\"\nEnd Sub",
            ),
            module("Node", ModuleKind::Class, class),
        ]);
        let mut host = Recorder::default();
        run(&project, "Main", &mut host, &Control::new()).unwrap();
        host.printed
    };
    assert_eq!(chain("Public after As Node"), ["ok"]);
    assert_eq!(
        chain("Public after As Node\nPrivate Sub Class_Terminate()\nEnd Sub"),
        ["ok"]
    );
    assert!(matches!(
        output("Sub Main()\nDebug.Print Val(String(300000, \"1\"))\nEnd Sub"),
        Err(VbaError::Runtime { number: 6, .. })
    ));
    // Its own name with brackets calls a function again.
    assert!(matches!(
        output("Sub Main()\nF\nEnd Sub\nFunction F()\nF = F()\nEnd Function"),
        Err(VbaError::Runtime { number: 28, .. })
    ));
    // An array too large to make is reported where it is declared.
    assert!(matches!(
        output("Sub Main()\nDim a(2000000000)\nEnd Sub"),
        Err(VbaError::Runtime {
            number: 7,
            line: 1,
            ..
        })
    ));
    // A number too large for a `Double` is not one.
    assert_eq!(
        printed(
            "Debug.Print IsNumeric(\"1E999\"); Format(\"1E999\", \"0E+0\")\n\
             Debug.Print Format(1E+308, \"0E+0%\") <> \"\""
        ),
        ["False1E999", "True"]
    );
    assert!(matches!(
        output("Sub Main()\nDebug.Print CDbl(\"1E999\")\nEnd Sub"),
        Err(VbaError::Runtime { number: 6, .. })
    ));
    assert!(matches!(
        output("Sub Main()\nDebug.Print 1E999\nEnd Sub"),
        Err(VbaError::Syntax { line: 2, .. })
    ));
    // Text that asks too much of dates and formats.
    assert_eq!(
        printed(
            "Debug.Print IsDate(\"1/1/999999999999999999\"); IsDate(\"999999999999999999/1/1\")\n\
             Debug.Print Format(1E+300, \"Long Date\") <> \"\"\n\
             Debug.Print Len(Format(1, String(70000, \"0\"))) > 0\n\
             Debug.Print Len(Format(1, \"0.\" & String(70000, \"0\"))) > 0\n\
             Debug.Print Len(Format(1, \"0E+\" & String(70000, \"0\"))) > 0\n\
             Debug.Print Val(\" 1 2.5e1x\"); Val(String(300, \"1\")) > 1\n\
             Debug.Print InStr(String(1000000, \"a\") & \"b\", String(500000, \"a\") & \"b\")"
        ),
        [
            "FalseFalse",
            "True",
            "True",
            "True",
            "True",
            " 125 True",
            " 500001 "
        ]
    );
}
