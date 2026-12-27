// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Putting audio and video on a slide and changing how they play (MS-PPTX
//! 2.3.3; ECMA-376 Part 1, 19.5.29 and 19.5.94).

#![allow(clippy::unwrap_used)]

mod common;

use common::{Builder, Slide};
use kernkraft_pptx::{
    ClipKind, ClipSource, ClipStart, EditSession, MediaChange, NewCaption, ObjectOp, Op, SlideId,
};
use kernkraft_scene::Rect;

const SLIDE: SlideId = SlideId(256);

fn session() -> EditSession {
    EditSession::new(Builder::new(vec![Slide::with("")]).open())
}

fn insert(s: &mut EditSession, extension: &str) -> Result<u32, kernkraft_pptx::PptxError> {
    let changed = s.apply(Op::Object {
        slide: SLIDE,
        op: ObjectOp::InsertMedia {
            data: (0..64u8).collect::<Vec<_>>().into(),
            extension: extension.to_owned(),
            poster: None,
            at: Rect {
                x: 10.0,
                y: 10.0,
                width: 320.0,
                height: 180.0,
            },
        },
    })?;
    Ok(changed.shapes[0])
}

fn change(s: &mut EditSession, shape: u32, change: MediaChange) {
    s.apply(Op::Object {
        slide: SLIDE,
        op: ObjectOp::SetMedia { shape, change },
    })
    .unwrap();
}

#[test]
fn an_inserted_video_is_embedded_and_played_by_a_click() {
    let mut s = session();
    let shape = insert(&mut s, "mp4").unwrap();
    let found = s.deck().media(SLIDE).unwrap();
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].kind, ClipKind::Video);
    assert_eq!(
        found[0].source,
        ClipSource::Embedded {
            content_type: "video/mp4".to_owned(),
            size: 64
        }
    );
    assert_eq!(found[0].start, ClipStart::WhenClicked);
    assert_eq!(found[0].volume, 0.8);
    assert_eq!(
        s.deck_mut().media_bytes(SLIDE, shape, 60, 10).unwrap(),
        [60, 61, 62, 63]
    );
    let triggers = s.deck_mut().timeline(SLIDE).unwrap().triggers();
    assert_eq!(triggers, [(shape, 1)]);
}

#[test]
fn every_setting_is_written_and_read_back() {
    let mut s = session();
    let shape = insert(&mut s, "mp3").unwrap();
    change(
        &mut s,
        shape,
        MediaChange {
            trim: Some((500.0, 1000.0)),
            fade: Some((250.0, 750.0)),
            volume: Some(0.25),
            mute: Some(true),
            start: Some(ClipStart::Automatically),
            looping: Some(true),
            across_slides: Some(5),
            hide_when_stopped: Some(true),
            full_screen: None,
            poster: None,
            ..MediaChange::default()
        },
    );
    let clip = &s.deck().media(SLIDE).unwrap()[0];
    assert_eq!(clip.kind, ClipKind::Audio);
    assert_eq!((clip.trim_start, clip.trim_end), (500.0, 1000.0));
    assert_eq!((clip.fade_in, clip.fade_out), (250.0, 750.0));
    assert_eq!((clip.volume, clip.mute), (0.25, true));
    assert_eq!(clip.start, ClipStart::Automatically);
    assert_eq!((clip.looping, clip.across_slides), (true, 5));
    assert!(clip.hide_when_stopped);
    // Played with the slide, it waits for no click.
    assert!(s.deck_mut().timeline(SLIDE).unwrap().triggers().is_empty());
    change(
        &mut s,
        shape,
        MediaChange {
            start: Some(ClipStart::InClickSequence),
            ..MediaChange::default()
        },
    );
    assert_eq!(
        s.deck().media(SLIDE).unwrap()[0].start,
        ClipStart::InClickSequence
    );
    assert_eq!(s.deck_mut().timeline(SLIDE).unwrap().clicks(), 1);
}

const TRACK: &[u8] = b"WEBVTT\n\n00:00.500 --> 00:02.500\nFirst\n";

fn captioned(label: &str, track: &[u8]) -> MediaChange {
    MediaChange {
        caption: Some(NewCaption {
            track: track.to_vec().into(),
            label: label.to_owned(),
            language: "en".to_owned(),
        }),
        ..MediaChange::default()
    }
}

#[test]
fn captions_are_added_beside_each_other_and_taken_off() {
    let mut s = session();
    let shape = insert(&mut s, "mp4").unwrap();
    change(&mut s, shape, captioned("one", TRACK));
    change(&mut s, shape, captioned("two & <three>", b"WEBVTT\n"));
    // A trim written after them leaves them in place.
    change(
        &mut s,
        shape,
        MediaChange {
            trim: Some((5.0, 0.0)),
            fade: Some((5.0, 0.0)),
            ..MediaChange::default()
        },
    );
    let found = s.deck().media(SLIDE).unwrap().remove(0);
    let named: Vec<_> = found
        .captions
        .iter()
        .map(|c| (c.label.as_str(), c.language.as_str()))
        .collect();
    assert_eq!(named, [("one", "en"), ("two & <three>", "en")]);
    assert_eq!(found.trim_start, 5.0);
    assert_eq!(s.deck_mut().caption_bytes(SLIDE, shape, 0).unwrap(), TRACK);
    change(
        &mut s,
        shape,
        MediaChange {
            remove_captions: true,
            ..MediaChange::default()
        },
    );
    assert!(s.deck().media(SLIDE).unwrap()[0].captions.is_empty());
}

#[test]
fn a_file_that_is_not_webvtt_is_no_caption() {
    let mut s = session();
    let shape = insert(&mut s, "mp4").unwrap();
    let refused = s.apply(Op::Object {
        slide: SLIDE,
        op: ObjectOp::SetMedia {
            shape,
            change: captioned("subtitles", b"1\n00:00:00,500 --> 00:00:02,500\n"),
        },
    });
    assert!(refused.is_err());
    assert!(s.deck().media(SLIDE).unwrap()[0].captions.is_empty());
}

#[test]
fn undo_takes_the_media_away() {
    let mut s = session();
    insert(&mut s, "wav").unwrap();
    s.undo().unwrap();
    assert!(s.deck().media(SLIDE).unwrap().is_empty());
}

#[test]
fn a_file_of_another_kind_is_refused() {
    assert!(insert(&mut session(), "exe").is_err());
}
