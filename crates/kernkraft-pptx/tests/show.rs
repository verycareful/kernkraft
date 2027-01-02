// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! The slide show's moves (ECMA-376 Part 1, 19.2 and 19.5, and the link
//! actions of DrawingML, 21.1.2.3.5), worked out by hand.

#![allow(clippy::unwrap_used)]

mod common;

use common::{shape, xfrm, Builder, Slide, RED};
use kernkraft_pptx::{Blank, Deck, Origin, Refusal, Show, ShowMove, ShowStart, SlideId};

const FIRST: SlideId = SlideId(256);
const SECOND: SlideId = SlideId(257);
const THIRD: SlideId = SlideId(258);

fn plain(id: u32) -> String {
    shape(id, "", &format!("{}{RED}", xfrm(10, 10, 100, 50)), "")
}

fn hidden(shapes: &str) -> Slide {
    let mut slide = Slide::with(shapes);
    slide.attributes = "show=\"0\"".to_owned();
    slide
}

/// A shape that acts when clicked, `rel` the relationship it names.
fn button(id: u32, action: &str, rel: &str) -> String {
    let action = if action.is_empty() {
        String::new()
    } else {
        format!(" action=\"{action}\"")
    };
    let click = format!("<a:hlinkClick r:id=\"{rel}\"{action}/>");
    plain(id).replace(
        &format!("name=\"Shape {id}\"/>"),
        &format!("name=\"Shape {id}\">{click}</p:cNvPr>"),
    )
}

fn related(mut slide: Slide, id: &str, kind: &str, target: &str) -> Slide {
    slide
        .rels
        .push((id.to_owned(), kind.to_owned(), target.to_owned()));
    slide
}

/// A slide whose shape 2 appears on a click.
fn animated() -> Slide {
    let mut slide = Slide::with(&plain(2));
    slide.after = "<p:timing><p:tnLst><p:par><p:cTn id=\"1\" dur=\"indefinite\" nodeType=\"tmRoot\"><p:childTnLst>\
        <p:seq><p:cTn id=\"2\" dur=\"indefinite\" nodeType=\"mainSeq\"><p:childTnLst>\
        <p:par><p:cTn id=\"3\" fill=\"hold\"><p:stCondLst><p:cond delay=\"indefinite\"/></p:stCondLst><p:childTnLst>\
        <p:par><p:cTn id=\"4\" fill=\"hold\"><p:stCondLst><p:cond delay=\"0\"/></p:stCondLst><p:childTnLst>\
        <p:set><p:cBhvr><p:cTn id=\"5\" dur=\"1\" fill=\"hold\"/><p:tgtEl><p:spTgt spid=\"2\"/></p:tgtEl>\
        <p:attrNameLst><p:attrName>style.visibility</p:attrName></p:attrNameLst></p:cBhvr>\
        <p:to><p:strVal val=\"visible\"/></p:to></p:set>\
        </p:childTnLst></p:cTn></p:par></p:childTnLst></p:cTn></p:par>\
        </p:childTnLst></p:cTn></p:seq></p:childTnLst></p:cTn></p:par></p:tnLst></p:timing>"
        .to_owned();
    slide
}

fn start(builder: &Builder, from: Option<SlideId>) -> (Deck, Show) {
    let mut deck = builder.open();
    let start = ShowStart {
        from,
        ..ShowStart::default()
    };
    let (show, _) = Show::start(&mut deck, start).unwrap();
    (deck, show)
}

fn arrives(found: &ShowMove, id: SlideId) {
    assert!(
        matches!(found, ShowMove::Slide { to, .. } if *to == id),
        "{found:?} does not arrive at {id:?}"
    );
}

fn three() -> Builder {
    Builder::new(vec![
        Slide::with(&plain(2)),
        hidden(&plain(2)),
        Slide::with(&plain(2)),
    ])
}

#[test]
fn hidden_slides_are_skipped_unless_jumped_to() {
    let (mut deck, mut show) = start(&three(), None);
    arrives(&show.next(&mut deck).unwrap(), THIRD);
    arrives(&show.previous(&mut deck).unwrap(), FIRST);
    arrives(&show.go_to(&mut deck, SECOND).unwrap(), SECOND);
    arrives(&show.next(&mut deck).unwrap(), THIRD);
}

#[test]
fn the_last_slide_ends_on_black_and_then_leaves() {
    let (mut deck, mut show) = start(&three(), Some(THIRD));
    assert_eq!(show.next(&mut deck).unwrap(), ShowMove::End);
    assert_eq!(show.slide(), None);
    assert_eq!(show.next(&mut deck).unwrap(), ShowMove::Exit);
    arrives(&show.previous(&mut deck).unwrap(), THIRD);
}

#[test]
fn previous_returns_to_the_end_state_of_the_slide_before() {
    let builder = Builder::new(vec![animated(), Slide::with(&plain(2))]);
    let (mut deck, mut show) = start(&builder, None);
    assert_eq!(show.state().step, 0);
    assert_eq!(show.next(&mut deck).unwrap(), ShowMove::Step);
    assert_eq!(show.state().step, 1);
    arrives(&show.next(&mut deck).unwrap(), SECOND);
    arrives(&show.previous(&mut deck).unwrap(), FIRST);
    assert_eq!(show.state().step, 1);
    assert_eq!(show.previous(&mut deck).unwrap(), ShowMove::Step);
    assert_eq!(show.state().step, 0);
}

#[test]
fn a_blank_screen_swallows_the_next_key() {
    let (mut deck, mut show) = start(&three(), None);
    assert_eq!(
        show.blank(Blank::Black),
        ShowMove::Blank(Some(Blank::Black))
    );
    assert_eq!(show.next(&mut deck).unwrap(), ShowMove::Blank(None));
    assert_eq!(show.slide(), Some(FIRST));
}

#[test]
fn a_clicked_button_jumps_and_returns_to_the_last_viewed() {
    let first = related(
        Slide::with(&button(2, "ppaction://hlinksldjump", "rId7")),
        "rId7",
        "slide",
        "slide3.xml",
    );
    let third = Slide::with(&button(
        3,
        "ppaction://hlinkshowjump?jump=lastslideviewed",
        "",
    ));
    let builder = Builder::new(vec![first, Slide::with(&plain(2)), third]);
    let (mut deck, mut show) = start(&builder, None);
    let found = show.click(&mut deck, Origin::Slide, 2, None).unwrap();
    arrives(&found, THIRD);
    let found = show.click(&mut deck, Origin::Slide, 3, None).unwrap();
    arrives(&found, FIRST);
}

#[test]
fn a_link_to_a_program_is_never_run() {
    let slide = related(
        Slide::with(&format!(
            "{}{}{}",
            button(2, "ppaction://program", "rId7"),
            button(3, "ppaction://macro?name=Boom", ""),
            button(4, "", "rId8")
        )),
        "rId7",
        "hyperlink",
        "file:///usr/bin/rm\" TargetMode=\"External",
    );
    let slide = related(
        slide,
        "rId8",
        "hyperlink",
        "https://example.org/\" TargetMode=\"External",
    );
    let (mut deck, mut show) = start(&Builder::new(vec![slide, Slide::with("")]), None);
    let mut click = |id| show.click(&mut deck, Origin::Slide, id, None).unwrap();
    assert_eq!(click(2), ShowMove::Refused(Refusal::Program));
    assert_eq!(
        click(3),
        ShowMove::Refused(Refusal::Macro("Boom".to_owned()))
    );
    assert_eq!(click(4), ShowMove::Url("https://example.org/".to_owned()));
    assert_eq!(show.slide(), Some(FIRST));
}

#[test]
fn a_custom_show_plays_its_slides_in_its_order() {
    let mut builder = Builder::new(vec![
        Slide::with(&plain(2)),
        Slide::with(&plain(2)),
        Slide::with(&plain(2)),
    ]);
    builder.presentation_extra = "<p:custShowLst><p:custShow name=\"back\" id=\"0\"><p:sldLst>\
        <p:sld r:id=\"rId4\"/><p:sld r:id=\"rId2\"/></p:sldLst></p:custShow></p:custShowLst>"
        .to_owned();
    let mut deck = builder.open();
    let start = ShowStart {
        custom: Some(0),
        ..ShowStart::default()
    };
    let (mut show, first) = Show::start(&mut deck, start).unwrap();
    arrives(&first, THIRD);
    arrives(&show.next(&mut deck).unwrap(), FIRST);
    assert_eq!(show.next(&mut deck).unwrap(), ShowMove::End);
}

#[test]
fn a_click_on_linked_words_follows_their_link() {
    let body = "<p:txBody><a:bodyPr/><a:p><a:r><a:rPr><a:hlinkClick r:id=\"rId7\" \
        action=\"ppaction://hlinksldjump\"/></a:rPr><a:t>over there</a:t></a:r></a:p></p:txBody></p:sp>";
    let text = shape(2, "", &xfrm(10, 10, 300, 100), "").replace("</p:sp>", body);
    let first = related(Slide::with(&text), "rId7", "slide", "slide3.xml");
    let builder = Builder::new(vec![first, Slide::with(""), Slide::with("")]);
    let (mut deck, mut show) = start(&builder, None);
    // The first line stands below the box's top inset of 3.6 points.
    let found = show
        .click(&mut deck, Origin::Slide, 2, Some((25.0, 24.0)))
        .unwrap();
    arrives(&found, THIRD);
}

#[test]
fn a_slide_zoom_goes_there_and_comes_back() {
    let zoom = format!(
        "<mc:AlternateContent xmlns:mc=\"http://schemas.openxmlformats.org/markup-compatibility/2006\">\
         <mc:Choice xmlns:pslz=\"http://schemas.microsoft.com/office/powerpoint/2016/slidezoom\" Requires=\"pslz\">\
         <p:graphicFrame><p:nvGraphicFramePr><p:cNvPr id=\"4\" name=\"Zoom\"/><p:cNvGraphicFramePr/><p:nvPr/></p:nvGraphicFramePr>\
         <p:xfrm><a:off x=\"0\" y=\"0\"/><a:ext cx=\"127000\" cy=\"127000\"/></p:xfrm>\
         <a:graphic><a:graphicData uri=\"http://schemas.microsoft.com/office/powerpoint/2016/slidezoom\">\
         <pslz:sldZm><pslz:sldZmObj sldId=\"258\" cId=\"0\"><pslz:zmPr id=\"{{1}}\" returnToParent=\"1\"/>\
         </pslz:sldZmObj></pslz:sldZm></a:graphicData></a:graphic></p:graphicFrame></mc:Choice>\
         <mc:Fallback>{}</mc:Fallback></mc:AlternateContent>",
        plain(4)
    );
    let builder = Builder::new(vec![Slide::with(&zoom), Slide::with(""), Slide::with("")]);
    let (mut deck, mut show) = start(&builder, None);
    let found = show.click(&mut deck, Origin::Slide, 4, None).unwrap();
    arrives(&found, THIRD);
    arrives(&show.next(&mut deck).unwrap(), FIRST);
}

#[test]
fn a_kiosk_loops_and_takes_no_bare_click() {
    let mut builder = three();
    builder.parts.push((
        "ppt/presProps.xml".to_owned(),
        format!(
            "<p:presentationPr xmlns:p=\"{}\"><p:showPr><p:kiosk/></p:showPr></p:presentationPr>",
            common::P
        )
        .into_bytes(),
    ));
    builder.presentation_rels.push((
        "rId50".to_owned(),
        "presProps".to_owned(),
        "presProps.xml".to_owned(),
    ));
    let (mut deck, mut show) = start(&builder, Some(THIRD));
    assert_eq!(show.click_through(&mut deck).unwrap(), ShowMove::Stay);
    arrives(&show.next(&mut deck).unwrap(), FIRST);
}

#[test]
fn a_link_after_a_field_is_found_by_what_the_field_shows() {
    let body = "<p:txBody><a:bodyPr/><a:p><a:fld id=\"{1}\" type=\"slidenum\"><a:t>0000000000</a:t></a:fld>\
        <a:r><a:rPr><a:hlinkClick r:id=\"rId7\" action=\"ppaction://hlinksldjump\"/></a:rPr>\
        <a:t>over there</a:t></a:r></a:p></p:txBody></p:sp>";
    let text = shape(2, "", &xfrm(10, 10, 300, 100), "").replace("</p:sp>", body);
    let first = related(Slide::with(&text), "rId7", "slide", "slide3.xml");
    let builder = Builder::new(vec![first, Slide::with(""), Slide::with("")]);
    let (mut deck, mut show) = start(&builder, None);
    let found = show
        .click(&mut deck, Origin::Slide, 2, Some((45.0, 24.0)))
        .unwrap();
    arrives(&found, THIRD);
}
