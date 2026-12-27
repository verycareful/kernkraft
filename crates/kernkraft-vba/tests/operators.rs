// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! The type each operator works in, after the tables of MS-VBAL section
//! 5.6.9.

#![allow(clippy::unwrap_used)]

mod support;

use support::{error_of, printed, typed};

/// One variable of each type, holding a small value.
const VARIABLES: &str = "Dim y As Byte, b As Boolean, i As Integer, l As Long, g As Single
Dim d As Double, c As Currency, t As Date, s As String, q As LongLong
y = 7 : b = True : i = 3 : l = 5 : g = 1.5 : d = 2.5 : c = 4 : t = #1/10/2020# : s = \"6\" : q = 9
Dim e As Variant";

fn check(cases: &[(&str, &str)]) {
    let expressions: Vec<&str> = cases.iter().map(|c| c.0).collect();
    let got = typed(VARIABLES, &expressions);
    for ((expression, wanted), got) in cases.iter().zip(&got) {
        assert_eq!(got, wanted, "{expression}");
    }
    assert_eq!(got.len(), cases.len());
}

#[test]
fn addition_follows_the_table() {
    check(&[
        ("y + y", "Byte 14"),
        ("y + e", "Byte 7"),
        ("e + e", "Integer 0"),
        ("b + y", "Integer 6"),
        ("i + i", "Integer 6"),
        ("i + l", "Long 8"),
        ("l + q", "LongLong 14"),
        ("g + i", "Single 4.5"),
        ("g + l", "Double 6.5"),
        ("d + i", "Double 5.5"),
        ("s + i", "Double 9"),
        ("s + s", "String 66"),
        ("c + d", "Currency 6.5"),
        ("t + i", "Date 1/13/2020"),
        ("CDec(1) + d", "Decimal 3.5"),
        ("Null + i", "Null"),
    ]);
}

#[test]
fn subtraction_and_multiplication_follow_their_exceptions() {
    check(&[
        ("t - t", "Double 0"),
        ("t - i", "Date 1/7/2020"),
        ("y - y", "Byte 0"),
        ("c * d", "Double 10"),
        ("c * s", "Double 24"),
        ("c * i", "Currency 12"),
        ("t * e", "Double 0"),
        ("g * i", "Single 4.5"),
        ("Null * Null", "Null"),
    ]);
}

#[test]
fn division_and_power_follow_their_tables() {
    check(&[
        ("i / i", "Double 1"),
        ("y / y", "Double 1"),
        ("g / i", "Single 0.5"),
        ("g / l", "Double 0.3"),
        ("c / i", "Double 1.33333333333333"),
        ("CDec(1) / i", "Decimal 0.3333333333333333333333333333"),
        ("y \\ y", "Byte 1"),
        ("y \\ (e + 2)", "Integer 3"),
        ("i \\ d", "Integer 1"),
        ("d \\ l", "Long 0"),
        ("q \\ i", "LongLong 3"),
        ("7 Mod 2", "Integer 1"),
        ("-7 Mod 2", "Integer -1"),
        ("2.5 \\ 1", "Long 2"),
        ("i ^ i", "Double 27"),
        ("-2 ^ 2", "Double -4"),
        ("Null / 0", "Null"),
    ]);
    assert_eq!(error_of("Debug.Print 1 / 0"), 11);
    assert_eq!(error_of("Debug.Print 0 / 0"), 6);
    assert_eq!(error_of("Debug.Print 1 \\ 0.4"), 11);
    assert_eq!(error_of("Debug.Print 1 Mod 0"), 11);
    assert_eq!(error_of("Debug.Print 0 ^ -1"), 5);
}

#[test]
fn overflow_widens_only_a_variant() {
    assert_eq!(
        error_of("Dim i As Integer\ni = 32767\nDebug.Print i + i"),
        6
    );
    assert_eq!(error_of("Debug.Print 32767 + 1"), 6);
    assert_eq!(error_of("Dim y As Byte\nDebug.Print -CByte(1)"), 6);
    assert_eq!(
        typed(
            "Dim v As Variant, i As Integer\nv = 32767 : i = 1",
            &["v + i", "v * v * v * v * v"],
        ),
        ["Long 32768", "Double 3.77731676072671E+22"]
    );
}

#[test]
fn concatenation_and_negation() {
    check(&[
        ("i & l", "String 35"),
        ("s & Null", "String 6"),
        ("Null & Null", "Null"),
        ("e & \"x\"", "String x"),
        ("-b", "Integer 1"),
        ("-s", "Double -6"),
        ("-g", "Single -1.5"),
    ]);
}

#[test]
fn comparisons_follow_the_table() {
    check(&[
        ("i < l", "Boolean True"),
        ("b < 0", "Boolean True"),
        ("s = 6", "Boolean True"),
        ("\"10\" < \"9\"", "Boolean True"),
        ("\"a\" = \"A\"", "Boolean False"),
        ("e = 0", "Boolean True"),
        ("e = \"\"", "Boolean True"),
        ("g = 1.5", "Boolean True"),
        ("t > #1/9/2020#", "Boolean True"),
        ("Null = Null", "Null"),
    ]);
    // Between two `Variant`s a number is less than any string.
    assert_eq!(
        printed("Dim a, b\na = 10 : b = \"9\"\nDebug.Print a < b; a = b"),
        ["TrueFalse"]
    );
}

#[test]
fn logical_operators_follow_the_table() {
    check(&[
        ("y And y", "Byte 7"),
        ("b And b", "Boolean True"),
        ("i Or y", "Integer 7"),
        ("l Xor i", "Long 6"),
        ("d And l", "Long 0"),
        ("q Or i", "LongLong 11"),
        ("Not y", "Byte 248"),
        ("Not b", "Boolean False"),
        ("Not i", "Integer -4"),
        ("Not d", "Long -3"),
        ("Null And False", "Boolean False"),
        ("Null And True", "Null"),
        ("Null Or True", "Boolean True"),
        ("Null Or False", "Null"),
        ("Null Xor True", "Null"),
        ("False Imp Null", "Boolean True"),
        ("Null Imp True", "Boolean True"),
        ("True Imp Null", "Null"),
        ("5 Eqv 3", "Integer -7"),
        ("Not Null", "Null"),
    ]);
}

#[test]
fn like_and_is() {
    assert_eq!(
        printed(
            "Debug.Print \"aBBBa\" Like \"a*a\"; \"F\" Like \"[A-Z]\"; \"F\" Like \"[!A-Z]\"\n\
             Debug.Print \"a2a\" Like \"a#a\"; \"aM5b\" Like \"a[L-P]#[!c-e]\"; \"BAT123khg\" Like \"B?T*\"\n\
             Dim a As New Collection, b As Collection\nSet b = a\nDebug.Print a Is b; a Is Nothing"
        ),
        ["TrueTrueFalse", "TrueTrueTrue", "TrueFalse"]
    );
    assert_eq!(error_of("Debug.Print \"a\" Like \"[\""), 93);
}

#[test]
fn coercion_rounds_halves_to_even_and_checks_ranges() {
    assert_eq!(
        printed("Dim l As Long\nl = 2.5 : Debug.Print l\nl = 3.5 : Debug.Print l\nl = \"-1,234\" : Debug.Print l"),
        [" 2 ", " 4 ", "-1234 "]
    );
    assert_eq!(error_of("Dim i As Integer\ni = 40000"), 6);
    assert_eq!(error_of("Dim i As Integer\ni = \"x\""), 13);
    assert_eq!(error_of("Dim i As Integer\ni = Null"), 94);
}
