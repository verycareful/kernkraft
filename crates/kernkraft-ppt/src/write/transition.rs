// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! The transition into a slide and how it moves on (MS-PPT section 2.6.6) as
//! `p:transition` (ECMA-376 Part 1, 19.5).

use crate::sheet::{show_flag, ShowInfo};
use crate::write::links::Links;
use crate::write::shapes::Relations;
use crate::write::xml::escape;

/// `speed`: 0.75, 0.5 and 0.25 seconds, `ST_TransitionSpeed` slow, medium
/// and fast, the last being the default.
const SPEEDS: [&str; 3] = [" spd=\"slow\"", " spd=\"med\"", ""];

/// `effectDirection` of the effects that move across, in order.
const SIDES: [&str; 8] = ["l", "u", "r", "d", "lu", "ru", "ld", "rd"];

/// The element of an effect, empty for no transition, or nothing where
/// PresentationML has no name for it.
fn effect(kind: u8, direction: u8) -> Option<String> {
    let side = |sides: &[u8]| {
        sides
            .contains(&direction)
            .then(|| SIDES[usize::from(direction)])
    };
    let vertical = |first: u8| {
        if direction == first {
            ""
        } else {
            " dir=\"vert\""
        }
    };
    let sided = |name: &str, sides: &[u8]| side(sides).map(|d| format!("<p:{name} dir=\"{d}\"/>"));
    let plain = |name: &str| Some(format!("<p:{name}/>"));
    match kind {
        0 if direction == 1 => Some("<p:cut thruBlk=\"1\"/>".to_owned()),
        0 => Some(String::new()),
        1 => plain("random"),
        // Blinds lists vertical first, the others horizontal.
        2 => Some(format!(
            "<p:blinds{}/>",
            if direction == 0 { " dir=\"vert\"" } else { "" }
        )),
        3 => Some(format!("<p:checker{}/>", vertical(0))),
        4 => sided("cover", &[0, 1, 2, 3, 4, 5, 6, 7]),
        5 => plain("dissolve"),
        // Value 6 is the fade through black, 23 the smooth fade.
        6 => Some("<p:fade thruBlk=\"1\"/>".to_owned()),
        7 => sided("pull", &[0, 1, 2, 3, 4, 5, 6, 7]),
        8 => Some(format!("<p:randomBar{}/>", vertical(0))),
        9 => sided("strips", &[4, 5, 6, 7]),
        10 => sided("wipe", &[0, 1, 2, 3]),
        11 => Some(format!(
            "<p:zoom dir=\"{}\"/>",
            if direction == 1 { "in" } else { "out" }
        )),
        13 => (direction < 4).then(|| {
            let orient = if direction < 2 { "horz" } else { "vert" };
            let toward = if direction.is_multiple_of(2) {
                "out"
            } else {
                "in"
            };
            format!("<p:split orient=\"{orient}\" dir=\"{toward}\"/>")
        }),
        17 => plain("diamond"),
        18 => plain("plus"),
        19 => plain("wedge"),
        20 => sided("push", &[0, 1, 2, 3]),
        21 => Some(format!("<p:comb{}/>", vertical(0))),
        22 => plain("newsflash"),
        23 => plain("fade"),
        26 => Some(format!("<p:wheel spokes=\"{direction}\"/>")),
        27 => plain("circle"),
        _ => None,
    }
}

/// `p:transition` of a slide, empty where it says nothing that is not the
/// default, with what could not be carried.
pub(crate) fn element(
    info: &ShowInfo,
    links: &mut Links,
    relations: &mut Relations,
) -> (String, Option<&'static str>) {
    let has = |flag: u16| info.flags & flag != 0;
    let mut lost = None;
    let child = effect(info.effect, info.direction).unwrap_or_else(|| {
        lost = Some("a slide transition");
        String::new()
    });
    let mut attributes = if child.is_empty() {
        String::new()
    } else {
        SPEEDS
            .get(usize::from(info.speed))
            .copied()
            .unwrap_or_default()
            .to_owned()
    };
    if !has(show_flag::MANUAL_ADVANCE) {
        attributes += " advClick=\"0\"";
    }
    if has(show_flag::AUTO_ADVANCE) {
        attributes += &format!(" advTm=\"{}\"", info.time);
    }
    let sound = if has(show_flag::STOP_SOUND) {
        "<p:sndAc><p:endSnd/></p:sndAc>".to_owned()
    } else if has(show_flag::SOUND) {
        match links.sound(info.sound, relations) {
            Some((embed, name)) => {
                let looped = if has(show_flag::LOOP_SOUND) {
                    " loop=\"1\""
                } else {
                    ""
                };
                format!(
                    "<p:sndAc><p:stSnd{looped}><p:snd r:embed=\"{embed}\" name=\"{}\"/></p:stSnd></p:sndAc>",
                    escape(&name)
                )
            }
            None => String::new(),
        }
    } else {
        String::new()
    };
    let children = format!("{child}{sound}");
    let element = match (attributes.is_empty(), children.is_empty()) {
        (true, true) => String::new(),
        (_, true) => format!("<p:transition{attributes}/>"),
        (_, false) => format!("<p:transition{attributes}>{children}</p:transition>"),
    };
    (element, lost)
}
