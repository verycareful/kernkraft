// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Audio and video on a slide: the picture's `a:videoFile` and `p14:media`
//! (MS-PPTX 2.3.3), the captions of MS-PPTX 2017/3 and the playback settings
//! of the timing (ECMA-376 Part 1, 19.5.2 and 19.5.94).

#![allow(clippy::unwrap_used)]

mod common;

use common::{Builder, Slide};
use kernkraft_pptx::{ClipKind, ClipSource, ClipStart, Deck, PptxError, SlideId};

const SLIDE: SlideId = SlideId(256);
const R2007: &str = "http://schemas.microsoft.com/office/2007/relationships/media";
const TRACK: &str = "http://schemas.microsoft.com/office/2017/04/relationships/track";

fn picture(id: u32, media: &str) -> String {
    format!(
        "<p:pic><p:nvPicPr><p:cNvPr id=\"{id}\" name=\"film\"/><p:cNvPicPr/><p:nvPr>{media}</p:nvPr></p:nvPicPr>\
         <p:blipFill><a:stretch><a:fillRect/></a:stretch></p:blipFill>\
         <p:spPr><a:xfrm><a:off x=\"0\" y=\"0\"/><a:ext cx=\"1270000\" cy=\"635000\"/></a:xfrm></p:spPr></p:pic>"
    )
}

fn embedded() -> String {
    "<a:videoFile r:link=\"rId3\"/><p:extLst><p:ext uri=\"{DAA4B4D4-6D71-4841-9C94-3DE7FCFB9230}\">\
     <p14:media xmlns:p14=\"http://schemas.microsoft.com/office/powerpoint/2010/main\" r:embed=\"rId2\">\
     <p14:trim st=\"500\" end=\"1500\"/><p14:fade in=\"250\"/></p14:media></p:ext>\
     <p:ext uri=\"{4}\"><p173:tracksInfo xmlns:p173=\"http://schemas.microsoft.com/office/powerpoint/2017/3/main\">\
     <p173:trackLst><p173:track id=\"{1}\" label=\"English\" lang=\"en-GB\" r:embed=\"rId4\"/></p173:trackLst>\
     </p173:tracksInfo></p:ext></p:extLst>"
        .to_owned()
}

/// A video played automatically, looped, at half volume, across 3 slides.
const TIMING: &str = "<p:timing><p:tnLst><p:par><p:cTn id=\"1\" dur=\"indefinite\" nodeType=\"tmRoot\"><p:childTnLst>\
    <p:seq><p:cTn id=\"2\" dur=\"indefinite\" nodeType=\"mainSeq\"><p:childTnLst>\
    <p:par><p:cTn id=\"3\" fill=\"hold\"><p:childTnLst><p:par><p:cTn id=\"4\" fill=\"hold\"><p:childTnLst>\
    <p:par><p:cTn id=\"5\" presetID=\"1\" presetClass=\"mediacall\" nodeType=\"afterEffect\" fill=\"hold\"><p:childTnLst>\
    <p:cmd type=\"call\" cmd=\"playFrom(0.0)\"><p:cBhvr><p:cTn id=\"6\" dur=\"1\" fill=\"hold\"/><p:tgtEl><p:spTgt spid=\"2\"/></p:tgtEl></p:cBhvr></p:cmd>\
    </p:childTnLst></p:cTn></p:par></p:childTnLst></p:cTn></p:par></p:childTnLst></p:cTn></p:par>\
    </p:childTnLst></p:cTn></p:seq>\
    <p:video fullScrn=\"1\"><p:cMediaNode vol=\"50000\" numSld=\"3\" showWhenStopped=\"0\"><p:cTn id=\"7\" repeatCount=\"indefinite\" fill=\"hold\"/>\
    <p:tgtEl><p:spTgt spid=\"2\"/></p:tgtEl></p:cMediaNode></p:video>\
    </p:childTnLst></p:cTn></p:par></p:tnLst></p:timing>";

fn deck(media: &str, rels: &[(&str, &str, &str)]) -> Deck {
    let mut slide = Slide::with(&picture(2, media));
    slide.after = TIMING.to_owned();
    for &(id, kind, target) in rels {
        slide
            .rels
            .push((id.to_owned(), kind.to_owned(), target.to_owned()));
    }
    let mut builder = Builder::new(vec![slide]);
    builder
        .parts
        .push(("ppt/media/media1.mp4".to_owned(), (0..100u8).collect()));
    builder
        .parts
        .push(("ppt/media/track1.vtt".to_owned(), b"WEBVTT\n".to_vec()));
    builder.open()
}

fn film() -> Deck {
    deck(
        &embedded(),
        &[
            ("rId2", R2007, "../media/media1.mp4"),
            ("rId3", "video", "../media/media1.mp4"),
            ("rId4", TRACK, "../media/track1.vtt"),
        ],
    )
}

#[test]
fn a_video_is_listed_with_its_settings() {
    let found = film().media(SLIDE).unwrap();
    assert_eq!(found.len(), 1);
    let clip = &found[0];
    assert_eq!((clip.shape, clip.kind), (2, ClipKind::Video));
    assert_eq!(
        clip.source,
        ClipSource::Embedded {
            content_type: "video/mp4".to_owned(),
            size: 100
        }
    );
    assert_eq!((clip.trim_start, clip.trim_end), (500.0, 1500.0));
    assert_eq!((clip.fade_in, clip.fade_out), (250.0, 0.0));
    assert_eq!(clip.volume, 0.5);
    assert!(!clip.mute);
    assert!(clip.looping);
    assert_eq!(clip.across_slides, 3);
    assert!(clip.hide_when_stopped);
    assert!(clip.full_screen);
    assert_eq!(clip.start, ClipStart::Automatically);
    assert_eq!(clip.captions.len(), 1);
    assert_eq!(
        (&*clip.captions[0].label, &*clip.captions[0].language),
        ("English", "en-GB")
    );
}

#[test]
fn bytes_are_read_by_range() {
    let mut deck = film();
    assert_eq!(
        deck.media_bytes(SLIDE, 2, 10, 5).unwrap(),
        [10, 11, 12, 13, 14]
    );
    assert_eq!(deck.media_bytes(SLIDE, 2, 98, 5).unwrap(), [98, 99]);
    assert_eq!(deck.caption_bytes(SLIDE, 2, 0).unwrap(), b"WEBVTT\n");
}

#[test]
fn a_range_request_past_the_end_is_an_error() {
    let found = film().media_bytes(SLIDE, 2, 100, 1);
    assert!(matches!(found, Err(PptxError::BadValue(_))), "{found:?}");
}

#[test]
fn a_linked_file_is_named_and_never_opened() {
    let mut deck = deck(
        "<a:videoFile r:link=\"rId2\"/>",
        &[(
            "rId2",
            "video",
            "file:///elsewhere/film.mp4\" TargetMode=\"External",
        )],
    );
    let found = deck.media(SLIDE).unwrap();
    assert_eq!(
        found[0].source,
        ClipSource::Linked("file:///elsewhere/film.mp4".to_owned())
    );
    assert!(deck.media_bytes(SLIDE, 2, 0, 1).is_err());
}
