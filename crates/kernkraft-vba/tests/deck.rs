// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Macros run against an open deck.

#![allow(clippy::unwrap_used)]

mod support;

#[path = "../../kernkraft-pptx/tests/common/mod.rs"]
mod common;

use std::collections::VecDeque;
use std::path::{Path, PathBuf};

use kernkraft_fs::NoProgress;
use kernkraft_pptx::{
    new_deck, Changed, ControlChange, Deck, EditSession, NewGeometry, ObjectOp, Op, OpenOptions,
    Rect, SlideId, SlideOp, TextPosition, TextRange, TextTarget,
};
use kernkraft_vba::{
    run_on_deck, Control, Desk, HostError, ModuleKind, Navigate, Outcome, ShowStand, VbaError,
};
use support::{module, project};

/// A deck being edited, and what the macro showed and asked.
struct Bench {
    edit: EditSession,
    shown: Vec<String>,
    printed: Vec<String>,
    /// Answers to input boxes, in the order they are asked.
    answers: VecDeque<String>,
    /// What to say when a failed macro has changed the deck.
    keep: bool,
    asked_to_keep: usize,
    /// The slide of a running show, `None` without one.
    on_show: Option<SlideId>,
    moves: Vec<Navigate>,
    redrawn: Vec<SlideId>,
}

impl Desk for Bench {
    fn with_deck<R>(&mut self, body: impl FnOnce(&mut EditSession) -> R) -> Result<R, HostError> {
        Ok(body(&mut self.edit))
    }

    fn changed(&mut self, changed: &Changed) {
        self.redrawn.extend(&changed.slides);
    }

    fn file_name(&mut self) -> String {
        "quiz.pptm".to_owned()
    }

    fn now(&mut self) -> f64 {
        support::NOW
    }

    fn message_box(&mut self, prompt: &str, buttons: i32, _title: &str) -> Result<i32, HostError> {
        self.shown.push(prompt.to_owned());
        // `vbYes` to a yes-or-no box, `vbOK` otherwise.
        Ok(if buttons & 7 == 4 { 6 } else { 1 })
    }

    fn input_box(
        &mut self,
        prompt: &str,
        _title: &str,
        default: &str,
    ) -> Result<String, HostError> {
        self.shown.push(prompt.to_owned());
        Ok(self
            .answers
            .pop_front()
            .unwrap_or_else(|| default.to_owned()))
    }

    fn debug_print(&mut self, line: &str) {
        self.printed.push(line.to_owned());
    }

    fn show(&mut self) -> Option<ShowStand> {
        let slide = self.on_show?;
        let position = self
            .edit
            .deck()
            .slides()
            .position(|s| s.id == slide)
            .unwrap()
            + 1;
        Some(ShowStand {
            slide: Some(slide),
            position,
        })
    }

    fn navigate(&mut self, to: Navigate) -> Result<(), HostError> {
        self.moves.push(to);
        if let Navigate::To(slide) = to {
            self.on_show = Some(slide);
        }
        Ok(())
    }

    fn window_slide(&mut self) -> Option<SlideId> {
        self.edit.deck().slides().next().map(|s| s.id)
    }

    fn keep_changes(&mut self, _error: &VbaError) -> bool {
        self.asked_to_keep += 1;
        self.keep
    }
}

fn blank_file(name: &str) -> PathBuf {
    let folder =
        Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder).unwrap();
    let path = folder.join("deck.pptx");
    new_deck("Plain", 960.0, 540.0, &path).unwrap();
    path
}

fn bench_at(path: &Path) -> Bench {
    let deck = Deck::open(path, &OpenOptions::default(), &NoProgress).unwrap();
    Bench {
        edit: EditSession::new(deck),
        shown: Vec::new(),
        printed: Vec::new(),
        answers: VecDeque::new(),
        keep: true,
        asked_to_keep: 0,
        on_show: None,
        moves: Vec::new(),
        redrawn: Vec::new(),
    }
}

fn slide_ids(bench: &Bench) -> Vec<SlideId> {
    bench.edit.deck().slides().map(|s| s.id).collect()
}

/// A title slide, then a blank slide holding "Box", a rectangle with no text.
fn bench(name: &str) -> Bench {
    let mut bench = bench_at(&blank_file(name));
    let layout = bench
        .edit
        .deck()
        .layouts()
        .unwrap()
        .into_iter()
        .find(|l| l.kind == "blank")
        .unwrap()
        .id;
    bench
        .edit
        .apply(Op::Slides(SlideOp::Add { at: 1, layout }))
        .unwrap();
    let slide = slide_ids(&bench)[1];
    let made = bench
        .edit
        .apply(Op::Object {
            slide,
            op: ObjectOp::InsertShape {
                geometry: NewGeometry::Preset("rect".to_owned()),
                at: Rect {
                    x: 100.0,
                    y: 120.0,
                    width: 300.0,
                    height: 90.0,
                },
            },
        })
        .unwrap();
    bench
        .edit
        .apply(Op::Object {
            slide,
            op: ObjectOp::Rename {
                shape: made.shapes[0],
                name: "Box".to_owned(),
            },
        })
        .unwrap();
    bench
}

fn run_entry(bench: &mut Bench, source: &str, entry: &str) -> Outcome {
    let project = project(vec![module("Module1", ModuleKind::Standard, source)]);
    run_on_deck(&project, entry, None, bench, &Control::new()).unwrap()
}

fn run_main(bench: &mut Bench, body: &str) -> Outcome {
    run_entry(bench, &format!("Sub Main()\n{body}\nEnd Sub\n"), "Main")
}

/// Runs `body` and gives what it printed.
fn printed(bench: &mut Bench, body: &str) -> Vec<String> {
    let outcome = run_main(bench, body);
    assert_eq!(outcome.result, Ok(()), "{body}");
    std::mem::take(&mut bench.printed)
}

/// The text of the shape named `name` on the slide at `at`.
fn text_of(bench: &Bench, at: usize, name: &str) -> String {
    let slide = slide_ids(bench)[at];
    let shape = bench
        .edit
        .deck()
        .objects(slide)
        .unwrap()
        .into_iter()
        .find(|o| o.name == name)
        .unwrap()
        .shape;
    bench
        .edit
        .paragraphs(TextTarget {
            slide,
            shape,
            cell: None,
        })
        .unwrap()
        .join("\n")
}

#[test]
fn slides_and_shapes_are_counted_and_named() {
    let mut bench = bench("counted");
    let lines = printed(
        &mut bench,
        "Debug.Print ActivePresentation.Slides.Count\n\
         Debug.Print ActivePresentation.Name\n\
         With ActivePresentation.Slides(2)\n\
         Debug.Print .SlideIndex, .Shapes.Count\n\
         Debug.Print .Shapes(1).Name, .Shapes(\"box\").Width, .Shapes(.Shapes.Count).Top\n\
         End With\n\
         Dim s As Slide, sh As Shape\n\
         For Each s In ActivePresentation.Slides\n\
         For Each sh In s.Shapes\n\
         Debug.Print s.SlideIndex; sh.Name\n\
         Next\n\
         Next\n\
         Debug.Print TypeName(ActivePresentation.Slides(1)), TypeName(ActivePresentation.Slides(2).Shapes(1))\n\
         Debug.Print ActivePresentation.Slides(2) Is ActivePresentation.Slides(2)",
    );
    assert_eq!(lines[0], " 2 ");
    assert_eq!(lines[1], "quiz.pptm");
    assert_eq!(lines[2], " 2             1 ");
    assert_eq!(lines[3], "Box            300           120 ");
    // The title slide's two placeholders, then the box.
    assert_eq!(lines.len(), 4 + 3 + 2);
    assert!(lines[6].ends_with("Box"), "{lines:?}");
    assert_eq!(lines[7], "Slide         Shape");
    assert_eq!(lines[8], "True");
}

/// CR LF is searched for as one character, and no more may be replaced.
#[test]
fn replacing_a_line_break_takes_only_the_break() {
    let mut bench = bench("break");
    let lines = printed(
        &mut bench,
        "Dim t As TextRange\n\
         Set t = ActivePresentation.Slides(2).Shapes(\"Box\").TextFrame.TextRange\n\
         t.Text = \"one\" & vbCrLf & \"two\"\n\
         t.Replace vbCrLf, \" \"\n\
         Debug.Print t.Text",
    );
    assert_eq!(lines[0], "one two");
}

#[test]
fn text_is_written_read_and_formatted() {
    let mut bench = bench("text");
    let lines = printed(
        &mut bench,
        "Dim t As TextRange\n\
         Set t = ActivePresentation.Slides(2).Shapes(\"Box\").TextFrame.TextRange\n\
         Debug.Print ActivePresentation.Slides(2).Shapes(\"Box\").TextFrame.HasText\n\
         t.Text = \"Score\" & vbCrLf & \"ten points\"\n\
         Debug.Print t.Length, t.Paragraphs(2).Text, t.Characters(1, 3).Text\n\
         t.Paragraphs(1).Font.Bold = True\n\
         t.Paragraphs(2).Font.Size = 30\n\
         t.Paragraphs(2).Font.Color.RGB = RGB(18, 52, 86)\n\
         Debug.Print t.Paragraphs(1).Font.Bold, t.Paragraphs(2).Font.Bold, t.Font.Bold\n\
         Debug.Print t.Paragraphs(2).Font.Size, t.Paragraphs(2).Font.Color.RGB\n\
         t.Paragraphs(1).ParagraphFormat.Alignment = ppAlignRight\n\
         Debug.Print t.Paragraphs(1).ParagraphFormat.Alignment\n\
         t.Paragraphs(1).InsertAfter \" board\"\n\
         t.InsertBefore \"My \"\n\
         Debug.Print t.Replace(\"TEN\", \"two\").Text\n\
         Debug.Print t.Find(\"absent\") Is Nothing",
    );
    assert_eq!(lines[0], " 0 ");
    // "Score", a paragraph mark, "ten points".
    assert_eq!(lines[1], " 16           ten points    Sco");
    assert_eq!(lines[2], "-1             0            -2 ");
    // RGB packs blue high and red low.
    assert_eq!(lines[3], " 30            5649426 ");
    assert_eq!(lines[4], " 3 ");
    assert_eq!(lines[5], "two");
    assert_eq!(lines[6], "True");
    assert_eq!(text_of(&bench, 1, "Box"), "My Score board\ntwo points");
}

#[test]
fn shapes_are_moved_painted_added_and_removed() {
    let mut bench = bench("shapes");
    let lines = printed(
        &mut bench,
        "With ActivePresentation.Slides(2)\n\
         With .Shapes(\"Box\")\n\
         .Left = 40: .Top = 50: .Width = 200: .Height = 60\n\
         .IncrementLeft 10\n\
         .Rotation = 90\n\
         .Name = \"Card\"\n\
         .AlternativeText = \"a card\"\n\
         .Fill.ForeColor.RGB = RGB(0, 128, 0)\n\
         .Line.ForeColor.RGB = vbRed\n\
         .Line.Weight = 3\n\
         Debug.Print .Left, .Top, .Width, .Height, .Rotation\n\
         Debug.Print .Fill.ForeColor.RGB, .Line.ForeColor.RGB, .Line.Weight\n\
         Debug.Print .Fill.Visible, .Visible, .Type = msoAutoShape, .AlternativeText\n\
         .Fill.Visible = msoFalse\n\
         Debug.Print .Fill.Visible\n\
         .Visible = False\n\
         Debug.Print .Visible\n\
         End With\n\
         Dim o As Shape\n\
         Set o = .Shapes.AddShape(msoShapeOval, 10, 20, 30, 40)\n\
         o.Name = \"Dot\"\n\
         Set o = .Shapes.AddTextbox(msoTextOrientationHorizontal, 1, 2, 100, 20)\n\
         o.TextFrame.TextRange.Text = \"hello\"\n\
         Debug.Print .Shapes.Count, o.Type = msoTextBox\n\
         .Shapes(\"Dot\").ZOrder msoBringToFront\n\
         Debug.Print .Shapes(3).Name, .Shapes(\"Dot\").ZOrderPosition\n\
         o.Delete\n\
         Debug.Print .Shapes.Count\n\
         End With",
    );
    assert_eq!(
        lines[0],
        " 50            50            200           60            90 "
    );
    assert_eq!(lines[1], " 32768         255           3 ");
    assert_eq!(lines[2], "-1            -1            True          a card");
    assert_eq!(lines[3], " 0 ");
    assert_eq!(lines[4], " 0 ");
    assert_eq!(lines[5], " 3            True");
    assert_eq!(lines[6], "Dot            3 ");
    assert_eq!(lines[7], " 2 ");
}

#[test]
fn slides_are_added_copied_hidden_moved_and_deleted() {
    let mut bench = bench("slides");
    let lines = printed(
        &mut bench,
        "Dim s As Slide\n\
         Set s = ActivePresentation.Slides.Add(3, ppLayoutBlank)\n\
         Debug.Print s.SlideIndex, s.Shapes.Count, ActivePresentation.Slides.Count\n\
         s.SlideShowTransition.Hidden = msoTrue\n\
         Debug.Print s.SlideShowTransition.Hidden\n\
         s.MoveTo 1\n\
         Debug.Print s.SlideIndex, ActivePresentation.Slides.FindBySlideID(s.SlideID).SlideIndex\n\
         s.Duplicate\n\
         Debug.Print ActivePresentation.Slides.Count\n\
         s.Delete\n\
         Debug.Print ActivePresentation.Slides.Count\n\
         Debug.Print ActivePresentation.PageSetup.SlideWidth; ActivePresentation.PageSetup.SlideHeight",
    );
    assert_eq!(lines[0], " 3             0             3 ");
    assert_eq!(lines[1], "-1 ");
    assert_eq!(lines[2], " 1             1 ");
    assert_eq!(lines[3], " 4 ");
    assert_eq!(lines[4], " 3 ");
    assert_eq!(lines[5], " 960  540 ");
}

#[test]
fn tables_are_made_filled_and_grown() {
    let mut bench = bench("table");
    let lines = printed(
        &mut bench,
        "Dim sh As Shape\n\
         Set sh = ActivePresentation.Slides(2).Shapes.AddTable(2, 3, 50, 300, 600, 100)\n\
         Debug.Print sh.HasTable, sh.Table.Rows.Count, sh.Table.Columns.Count\n\
         sh.Table.Cell(2, 3).Shape.TextFrame.TextRange.Text = \"end\"\n\
         sh.Table.Cell(1, 1).Shape.Fill.ForeColor.RGB = RGB(255, 255, 0)\n\
         Debug.Print sh.Table.Cell(2, 3).Shape.TextFrame.TextRange.Text\n\
         sh.Table.Rows.Add\n\
         sh.Table.Columns(1).Delete\n\
         Debug.Print sh.Table.Rows.Count, sh.Table.Columns.Count\n\
         Debug.Print sh.Table.Cell(2, 2).Shape.TextFrame.TextRange.Text",
    );
    assert_eq!(
        lines,
        [
            "-1             2             3 ",
            "end",
            " 3             2 ",
            "end"
        ]
    );
}

#[test]
fn a_show_is_read_and_steered() {
    let mut bench = bench("show");
    let ids = slide_ids(&bench);
    bench.on_show = Some(ids[0]);
    let lines = printed(
        &mut bench,
        "Debug.Print SlideShowWindows.Count\n\
         With ActivePresentation.SlideShowWindow.View\n\
         Debug.Print .CurrentShowPosition, .Slide.SlideIndex\n\
         .GotoSlide 2\n\
         Debug.Print SlideShowWindows(1).View.Slide.SlideIndex\n\
         .Next\n\
         .Previous\n\
         .First\n\
         .Last\n\
         .Exit\n\
         End With",
    );
    assert_eq!(lines, [" 1 ", " 1             1 ", " 2 "]);
    assert_eq!(
        bench.moves,
        [
            Navigate::To(ids[1]),
            Navigate::Next,
            Navigate::Previous,
            Navigate::First,
            Navigate::Last,
            Navigate::Exit,
        ]
    );
}

#[test]
fn without_a_show_its_window_is_an_error_a_macro_can_handle() {
    let mut bench = bench("no-show");
    let lines = printed(
        &mut bench,
        "On Error Resume Next\n\
         Debug.Print SlideShowWindows.Count\n\
         ActivePresentation.SlideShowWindow.View.Next\n\
         Debug.Print Err.Number <> 0\n\
         Err.Clear\n\
         Debug.Print ActivePresentation.Slides(9).SlideIndex\n\
         Debug.Print Err.Number <> 0\n\
         Debug.Print ActiveWindow.View.Slide.SlideIndex",
    );
    assert_eq!(lines, [" 0 ", "True", "True", " 1 "]);
}

#[test]
fn a_macro_undoes_as_one_step() {
    let mut bench = bench("one-step");
    let before = slide_ids(&bench).len();
    let parts = |bench: &Bench| {
        bench
            .edit
            .changed_parts()
            .map(|(name, bytes)| (name.as_str().to_owned(), bytes))
            .collect::<Vec<_>>()
    };
    let bytes = parts(&bench);
    let outcome = run_main(
        &mut bench,
        "ActivePresentation.Slides(2).Shapes(\"Box\").TextFrame.TextRange.Text = \"one\"\n\
         ActivePresentation.Slides.Add 1, ppLayoutBlank\n\
         ActivePresentation.Slides(3).Shapes(\"Box\").Left = 0",
    );
    assert_eq!(outcome.result, Ok(()));
    assert!(outcome.kept);
    assert_eq!(bench.edit.undo_name(), Some("macro"));
    assert!(!bench.redrawn.is_empty());
    bench.edit.undo().unwrap();
    assert_eq!(slide_ids(&bench).len(), before);
    assert_eq!(text_of(&bench, 1, "Box"), "");
    assert_ne!(bench.edit.undo_name(), Some("macro"));
    // Undone, every part is byte for byte what it was.
    assert_eq!(parts(&bench), bytes);
}

#[test]
fn a_failing_macro_keeps_or_undoes_by_the_users_choice() {
    let body = "ActivePresentation.Slides(2).Shapes(\"Box\").TextFrame.TextRange.Text = \"half\"\n\
                Dim n As Long\n\
                n = 1 / 0";
    let mut kept = bench("keep");
    let outcome = run_main(&mut kept, body);
    assert!(matches!(
        outcome.result,
        Err(VbaError::Runtime { number: 11, .. })
    ));
    assert!(outcome.kept);
    assert_eq!(kept.asked_to_keep, 1);
    assert_eq!(text_of(&kept, 1, "Box"), "half");
    assert_eq!(kept.edit.undo_name(), Some("macro"));

    let mut undone = bench("undo");
    undone.keep = false;
    let steps = undone.edit.undo_name().map(str::to_owned);
    let outcome = run_main(&mut undone, body);
    assert!(!outcome.kept);
    assert_eq!(text_of(&undone, 1, "Box"), "");
    assert_eq!(undone.edit.undo_name().map(str::to_owned), steps);

    // Nothing changed, nothing to ask about.
    let mut clean = bench("clean");
    let outcome = run_main(&mut clean, "Dim n As Long\nn = 1 / 0");
    assert!(outcome.result.is_err());
    assert_eq!(clean.asked_to_keep, 0);
}

#[test]
fn every_refused_call_stops_and_changes_nothing_outside() {
    let calls = [
        "ActivePresentation.Save",
        "ActivePresentation.SaveAs \"other.pptx\"",
        "ActivePresentation.SaveCopyAs \"copy.pptx\"",
        "ActivePresentation.Export \"pictures\", \"PNG\"",
        "ActivePresentation.ExportAsFixedFormat \"out.pdf\", 2",
        "ActivePresentation.PrintOut",
        "ActivePresentation.Close",
        "ActivePresentation.FollowHyperlink \"https://example.org\"",
        "ActivePresentation.ApplyTemplate \"theme.potx\"",
        "ActivePresentation.Slides(1).Export \"slide.png\", \"PNG\"",
        "ActivePresentation.Slides.InsertFromFile \"other.pptx\", 0",
        "ActivePresentation.Slides(1).Shapes.AddPicture \"a.png\", False, True, 0, 0",
        "ActivePresentation.Slides(1).Shapes.AddMediaObject2 \"a.mp4\"",
        "ActivePresentation.Slides(1).Shapes.AddOLEObject",
        "ActivePresentation.Slides(1).Shapes(1).Fill.UserPicture \"a.png\"",
        "Debug.Print ActivePresentation.VBProject.Name",
        "Presentations.Open \"other.pptx\"",
        "Presentations.Add",
        "Application.Quit",
        "Debug.Print Application.FileDialog(1).Show",
    ];
    for call in calls {
        let path = blank_file("refused");
        let before = std::fs::read(&path).unwrap();
        let mut bench = bench_at(&path);
        let outcome = run_main(
            &mut bench,
            &format!("On Error Resume Next\n{call}\nDebug.Print \"went on\""),
        );
        let Err(VbaError::Refused { line, .. }) = outcome.result else {
            panic!("{call}: {:?}", outcome.result);
        };
        assert_eq!(line, 3, "{call}");
        assert!(bench.printed.is_empty(), "{call}");
        assert_eq!(std::fs::read(&path).unwrap(), before, "{call}");
        let left: Vec<_> = std::fs::read_dir(path.parent().unwrap())
            .unwrap()
            .map(|e| e.unwrap().file_name())
            .collect();
        assert_eq!(left, ["deck.pptx"], "{call}");
        assert!(!bench.edit.is_modified(), "{call}");
    }
}

#[test]
fn auto_open_never_runs() {
    let mut bench = bench("auto");
    let source = "Sub Auto_Open()\nMsgBox \"ran by itself\"\nEnd Sub\n\
                  Sub OnSlideShowPageChange()\nMsgBox \"ran on a page\"\nEnd Sub\n\
                  Sub Main()\nMsgBox \"asked for\"\nEnd Sub\n";
    assert_eq!(run_entry(&mut bench, source, "Main").result, Ok(()));
    assert_eq!(bench.shown, ["asked for"]);
}

#[test]
fn a_macro_run_from_a_shape_is_given_that_shape() {
    let mut bench = bench("clicked");
    let slide = slide_ids(&bench)[1];
    let shape = bench.edit.deck().objects(slide).unwrap()[0].shape;
    let source = "Sub Mark(chosen As Shape)\n\
                  chosen.TextFrame.TextRange.Text = chosen.Name\n\
                  End Sub\n\
                  Sub Plain()\nDebug.Print \"plain\"\nEnd Sub\n";
    let project = project(vec![module("Module1", ModuleKind::Standard, source)]);
    let clicked = Some((slide, shape));
    let outcome = run_on_deck(&project, "Mark", clicked, &mut bench, &Control::new()).unwrap();
    assert_eq!(outcome.result, Ok(()));
    assert_eq!(text_of(&bench, 1, "Box"), "Box");
    let outcome = run_on_deck(&project, "Plain", clicked, &mut bench, &Control::new()).unwrap();
    assert_eq!(outcome.result, Ok(()));
    assert_eq!(bench.printed, ["plain"]);
    let outcome = run_on_deck(&project, "Mark", None, &mut bench, &Control::new()).unwrap();
    assert!(matches!(outcome.result, Err(VbaError::NoSuchMacro { .. })));
}

#[test]
fn the_macros_a_user_can_choose_are_listed() {
    let source = "Sub Main()\nEnd Sub\n\
                  Sub Mark(s As Shape)\nEnd Sub\n\
                  Private Sub Hidden()\nEnd Sub\n\
                  Sub Two(a, b)\nEnd Sub\n\
                  Function Half()\nEnd Function\n";
    let project = project(vec![
        module("Module1", ModuleKind::Standard, source),
        module("Class1", ModuleKind::Class, "Sub Inner()\nEnd Sub\n"),
    ]);
    let found: Vec<(String, bool)> = kernkraft_vba::macros(&project)
        .unwrap()
        .into_iter()
        .map(|m| (m.name, m.takes_shape))
        .collect();
    assert_eq!(
        found,
        [
            ("Module1.Main".to_owned(), false),
            ("Module1.Mark".to_owned(), true)
        ]
    );
}

/// A quiz: a slide a question, the answer typed into a box, and the score
/// written on the last slide.
#[test]
fn a_quiz_runs_to_its_score() {
    let mut bench = bench("quiz");
    let source = "\
Dim score As Integer

Sub BuildQuiz()
    Dim questions, i As Integer
    questions = Array(\"2 + 2\", \"Capital of France\", \"7 x 6\")
    For i = 0 To UBound(questions)
        With ActivePresentation.Slides.Add(ActivePresentation.Slides.Count + 1, ppLayoutTitleOnly)
            .Shapes.Title.TextFrame.TextRange.Text = questions(i)
        End With
    Next i
End Sub

Sub Play()
    Dim answers, i As Integer, reply As String
    BuildQuiz
    answers = Array(\"4\", \"Paris\", \"42\")
    score = 0
    For i = 0 To 2
        With ActivePresentation.Slides(3 + i).Shapes.Title.TextFrame.TextRange
            reply = InputBox(.Text)
        End With
        If StrComp(reply, answers(i), vbTextCompare) = 0 Then score = score + 1
    Next i
    With ActivePresentation.Slides.Add(ActivePresentation.Slides.Count + 1, ppLayoutBlank)
        With .Shapes.AddTextbox(msoTextOrientationHorizontal, 100, 200, 400, 60)
            .Name = \"Score\"
            .TextFrame.TextRange.Text = \"You scored \" & score & \" of 3\"
            .TextFrame.TextRange.Font.Size = 40
            .TextFrame.TextRange.Font.Color.RGB = IIf(score > 1, RGB(0, 128, 0), vbRed)
        End With
    End With
    If MsgBox(\"Again?\", vbYesNo) = vbNo Then score = 0
End Sub
";
    bench.answers = ["4", "paris", "41"].map(str::to_owned).into();
    let outcome = run_entry(&mut bench, source, "Play");
    assert_eq!(outcome.result, Ok(()));
    assert_eq!(
        bench.shown,
        ["2 + 2", "Capital of France", "7 x 6", "Again?"]
    );
    assert_eq!(slide_ids(&bench).len(), 6);
    assert_eq!(text_of(&bench, 5, "Score"), "You scored 2 of 3");
    let slide = slide_ids(&bench)[5];
    let shape = bench.edit.deck().objects(slide).unwrap()[0].shape;
    let target = TextTarget {
        slide,
        shape,
        cell: None,
    };
    let start = TextPosition {
        paragraph: 0,
        offset: 0,
    };
    let colour = bench.edit.text_colour(target, start).unwrap().unwrap();
    assert_eq!(colour.rgb, 0x00_80_00);
    let style = bench
        .edit
        .selection_style(TextRange::caret(target, start))
        .unwrap();
    assert_eq!(style.size, Some(40.0));
}

/// The macro of `made/macros.pptm`, which PowerPoint wrote. It counts to 55
/// and writes the total into the last shape of the second slide.
#[test]
#[ignore = "needs KERN_REFERENCE_DIR"]
fn the_reference_macro_runs() {
    let Ok(folder) = std::env::var("KERN_REFERENCE_DIR") else {
        eprintln!("skipped: KERN_REFERENCE_DIR is not set");
        return;
    };
    let mut bench = bench_at(&Path::new(&folder).join("made/macros.pptm"));
    let bytes = bench.edit.deck().macro_project().unwrap().unwrap();
    let project = kernkraft_vba::Project::read(bytes, &Default::default()).unwrap();
    let outcome = run_on_deck(&project, "CountUp", None, &mut bench, &Control::new()).unwrap();
    assert_eq!(outcome.result, Ok(()));
    assert_eq!(bench.shown, ["Counted to 55"]);
    let slide = slide_ids(&bench)[1];
    let shape = bench
        .edit
        .deck()
        .objects(slide)
        .unwrap()
        .last()
        .unwrap()
        .shape;
    let target = TextTarget {
        slide,
        shape,
        cell: None,
    };
    assert_eq!(bench.edit.paragraphs(target).unwrap(), ["Total: 55"]);
    let fill = bench
        .edit
        .deck_mut()
        .object_details(slide, shape)
        .unwrap()
        .fill
        .unwrap();
    let kernkraft_pptx::Paint::Solid { colour } = fill.paint else {
        panic!("{:?}", fill.paint);
    };
    assert_eq!(colour.rgb, 0x00_80_00);
}

/// The label's caption and the text box's text on a deck with controls.
fn words(bench: &mut Bench) -> (String, String) {
    let held = bench.edit.deck_mut().controls(SlideId(256)).unwrap();
    (held[0].caption.clone(), held[1].text.clone())
}

#[test]
fn a_buttons_click_reaches_the_controls_of_its_slide() {
    let mut bench = bench_at(&common::controls::deck().file());
    let project = project(vec![module(
        "Slide1",
        ModuleKind::Document,
        "Option Explicit\n\
         Private Sub CommandButton1_Click()\n\
         Label1.Caption = \"Hello, \" & TextBox1.Text\n\
         End Sub\n",
    )]);
    bench
        .edit
        .apply(Op::Object {
            slide: SlideId(256),
            op: ObjectOp::SetControl {
                shape: 5,
                change: ControlChange {
                    text: Some("Ada".to_owned()),
                    ..ControlChange::default()
                },
            },
        })
        .unwrap();
    let outcome = run_on_deck(
        &project,
        "Slide1.CommandButton1_Click",
        None,
        &mut bench,
        &Control::new(),
    )
    .unwrap();
    assert_eq!(outcome.result, Ok(()));
    assert_eq!(words(&mut bench).0, "Hello, Ada");
    assert_eq!(bench.redrawn, [SlideId(256)]);
    // All the run changed is one step.
    bench.edit.undo().unwrap();
    assert_eq!(words(&mut bench), ("Label1".to_owned(), "Ada".to_owned()));
}

#[test]
fn controls_are_reached_by_every_way_powerpoint_offers() {
    let mut bench = bench_at(&common::controls::deck().file());
    let project = project(vec![
        module(
            "Slide1",
            ModuleKind::Document,
            "Sub Fill()\n\
             TextBox1 = \"typed\"\n\
             Me.Label1 = TextBox1\n\
             Debug.Print TypeName(Label1); \" \"; Label1; \" \"; CommandButton1.Caption\n\
             Label1.ForeColor = RGB(255, 0, 0)\n\
             Debug.Print Label1.ForeColor; Label1.BackColor\n\
             End Sub\n",
        ),
        module(
            "Module1",
            ModuleKind::Standard,
            "Sub Main()\n\
             Slide1.Fill\n\
             Slide1.Label1.Caption = Slide1.TextBox1.Value & \"!\"\n\
             With ActivePresentation.Slides(1)\n\
             .Shapes(\"TextBox1\").OLEFormat.Object.Text = \"by name\"\n\
             Debug.Print .Shapes.Count; .TextBox1.Text\n\
             End With\n\
             End Sub\n",
        ),
    ]);
    let outcome = run_on_deck(&project, "Main", None, &mut bench, &Control::new()).unwrap();
    assert_eq!(outcome.result, Ok(()));
    assert_eq!(
        bench.printed,
        ["Label typed Greet me", " 255 -2147483643 ", " 0 by name"]
    );
    assert_eq!(
        words(&mut bench),
        ("typed!".to_owned(), "by name".to_owned())
    );
}
