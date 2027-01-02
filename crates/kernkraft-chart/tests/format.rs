// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Number formats, with the results ECMA-376 Part 1, 18.8.30 and 18.8.31
//! give for them.

use kernkraft_chart::format::number;

#[test]
fn number_formats() {
    let table: &[(&str, f64, &str)] = &[
        ("General", 0.0, "0"),
        ("General", 1234.5, "1234.5"),
        ("General", -0.25, "-0.25"),
        ("General", 0.1 + 0.2, "0.3"),
        ("General", 123_456_789_012.0, "1.23457E+11"),
        ("", 5.28, "5.28"),
        ("0", 1234.567, "1235"),
        ("0.00", 1234.567, "1234.57"),
        ("#,##0", 1234.567, "1,235"),
        ("#,##0.00", -1234.567, "-1,234.57"),
        ("0%", 0.5, "50%"),
        ("0.00%", 0.12345, "12.35%"),
        ("0.00E+00", 12_345.678, "1.23E+04"),
        ("##0.0E+0", 12_345.0, "12.3E+3"),
        ("# ?/?", 5.25, "5 1/4"),
        ("# ??/??", 0.3125, " 5/16"),
        ("?/8", 0.5, "4/8"),
        ("####.#", 1234.59, "1234.6"),
        ("#.000", 8.9, "8.900"),
        ("0.#", 0.631, "0.6"),
        ("#.0#", 12.0, "12.0"),
        ("#.0#", 1234.568, "1234.57"),
        ("#,###", 12_000.0, "12,000"),
        ("#,", 12_000.0, "12"),
        ("0.0,,", 12_200_000.0, "12.2"),
        ("000-000", 123_456.0, "123-456"),
        ("$#,##0;($#,##0)", -1500.0, "($1,500)"),
        ("0;-0;\"none\"", 0.0, "none"),
        ("[$£-809]#,##0.00", 3.5, "£3.50"),
        ("\"about \"0\\ \"kg\"", 7.0, "about 7 kg"),
        ("[>=100]\"big\";0", 250.0, "big"),
        ("d-mmm-yy", 45_000.0, "15-Mar-23"),
        ("yyyy-mm-dd", 1.0, "1900-01-01"),
        ("yyyy-mm-dd", 61.0, "1900-03-01"),
        ("mmmm yyyy", 45_000.0, "March 2023"),
        ("dddd", 45_000.0, "Wednesday"),
        ("h:mm AM/PM", 0.75, "6:00 PM"),
        ("hh:mm:ss", 0.5 + 1.0 / 86_400.0, "12:00:01"),
        ("[h]:mm", 1.5, "36:00"),
        ("mm:ss", 90.0 / 86_400.0, "01:30"),
    ];
    let wrong: Vec<_> = table
        .iter()
        .filter_map(|&(code, value, expected)| {
            let got = number(code, value, false).text;
            (got != expected).then(|| format!("{code} of {value}: {got:?}, not {expected:?}"))
        })
        .collect();
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

#[test]
fn the_1904_date_system_and_a_named_colour() {
    assert_eq!(number("yyyy-mm-dd", 0.0, true).text, "1904-01-01");
    let red = number("0;[Red]-0", -3.0, false);
    assert_eq!((red.text.as_str(), red.colour), ("-3", Some([255, 0, 0])));
}

/// A code longer than a spreadsheet can hold asks `format!` for widths past
/// what it takes.
#[test]
fn an_overlong_code_shows_the_number_as_general() {
    let long = "0".repeat(70_000);
    for code in [
        format!("0.{long}"),
        format!("{}/8", "?".repeat(70_000)),
        format!("[{}]", "h".repeat(70_000)),
    ] {
        assert_eq!(number(&code, 1.5, false).text, "1.5");
    }
}
