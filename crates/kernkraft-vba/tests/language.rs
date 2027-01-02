// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Statements, procedures, objects and limits.

#![allow(clippy::unwrap_used)]

mod support;

use std::sync::Arc;
use std::time::{Duration, Instant};

use kernkraft_vba::{run, Control, ModuleKind, VbaError};
use support::{error_of, module, output, printed, project, Recorder};

#[test]
fn on_error_resume_next_and_goto() {
    let lines = output(
        "Sub Main()
            On Error Resume Next
            Debug.Print 1 / 0
            Debug.Print Err.Number; Err.Description
            On Error GoTo failed
            Debug.Print Err.Number
            Dim a(2) As Long
            a(5) = 1
            Debug.Print \"after\"
            Exit Sub
        failed:
            Debug.Print \"caught\"; Err.Number
            Resume Next
        End Sub",
    )
    .unwrap();
    assert_eq!(lines, [" 11 Division by zero", " 0 ", "caught 9 ", "after"]);
}

#[test]
fn an_error_passes_to_the_caller_that_handles_it() {
    let lines = output(
        "Sub Main()
            On Error GoTo failed
            Deeper
            Exit Sub
        failed:
            Debug.Print Err.Number; Err.Source; \" \"; Err.Description
            Err.Clear
            Debug.Print Err.Number
        End Sub
        Sub Deeper()
            Err.Raise vbObjectError + 1, \"Quiz\", \"no such slide\"
        End Sub",
    )
    .unwrap();
    assert_eq!(lines, ["-2147221503 Quiz no such slide", " 0 "]);
}

#[test]
fn resume_tries_the_statement_again() {
    assert_eq!(
        printed("Dim d\nOn Error GoTo fix\nDebug.Print 10 / d\nExit Sub\nfix:\nd = 4\nResume"),
        [" 2.5 "]
    );
    assert_eq!(error_of("Resume Next"), 20);
    assert_eq!(error_of("Error 57"), 57);
}

#[test]
fn an_unhandled_error_names_its_module_and_line() {
    let failed = output("Sub Main()\n  Dim x\n  x = 1 / 0\nEnd Sub").unwrap_err();
    assert_eq!(
        failed,
        VbaError::Runtime {
            number: 11,
            description: "Division by zero".to_owned(),
            module: "Module1".to_owned(),
            line: 3,
        }
    );
}

#[test]
fn byref_changes_the_callers_variable() {
    let lines = output(
        "Type Pair
            left As Long
            right As Long
        End Type
        Sub Bump(x As Long)
            x = x + 1
        End Sub
        Sub Keep(ByVal x As Long)
            x = x + 1
        End Sub
        Sub Fill(a() As Long)
            a(1) = 99
        End Sub
        Sub Main()
            Dim n As Long, a(3) As Long, p As Pair
            Bump n
            Bump (n)
            Keep n
            Call Bump(n)
            Debug.Print n
            Bump a(2)
            Bump p.right
            Fill a
            Debug.Print a(2); a(1); p.right
        End Sub",
    )
    .unwrap();
    assert_eq!(lines, [" 2 ", " 1  99  1 "]);
    assert_eq!(
        output("Sub F(x As Long)\nEnd Sub\nSub Main()\nDim i As Integer\nF i\nEnd Sub")
            .map_err(|e| matches!(e, VbaError::Runtime { number: 13, .. })),
        Err(true)
    );
}

#[test]
fn procedures_take_optional_named_and_listed_arguments() {
    let lines = output(
        "Function Join3(a, Optional b = \"b\", Optional c) As String
            If IsMissing(c) Then c = \"-\"
            Join3 = a & b & c
        End Function
        Function Total(ParamArray values()) As Double
            Dim v
            For Each v In values
                Total = Total + v
            Next
        End Function
        Function Factorial(ByVal n As Long) As Double
            If n <= 1 Then Factorial = 1 Else Factorial = n * Factorial(n - 1)
        End Function
        Sub Main()
            Debug.Print Join3(\"a\"); \" \"; Join3(\"a\", , \"c\"); \" \"; Join3(c:=\"z\", a:=\"y\")
            Debug.Print Total(); Total(1, 2, 3.5); Factorial(5)
        End Sub",
    )
    .unwrap();
    assert_eq!(lines, ["ab- abc ybz", " 0  6.5  120 "]);
    assert_eq!(error_of("MsgBox"), 449);
    assert_eq!(error_of("Debug.Print Len(1, 2)"), 450);
}

#[test]
fn loops_branches_and_jumps() {
    assert_eq!(
        printed(
            "Dim i As Integer, j As Integer, s As String
            For i = 1 To 3
              For j = 3 To 1 Step -1
                If j = 2 Then Exit For
                s = s & i & j & \" \"
            Next j, i
            Debug.Print s; i
            i = 0
            Do While i < 10
              i = i + 1
              If i Mod 2 = 0 Then GoTo even
              s = s & \".\"
        even:
            Loop
            Do
              i = i - 1
            Loop Until i <= 5
            While i > 0: i = i - 1: Wend
            Debug.Print Len(s); i"
        ),
        ["13 23 33  4 ", " 14  0 "]
    );
    assert_eq!(
        printed(
            "Dim k
            For k = 1 To 6
              Select Case k
                Case 1: Debug.Print \"one\";
                Case 2 To 3
                  Debug.Print \"few\";
                Case Is >= 6
                  Debug.Print \"six\";
                Case 4, 9
                  Debug.Print \"four\";
                Case Else
                  Debug.Print \"other\";
              End Select
              Debug.Print
            Next"
        ),
        ["one", "", "few", "", "few", "", "four", "", "other", "", "six", ""]
    );
    assert_eq!(
        printed(
            "Dim n
            GoSub add
            GoSub add
            On n GoTo first, second
            Debug.Print \"none\"
            Exit Sub
        add:
            n = n + 1
            Return
        first:
            Debug.Print \"first\"
            Exit Sub
        second:
            Debug.Print \"second\""
        ),
        ["second"]
    );
    assert_eq!(error_of("Return"), 3);
}

#[test]
fn arrays_records_collections_and_strings() {
    let lines = output(
        "Option Base 1
        Private Type Card
            front As String * 4
            scores(1 To 2) As Integer
        End Type
        Sub Main()
            Dim a(), b As Card, c As Card, i As Long, s As String
            ReDim a(2)
            a(1) = \"x\": a(2) = \"y\"
            ReDim Preserve a(3)
            a(3) = \"z\"
            Debug.Print Join(a, \",\"); LBound(a); UBound(a)
            b.front = \"ab\": b.scores(2) = 7
            c = b
            c.scores(2) = 8
            With b
                Debug.Print \"[\" & .front & \"]\"; .scores(2); c.scores(2)
            End With
            Dim items As New Collection
            items.Add 1, \"one\"
            items.Add 2
            items.Add 0, Before:=1
            Debug.Print items.Count; items(\"ONE\"); items.Item(1)
            items.Remove 1
            Dim v
            For Each v In items
                s = s & v
            Next v
            Debug.Print s
            s = \"hello\"
            Mid(s, 1, 1) = \"j\"
            Debug.Print s
        End Sub",
    )
    .unwrap();
    assert_eq!(
        lines,
        ["x,y,z 1  3 ", "[ab  ] 7  8 ", " 3  1  0 ", "12", "jello"]
    );
    assert_eq!(error_of("Dim a(2)\nDebug.Print a(3)"), 9);
    assert_eq!(error_of("Dim a(2)\nReDim a(3)"), 10);
    assert_eq!(error_of("Dim c As Collection\nc.Add 1"), 91);
    assert_eq!(
        error_of("Dim c As New Collection\nc.Add 1, \"k\"\nc.Add 2, \"K\""),
        457
    );
}

#[test]
fn class_modules_have_properties_and_lifetimes() {
    let project = project(vec![
        module(
            "Module1",
            ModuleKind::Standard,
            "Sub Main()
                Dim q As Quiz
                Set q = New Quiz
                q.Score = 3
                q.Score = q.Score + 1
                q.Answer True
                Debug.Print q.Score; TypeName(q); TypeOf q Is Quiz
                Set q = Nothing
                Debug.Print \"done\"
            End Sub",
        ),
        module(
            "Quiz",
            ModuleKind::Class,
            "Private points As Long
            Private Sub Class_Initialize()
                Debug.Print \"made\"
            End Sub
            Private Sub Class_Terminate()
                Debug.Print \"gone\"
            End Sub
            Public Property Get Score() As Long
                Score = points
            End Property
            Public Property Let Score(ByVal value As Long)
                points = value
            End Property
            Public Sub Answer(right As Boolean)
                If right Then Me.Score = Me.Score + 10
            End Sub",
        ),
    ]);
    let mut host = Recorder::default();
    run(&project, "Main", &mut host, &Control::new()).unwrap();
    assert_eq!(host.printed, ["made", " 14 QuizTrue", "gone", "done"]);
}

#[test]
fn the_hosts_objects_are_reached_by_name() {
    let project = project(vec![module(
        "Module1",
        ModuleKind::Standard,
        "Sub Main()
            Dim b As Shape, s
            Set b = Boxes(1)
            b.Text = \"score \" & InputBox(\"How many?\")
            With Boxes.Item(1)
                .Text = .Text & \"!\"
            End With
            For Each s In Boxes
                Debug.Print s.Text; Boxes.Count; Application.Name; TypeName(s); msoTrue
            Next
            If MsgBox(\"Again?\", vbYesNo) = vbYes Then b.Text = \"again\"
        End Sub",
    )]);
    let mut host = Recorder::default();
    run(&project, "Module1.Main", &mut host, &Control::new()).unwrap();
    assert_eq!(host.printed, ["score 42! 1 KernShape-1 "]);
    assert_eq!(host.asked, ["How many?", "Again?"]);
    assert_eq!(host.writes, ["score 42", "score 42!", "again"]);
}

#[test]
fn deep_recursion_is_a_vba_error() {
    let printed_module = |source: &str| output(source).unwrap();
    let source = "Function Down(n)\n  Down = Down(n + 1)\nEnd Function
        Sub Main()\n  Down 0\nEnd Sub";
    assert!(matches!(
        output(source),
        Err(VbaError::Runtime { number: 28, .. })
    ));
    // Hundreds of calls deep is no trouble.
    assert_eq!(
        printed_module(
            "Function Sum(n) As Long\n If n > 0 Then Sum = n + Sum(n - 1)\nEnd Function
            Sub Main()\n Debug.Print Sum(500)\nEnd Sub"
        ),
        [" 125250 "]
    );
    // Caught like any error, and by mutual recursion too.
    assert_eq!(
        output(
            "Sub A()\n  B\nEnd Sub\nSub B()\n  A\nEnd Sub
            Sub Main()\n  On Error Resume Next\n  A\n  Debug.Print Err.Number\nEnd Sub"
        )
        .unwrap(),
        [" 28 "]
    );
}

#[test]
fn stop_ends_an_endless_loop_in_100_ms() {
    let project = project(vec![module(
        "Module1",
        ModuleKind::Standard,
        "Sub Main()\n  On Error Resume Next\n  Do\n  Loop\nEnd Sub",
    )]);
    let control = Arc::new(Control::new());
    let stopper = Arc::clone(&control);
    let waiting = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(50));
        stopper.stop();
        Instant::now()
    });
    let ended = run(&project, "Main", &mut Recorder::default(), &control);
    let now = Instant::now();
    assert_eq!(ended, Err(VbaError::Stopped));
    assert!(now.duration_since(waiting.join().unwrap()) < Duration::from_millis(100));
}

#[test]
fn memory_is_limited() {
    assert_eq!(
        error_of("Dim s As String\ns = String(2000000000, \"a\")"),
        7
    );
    assert_eq!(error_of("Dim a(100000000) As Double"), 7);
    assert_eq!(
        error_of("Dim s As String\ns = \"x\"\nDo\ns = s & s\nLoop"),
        7
    );
    assert_eq!(
        error_of("Dim c As New Collection\nDo\nc.Add String(100000, \"a\")\nLoop"),
        7
    );
}

#[test]
fn calls_out_of_the_document_are_refused_by_name_and_line() {
    for (statement, name) in [
        (
            "x = CreateObject(\"Scripting.FileSystemObject\")",
            "createobject",
        ),
        ("Set x = GetObject(, \"Excel.Application\")", "getobject"),
        ("Shell \"calc.exe\"", "shell"),
        ("x = Environ(\"HOME\")", "environ"),
        ("x = Dir(\"*.txt\")", "dir"),
        ("Kill \"a.txt\"", "kill"),
        ("Open \"a.txt\" For Output As #1", "Open"),
        ("Print #1, \"x\"", "Print #"),
        ("SendKeys \"x\"", "sendkeys"),
        ("x = GetTickCount()", "gettickcount"),
        (
            "Set x = New Scripting.Dictionary",
            "New Scripting.Dictionary",
        ),
    ] {
        let source = format!(
            "Private Declare PtrSafe Function GetTickCount Lib \"kernel32\" () As Long
            Sub Main()\n  On Error Resume Next\n  {statement}\nEnd Sub"
        );
        assert_eq!(
            output(&source),
            Err(VbaError::Refused {
                name: name.to_owned(),
                module: "Module1".to_owned(),
                line: 4,
            }),
            "{statement}"
        );
    }
}

#[test]
fn nothing_runs_unless_asked_for() {
    let project = project(vec![module(
        "Module1",
        ModuleKind::Standard,
        "Sub Auto_Open()\n  Debug.Print \"auto\"\nEnd Sub\nSub Main()\nEnd Sub
        Private Sub Hidden()\nEnd Sub",
    )]);
    let mut host = Recorder::default();
    run(&project, "Main", &mut host, &Control::new()).unwrap();
    assert!(host.printed.is_empty());
    for entry in ["Hidden", "Missing", "Other.Main"] {
        assert_eq!(
            run(&project, entry, &mut host, &Control::new()),
            Err(VbaError::NoSuchMacro {
                name: entry.to_owned()
            })
        );
    }
}

#[test]
fn a_static_in_a_class_method_belongs_to_its_instance() {
    let project = project(vec![
        module(
            "Module1",
            ModuleKind::Standard,
            "Sub Main()
                Dim a As Counter, b As Counter
                Set a = New Counter
                Set b = New Counter
                Debug.Print a.NextOne(); a.NextOne(); b.NextOne()
            End Sub",
        ),
        module(
            "Counter",
            ModuleKind::Class,
            "Public Function NextOne() As Long
                Static count As Long
                count = count + 1
                NextOne = count
            End Function",
        ),
    ]);
    let mut host = Recorder::default();
    run(&project, "Main", &mut host, &Control::new()).unwrap();
    assert_eq!(host.printed, [" 1  2  1 "]);
}

#[test]
fn the_projects_own_constants_decide_its_conditional_lines() {
    let mut project = project(vec![module(
        "Module1",
        ModuleKind::Standard,
        "Sub Main()
#If Debugging Then
            Debug.Print \"debugging\"
#Else
            Debug.Print \"released\"
#End If
        End Sub",
    )]);
    project.constants = vec![("DEBUGGING".to_string(), 1)];
    let mut host = Recorder::default();
    run(&project, "Main", &mut host, &Control::new()).unwrap();
    assert_eq!(host.printed, ["debugging"]);
}
