// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! The VBA library's text, maths and date procedures.

#![allow(clippy::unwrap_used)]

mod support;

use support::{error_of, printed};

/// Each expression printed as text.
fn texts(expressions: &[&str]) -> Vec<String> {
    let body: String = expressions
        .iter()
        .map(|e| format!("Debug.Print CStr({e})\n"))
        .collect();
    printed(&body)
}

fn check(cases: &[(&str, &str)]) {
    let got = texts(&cases.iter().map(|c| c.0).collect::<Vec<_>>());
    for ((expression, wanted), got) in cases.iter().zip(&got) {
        assert_eq!(got, wanted, "{expression}");
    }
}

#[test]
fn string_functions() {
    check(&[
        ("Len(\"héllo\")", "5"),
        (
            "Left(\"slide\", 2) & Right(\"slide\", 2) & Mid(\"slide\", 2, 3)",
            "sldelid",
        ),
        ("Mid(\"abc\", 9)", ""),
        ("UCase(\"abç\") & LCase(\"ABÇ\")", "ABÇabç"),
        ("\"[\" & Trim(\"  a b  \") & \"]\"", "[a b]"),
        ("InStr(\"banana\", \"an\")", "2"),
        ("InStr(3, \"banana\", \"an\")", "4"),
        ("InStr(1, \"ABC\", \"b\", vbTextCompare)", "2"),
        ("InStrRev(\"banana\", \"an\")", "4"),
        ("Replace(\"aaa\", \"a\", \"bb\", 1, 2)", "bbbba"),
        ("Join(Split(\"a,b,c\", \",\"), \"+\")", "a+b+c"),
        ("UBound(Split(\"\", \",\"))", "-1"),
        (
            "Join(Filter(Array(\"ab\", \"cd\", \"ae\"), \"a\"))",
            "ab ae",
        ),
        (
            "StrReverse(\"abc\") & Space(2) & String(3, \"x\")",
            "cba  xxx",
        ),
        ("StrComp(\"a\", \"B\", vbTextCompare)", "-1"),
        (
            "Asc(\"A\") & \" \" & Chr(66) & \" \" & AscW(ChrW(8364)) & \" \" & Asc(Chr(128))",
            "65 B 8364 128",
        ),
        ("Val(\"  12.5 kg\") + Val(\"x\") + Val(\"&H10\")", "28.5"),
        ("Str(5) & Str(-0.5)", " 5-.5"),
        ("Hex(255) & Hex(-1) & Oct(8)", "FFFFFF10"),
        ("StrConv(\"ada LOVELACE\", vbProperCase)", "Ada Lovelace"),
    ]);
    assert_eq!(error_of("Debug.Print Left(\"a\", -1)"), 5);
}

#[test]
fn format_writes_numbers_and_dates() {
    check(&[
        ("Format(1234.567, \"#,##0.00\")", "1,234.57"),
        ("Format(0.5, \"0%\")", "50%"),
        ("Format(7, \"000\")", "007"),
        ("Format(-3.5, \"0.0;(0.0)\")", "(3.5)"),
        ("Format(0, \"0;-0;zero\")", "zero"),
        ("Format(1234.5, \"Standard\")", "1,234.50"),
        ("Format(12345, \"0.00E+00\")", "1.23E+04"),
        ("Format(2.675, \"0.00\")", "2.68"),
        (
            "Format(#3/14/2026 3:09:26 PM#, \"yyyy-mm-dd hh:nn:ss\")",
            "2026-03-14 15:09:26",
        ),
        (
            "Format(#3/14/2026#, \"dddd, mmmm d, yyyy\")",
            "Saturday, March 14, 2026",
        ),
        ("Format(#3:05:00 PM#, \"h:mm AM/PM\")", "3:05 PM"),
        ("Format(\"abc\", \">\")", "ABC"),
        ("FormatNumber(-1234.5, 1)", "-1,234.5"),
        ("FormatCurrency(-2)", "($2.00)"),
        ("FormatPercent(0.125, 1)", "12.5%"),
    ]);
}

#[test]
fn maths() {
    check(&[
        ("Int(-2.5) & Fix(-2.5) & Abs(-3) & Sgn(-9)", "-3-23-1"),
        ("Round(2.5) & Round(3.5) & Round(1.25, 1)", "241.2"),
        ("Sqr(16) + Exp(0) + Log(1) + Cos(0)", "6"),
        ("CInt(\"12\") + CLng(1.5) + CByte(True)", "269"),
        ("CBool(\"True\") & CDbl(\"1e2\")", "True100"),
    ]);
    // The first two values of an unseeded generator.
    assert_eq!(
        printed("Debug.Print Format(Rnd, \"0.0000000\"); \" \"; Format(Rnd, \"0.000000\")"),
        ["0.7055475 0.533424"]
    );
    assert_eq!(error_of("Debug.Print Sqr(-1)"), 5);
    assert_eq!(error_of("Debug.Print Log(0)"), 5);
}

#[test]
fn dates_read_the_hosts_clock() {
    check(&[
        (
            "Year(Now) & \"-\" & Month(Date) & \"-\" & Day(Now)",
            "2026-3-14",
        ),
        (
            "Hour(Time) & \":\" & Minute(Now) & \":\" & Second(Now)",
            "15:9:26",
        ),
        ("Weekday(Date)", "7"),
        ("DateSerial(2024, 2, 29) + 1", "3/1/2024"),
        ("DateSerial(2026, 13, 0)", "12/31/2026"),
        ("TimeSerial(25, 0, 0)", "12/31/1899 1:00:00 AM"),
        ("DateAdd(\"m\", 1, #1/31/2024#)", "2/29/2024"),
        ("DateDiff(\"d\", #1/1/2024#, #3/1/2024#)", "60"),
        ("DateDiff(\"h\", #1:59:00 AM#, #2:00:00 AM#)", "1"),
        ("DatePart(\"y\", #12/31/2024#)", "366"),
        ("CDate(\"2026-03-14\")", "3/14/2026"),
        ("MonthName(3) & WeekdayName(1, True)", "MarchSun"),
        ("TypeName(Timer)", "Single"),
    ]);
}
