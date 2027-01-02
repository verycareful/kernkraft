// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Reading a chart part, from its caches and from its workbook (ECMA-376
//! Part 1, 21.2 and 18.3).

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use common::{chart, parse, workbook};
use kernkraft_chart::model::{Grouping, LegendPlace, Plot};
use kernkraft_chart::{read, ChartError};

const CACHED: &str = "<c:barChart><c:barDir val=\"bar\"/><c:grouping val=\"stacked\"/>\
<c:ser><c:idx val=\"0\"/><c:order val=\"0\"/>\
<c:tx><c:strRef><c:f>Sheet1!$B$1</c:f><c:strCache><c:ptCount val=\"1\"/><c:pt idx=\"0\"><c:v>North</c:v></c:pt></c:strCache></c:strRef></c:tx>\
<c:cat><c:numRef><c:f>Sheet1!$A$2:$A$4</c:f><c:numCache><c:formatCode>mmm yy</c:formatCode><c:ptCount val=\"3\"/><c:pt idx=\"0\"><c:v>45000</c:v></c:pt><c:pt idx=\"1\"><c:v>45031</c:v></c:pt></c:numCache></c:numRef></c:cat>\
<c:val><c:numRef><c:f>Sheet1!$B$2:$B$4</c:f><c:numCache><c:formatCode>General</c:formatCode><c:ptCount val=\"3\"/><c:pt idx=\"0\"><c:v>4.5</c:v></c:pt><c:pt idx=\"2\"><c:v>-1</c:v></c:pt></c:numCache></c:numRef></c:val>\
</c:ser><c:overlap val=\"100\"/><c:axId val=\"1\"/><c:axId val=\"2\"/></c:barChart>";

const UNCACHED: &str = "<c:lineChart><c:grouping val=\"standard\"/>\
<c:ser><c:idx val=\"0\"/><c:order val=\"0\"/>\
<c:tx><c:strRef><c:f>'Sheet1'!$B$1</c:f></c:strRef></c:tx>\
<c:cat><c:strRef><c:f>Sheet1!$A$2:$A$4</c:f></c:strRef></c:cat>\
<c:val><c:numRef><c:f>Sheet1!$B$2:$B$4</c:f></c:numRef></c:val>\
</c:ser><c:axId val=\"1\"/><c:axId val=\"2\"/></c:lineChart>";

#[test]
fn a_cached_chart_is_read_as_it_is_drawn() {
    let model = read(
        &parse(&chart(
            CACHED,
            "<c:legend><c:legendPos val=\"b\"/></c:legend>",
        )),
        None,
        None,
    )
    .unwrap();
    let group = &model.groups[0];
    assert_eq!(
        (group.plot, group.grouping, group.horizontal, group.overlap),
        (Plot::Bar, Grouping::Stacked, true, 100.0)
    );
    let series = &group.series[0];
    assert_eq!(series.name.as_deref(), Some("North"));
    assert_eq!(series.values, [Some(4.5), None, Some(-1.0)]);
    assert_eq!(
        series.categories,
        [Some("Mar 23".to_owned()), Some("Apr 23".to_owned()), None]
    );
    assert_eq!(group.axes, [1, 2]);
    assert_eq!(model.legend.unwrap().place, LegendPlace::Bottom);
}

#[test]
fn a_chart_with_no_cache_reads_its_workbook() {
    let cells = [
        ["", "North"],
        ["Spring", "4.5"],
        ["Summer", "2"],
        ["Autumn", ""],
    ];
    let book = workbook(&cells);
    let model = read(&parse(&chart(UNCACHED, "")), Some(&book), None).unwrap();
    let series = &model.groups[0].series[0];
    assert_eq!(series.name.as_deref(), Some("North"));
    assert_eq!(
        series.categories,
        ["Spring", "Summer", "Autumn"].map(|s| Some(s.to_owned()))
    );
    assert_eq!(series.values, [Some(4.5), Some(2.0), None]);
}

#[test]
fn a_chart_with_neither_has_no_points() {
    let model = read(&parse(&chart(UNCACHED, "")), None, None).unwrap();
    assert!(model.groups[0].series[0].values.is_empty());
}

#[test]
fn another_part_is_not_a_chart() {
    let other = parse("<a xmlns=\"urn:x\"/>");
    assert!(matches!(
        read(&other, None, None),
        Err(ChartError::NotAChart)
    ));
}
