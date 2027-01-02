// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Dates that follow the system's short date (ECMA-376 Part 1, 18.8.30,
//! formats 14 and 22), and the patterns a system gives.

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use common::{chart, parse};
use kernkraft_chart::format::number;
use kernkraft_chart::{read, ShortDate};

/// 15 March 2023 at noon, as a serial of the 1900 date system.
const MARCH_15_NOON: f64 = 45_000.5;

const DATED: &str = "<c:lineChart><c:grouping val=\"standard\"/>\
<c:ser><c:idx val=\"0\"/><c:order val=\"0\"/>\
<c:cat><c:numRef><c:f>Sheet1!$A$2:$A$3</c:f><c:numCache><c:formatCode>m/d/yyyy</c:formatCode><c:ptCount val=\"2\"/><c:pt idx=\"0\"><c:v>45000</c:v></c:pt><c:pt idx=\"1\"><c:v>45031</c:v></c:pt></c:numCache></c:numRef></c:cat>\
<c:val><c:numRef><c:f>Sheet1!$B$2:$B$3</c:f><c:numCache><c:formatCode>m/d/yyyy</c:formatCode><c:ptCount val=\"2\"/><c:pt idx=\"0\"><c:v>45000</c:v></c:pt><c:pt idx=\"1\"><c:v>45031</c:v></c:pt></c:numCache></c:numRef></c:val>\
</c:ser><c:axId val=\"1\"/><c:axId val=\"2\"/></c:lineChart>";

fn shown(pattern: &str, code: &str) -> String {
    let dates = ShortDate::parse(pattern).unwrap();
    number(&dates.localise(code), MARCH_15_NOON, false).text
}

#[test]
fn each_system_pattern_shows_its_order_and_separators() {
    let table = [
        ("dd/MM/yyyy", "15/03/2023"),
        ("M/d/yy", "3/15/23"),
        ("yyyy-MM-dd", "2023-03-15"),
        ("d.M.y", "15.3.2023"),
        ("d.MM.yy 'г'.", "15.03.23 г."),
        ("dd-MMM-yy", "15-Mar-23"),
        ("yyyy. M. d.", "2023. 3. 15."),
    ];
    for (pattern, date) in table {
        assert_eq!(shown(pattern, "m/d/yyyy"), date, "{pattern}");
    }
    assert_eq!(shown("dd/MM/yyyy", "M/D/YYYY h:mm"), "15/03/2023 12:00");
}

#[test]
fn a_format_the_file_chose_is_not_changed() {
    assert_eq!(shown("dd/MM/yyyy", "mmm yy"), "Mar 23");
    assert_eq!(shown("dd/MM/yyyy", "yyyy-mm-dd"), "2023-03-15");
    assert_eq!(shown("dd/MM/yyyy", "m/d/yyyy;@"), "3/15/2023");
}

#[test]
fn a_pattern_that_is_no_short_date_is_refused() {
    for pattern in [
        "",
        "MM/yyyy",
        "dd/MM",
        "EEE d/M/y",
        "d/M/y G",
        "dd/MM/yyyy 'unclosed",
        "ddd/MM/yyyy",
    ] {
        assert_eq!(ShortDate::parse(pattern), None, "{pattern}");
    }
}

#[test]
fn a_chart_is_read_with_the_systems_dates() {
    let dates = ShortDate::parse("dd/MM/yyyy").unwrap();
    let part = parse(&chart(DATED, ""));
    let model = read(&part, None, Some(&dates)).unwrap();
    let series = &model.groups[0].series[0];
    assert_eq!(
        series.categories,
        ["15/03/2023", "15/04/2023"].map(|d| Some(d.to_owned()))
    );
    assert_eq!(series.value_format.as_deref(), Some("dd\\/mm\\/yyyy"));
    let as_filed = read(&part, None, None).unwrap();
    assert_eq!(
        as_filed.groups[0].series[0].categories[0].as_deref(),
        Some("3/15/2023")
    );
}
