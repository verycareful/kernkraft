// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! The timing tree a slide keeps beside its older records (MS-PPT section
//! 2.8) as `p:timing` (ECMA-376 Part 1, 19.5).

#![allow(clippy::unwrap_used)]

mod common;

use common::*;

const PLACE: [i16; 4] = [576, 576, 1728, 2880];
const SLIDE: &str = "/ppt/slides/slide1.xml";

// Record types (section 2.13.24).
const NODE: u16 = 0xF144;
const NODE_ATOM: u16 = 0xF127;
const PROPERTIES: u16 = 0xF13D;
const VARIANT: u16 = 0xF142;
const CONDITION: u16 = 0xF125;
const CONDITION_ATOM: u16 = 0xF128;
const BEHAVIOR: u16 = 0xF12A;
const BEHAVIOR_ATOM: u16 = 0xF133;
const STRINGS: u16 = 0xF13E;
const TARGET: u16 = 0xF13C;
const SHAPE_TARGET: u16 = 0x2AFB;
const PAGE_TARGET: u16 = 0x2B01;

// `TimeVariant` types (section 2.13.39).
fn int(instance: u16, value: i32) -> Vec<u8> {
    let mut data = vec![1];
    data.extend(value.to_le_bytes());
    atom(0, instance, VARIANT, &data)
}

fn word(instance: u16, value: &str) -> Vec<u8> {
    let mut data = vec![3];
    data.extend(utf16(value));
    data.extend([0, 0]);
    atom(0, instance, VARIANT, &data)
}

/// A TimeNodeAtom: each of restart, type, fill and duration where given.
fn node_atom(
    restart: Option<u32>,
    kind: Option<u32>,
    fill: Option<u32>,
    duration: Option<i32>,
) -> Vec<u8> {
    let flags = u32::from(fill.is_some())
        | u32::from(restart.is_some()) << 1
        | u32::from(kind.is_some()) << 3
        | u32::from(duration.is_some()) << 4;
    let mut data = words(&[
        0,
        restart.unwrap_or(0),
        kind.unwrap_or(0),
        fill.unwrap_or(0),
        0,
        0,
    ]);
    data.extend(duration.unwrap_or(0).to_le_bytes());
    data.extend(flags.to_le_bytes());
    atom(0, 0, NODE_ATOM, &data)
}

fn props(values: &[Vec<u8>]) -> Vec<u8> {
    container(0, PROPERTIES, values)
}

/// A condition of the given instance (begin 1, end 2, next 3, previous 4).
fn condition(
    instance: u16,
    object: u32,
    event: u32,
    id: u32,
    delay: i32,
    target: Option<Vec<u8>>,
) -> Vec<u8> {
    let mut data = words(&[object, event, id]);
    data.extend(delay.to_le_bytes());
    let mut children = vec![atom(0, 0, CONDITION_ATOM, &data)];
    children.extend(target);
    container(instance, CONDITION, &children)
}

fn node(children: &[Vec<u8>]) -> Vec<u8> {
    container(1, NODE, children)
}

fn slide_target() -> Vec<u8> {
    container(0, TARGET, &[atom(0, 0, PAGE_TARGET, &words(&[1]))])
}

/// A shape target: `kind` is the visual element type (section 2.13.40).
fn shape_target(kind: u32, id: u32, from: i32, to: i32) -> Vec<u8> {
    let mut data = words(&[kind, 1, id]);
    data.extend(from.to_le_bytes());
    data.extend(to.to_le_bytes());
    container(0, TARGET, &[atom(0, 0, SHAPE_TARGET, &data)])
}

fn behavior(flags: u32, names: &[&str], target: Vec<u8>) -> Vec<u8> {
    let mut children = vec![atom(0, 0, BEHAVIOR_ATOM, &words(&[flags, 0, 0, 0]))];
    if !names.is_empty() {
        let names: Vec<Vec<u8>> = names.iter().map(|n| word(0, n)).collect();
        children.push(container(1, STRINGS, &names));
    }
    children.push(target);
    container(0, BEHAVIOR, &children)
}

/// A set behaviour: the property takes `value`.
fn set(value: &str, common: Vec<u8>) -> Vec<u8> {
    container(
        0,
        0xF131,
        &[atom(0, 0, 0xF13A, &words(&[3, 1])), word(1, value), common],
    )
}

/// A transition effect behaviour.
fn effect(filter: &str, common: Vec<u8>) -> Vec<u8> {
    container(
        0,
        0xF12D,
        &[atom(0, 0, 0xF136, &words(&[3, 0])), word(1, filter), common],
    )
}

/// A behaviour node holding `behavior`, lasting `duration`.
fn leaf(duration: i32, behavior: Vec<u8>) -> Vec<u8> {
    node(&[node_atom(None, Some(3), Some(3), Some(duration)), behavior])
}

/// A tree of one click that runs `effects` as one effect with the given
/// preset.
fn one_click(preset: (i32, i32, i32), effects: &[Vec<u8>]) -> Vec<u8> {
    let mut effect_node = vec![
        node_atom(None, None, Some(3), None),
        props(&[
            int(9, preset.0),
            int(11, preset.1),
            int(10, preset.2),
            int(19, 0),
            int(20, 1),
        ]),
        condition(1, 0, 0, 0, 0, None),
    ];
    effect_node.extend(effects.iter().cloned());
    let click = node(&[
        node_atom(None, None, Some(3), None),
        condition(1, 0, 0, 0, -1, None),
        node(&[
            node_atom(None, None, Some(3), None),
            condition(1, 0, 0, 0, 0, None),
            node(&effect_node),
        ]),
    ]);
    let mut sequence = words(&[1, 1, 0, 0, 3]);
    sequence.truncate(20);
    let main = node(&[
        node_atom(None, Some(1), None, Some(-1)),
        props(&[int(20, 4)]),
        atom(0, 0, 0xF141, &sequence),
        condition(3, 1, 9, 0, 0, Some(slide_target())),
        condition(4, 1, 10, 0, 0, Some(slide_target())),
        click,
    ]);
    node(&[
        node_atom(Some(3), Some(0), None, Some(-1)),
        props(&[int(20, 9)]),
        main,
    ])
}

/// A `___PPT10` tag holding `records`.
fn pp10(records: &[Vec<u8>]) -> Vec<u8> {
    let tag = container(
        0,
        0x138A,
        &[
            atom(0, 0, 0x0FBA, &utf16("___PPT10")),
            atom(0, 0, 0x138B, &records.concat()),
        ],
    );
    container(0, 0x1388, &[tag])
}

fn animated(shapes: &[Vec<u8>], records: &[Vec<u8>]) -> (String, Vec<String>) {
    let mut made = presentation(vec![slide(shapes, &[pp10(records)])]);
    let (deck, lost) = read(&made.bytes()).unwrap();
    (
        saved(deck, SLIDE),
        lost.into_iter().map(|l| l.what).collect(),
    )
}

fn lines(id: u32) -> Vec<u8> {
    textbox(id, PLACE, "one\rtwo")
}

#[test]
fn a_click_entrance_of_one_paragraph_comes_across() {
    // The second paragraph of the text, characters 4 to 7 with its break.
    let target = shape_target(2, 2049, 4, 8);
    let tree = one_click(
        (10, 1, 0),
        &[
            leaf(
                1,
                set(
                    "visible",
                    behavior(4, &["style.visibility"], target.clone()),
                ),
            ),
            leaf(500, effect("fade", behavior(0, &[], target))),
        ],
    );
    // A paragraph build of the same shape, one level of paragraphs.
    let builds = container(
        0,
        0x2B02,
        &[container(
            0,
            0x2B08,
            &[
                atom(
                    0,
                    0,
                    0x2B03,
                    &[words(&[1, 0, 2049]), vec![1, 0, 0, 0]].concat(),
                ),
                atom(1, 0, 0x2B09, &words(&[1, 1, 0, 0])),
            ],
        )],
    );
    let (xml, lost) = animated(&[lines(2049)], &[tree, builds]);
    assert_eq!(lost, Vec::<String>::new());
    let spot = "<p:tgtEl><p:spTgt spid=\"2049\"><p:txEl><p:pRg st=\"1\" end=\"1\"/></p:txEl></p:spTgt></p:tgtEl>";
    let wanted = [
        "<p:timing><p:tnLst><p:par><p:cTn id=\"1\" dur=\"indefinite\" restart=\"never\" nodeType=\"tmRoot\"><p:childTnLst>",
        "<p:seq concurrent=\"1\" nextAc=\"seek\"><p:cTn id=\"2\" dur=\"indefinite\" nodeType=\"mainSeq\"><p:childTnLst>",
        "<p:par><p:cTn id=\"3\" fill=\"hold\"><p:stCondLst><p:cond delay=\"indefinite\"/></p:stCondLst><p:childTnLst>",
        "<p:par><p:cTn id=\"4\" fill=\"hold\"><p:stCondLst><p:cond delay=\"0\"/></p:stCondLst><p:childTnLst>",
        "<p:par><p:cTn id=\"5\" presetID=\"10\" presetClass=\"entr\" presetSubtype=\"0\" fill=\"hold\" grpId=\"0\" nodeType=\"clickEffect\"><p:stCondLst><p:cond delay=\"0\"/></p:stCondLst><p:childTnLst>",
        "<p:set><p:cBhvr><p:cTn id=\"6\" dur=\"1\" fill=\"hold\"/>",
        spot,
        "<p:attrNameLst><p:attrName>style.visibility</p:attrName></p:attrNameLst></p:cBhvr><p:to><p:strVal val=\"visible\"/></p:to></p:set>",
        "<p:animEffect transition=\"in\" filter=\"fade\"><p:cBhvr><p:cTn id=\"7\" dur=\"500\" fill=\"hold\"/>",
        spot,
        "</p:cBhvr></p:animEffect>",
        "</p:childTnLst></p:cTn></p:par></p:childTnLst></p:cTn></p:par></p:childTnLst></p:cTn></p:par></p:childTnLst></p:cTn>",
        "<p:prevCondLst><p:cond evt=\"onPrev\" delay=\"0\"><p:tgtEl><p:sldTgt/></p:tgtEl></p:cond></p:prevCondLst>",
        "<p:nextCondLst><p:cond evt=\"onNext\" delay=\"0\"><p:tgtEl><p:sldTgt/></p:tgtEl></p:cond></p:nextCondLst>",
        "</p:seq></p:childTnLst></p:cTn></p:par></p:tnLst>",
        "<p:bldLst><p:bldP spid=\"2049\" grpId=\"0\" build=\"p\"/></p:bldLst></p:timing>",
    ]
    .concat();
    assert!(xml.contains(&wanted), "{xml}");
}

#[test]
fn moving_turning_growing_and_colouring_come_across() {
    let target = shape_target(0, 2049, -1, -1);
    // A generic animation of the position, by formula at two points.
    let animate = container(
        0,
        0xF12B,
        &[
            atom(0, 0, 0xF134, &words(&[1, 0b11_1000, 1])),
            container(
                0,
                0xF13F,
                &[
                    atom(0, 0, 0xF143, &words(&[0])),
                    word(0, "#ppt_x"),
                    word(1, ""),
                    atom(0, 0, 0xF143, &words(&[1000])),
                    word(0, "0.5+#ppt_w"),
                    word(1, ""),
                ],
            ),
            behavior(5, &["ppt_x"], target.clone()),
        ],
    );
    let mut turn = words(&[1]);
    for value in [360.0_f32, 0.0, 0.0] {
        turn.extend(value.to_le_bytes());
    }
    turn.extend(words(&[0]));
    let rotate = container(
        0,
        0xF12F,
        &[
            atom(0, 0, 0xF138, &turn),
            behavior(4, &["r"], target.clone()),
        ],
    );
    let mut grow = words(&[1]);
    for value in [150.0_f32, 150.0, 0.0, 0.0, 0.0, 0.0] {
        grow.extend(value.to_le_bytes());
    }
    grow.extend([0, 0, 0, 0]);
    let scale = container(
        0,
        0xF130,
        &[atom(0, 0, 0xF139, &grow), behavior(0, &[], target.clone())],
    );
    let mut path = words(&[0b1_0000]);
    path.extend([0; 24]);
    path.extend(words(&[2]));
    let motion = container(
        0,
        0xF12E,
        &[
            atom(0, 0, 0xF137, &path),
            word(1, "M 0 0 L 0.25 0 E"),
            behavior(4, &["ppt_x", "ppt_y"], target.clone()),
        ],
    );
    // To the accent colour of the scheme, in RGB space.
    let mut colours = words(&[0b100]);
    colours.extend([0; 32]);
    colours.extend(words(&[2, 5, 0, 0]));
    let colour = container(
        0,
        0xF12C,
        &[
            atom(0, 0, 0xF135, &colours),
            behavior(4, &["fillcolor"], target),
        ],
    );
    let tree = one_click(
        (8, 3, 0),
        &[
            leaf(500, animate),
            node(&[
                node_atom(None, Some(3), Some(3), Some(2000)),
                rotate,
                atom(
                    0,
                    0,
                    0xF129,
                    &[words(&[0]), 2.0_f32.to_le_bytes().to_vec()].concat(),
                ),
            ]),
            leaf(2000, scale),
            leaf(2000, motion),
            leaf(2000, colour),
        ],
    );
    let (xml, lost) = animated(&[lines(2049)], &[tree]);
    assert_eq!(lost, Vec::<String>::new());
    let spot = "<p:tgtEl><p:spTgt spid=\"2049\"/></p:tgtEl>";
    for wanted in [
        format!("<p:anim calcmode=\"lin\" valueType=\"num\"><p:cBhvr additive=\"base\"><p:cTn id=\"6\" dur=\"500\" fill=\"hold\"/>{spot}<p:attrNameLst><p:attrName>ppt_x</p:attrName></p:attrNameLst></p:cBhvr><p:tavLst><p:tav tm=\"0\"><p:val><p:strVal val=\"#ppt_x\"/></p:val></p:tav><p:tav tm=\"100000\"><p:val><p:strVal val=\"0.5+#ppt_w\"/></p:val></p:tav></p:tavLst></p:anim>"),
        format!("<p:animRot by=\"21600000\"><p:cBhvr><p:cTn id=\"7\" dur=\"2000\" fill=\"hold\" repeatCount=\"2000\"/>{spot}<p:attrNameLst><p:attrName>r</p:attrName></p:attrNameLst></p:cBhvr></p:animRot>"),
        format!("<p:animScale><p:cBhvr><p:cTn id=\"8\" dur=\"2000\" fill=\"hold\"/>{spot}</p:cBhvr><p:by x=\"150000\" y=\"150000\"/></p:animScale>"),
        format!("<p:animMotion origin=\"layout\" path=\"M 0 0 L 0.25 0 E\"><p:cBhvr><p:cTn id=\"9\" dur=\"2000\" fill=\"hold\"/>{spot}<p:attrNameLst><p:attrName>ppt_x</p:attrName><p:attrName>ppt_y</p:attrName></p:attrNameLst></p:cBhvr></p:animMotion>"),
        format!("<p:animClr clrSpc=\"rgb\"><p:cBhvr><p:cTn id=\"10\" dur=\"2000\" fill=\"hold\"/>{spot}<p:attrNameLst><p:attrName>fillcolor</p:attrName></p:attrNameLst></p:cBhvr><p:to><a:schemeClr val=\"accent2\"></a:schemeClr></p:to></p:animClr>"),
    ] {
        assert!(xml.contains(&wanted), "{wanted}\n{xml}");
    }
}

#[test]
fn what_a_deck_cannot_hold_is_left_out_and_said() {
    // A command to play media, and a set on a shape that is not there.
    let command = container(
        0,
        0xF132,
        &[
            atom(0, 0, 0xF13B, &words(&[3, 1])),
            word(1, "playFrom(0.0)"),
            behavior(0, &[], shape_target(0, 2049, -1, -1)),
        ],
    );
    let gone = set(
        "hidden",
        behavior(4, &["style.visibility"], shape_target(0, 4000, -1, -1)),
    );
    let tree = one_click((1, 6, 0), &[leaf(1, command), leaf(1, gone)]);
    let (xml, lost) = animated(&[lines(2049)], &[tree]);
    assert!(
        !xml.contains("p:cmd") && !xml.contains("spid=\"4000\""),
        "{xml}"
    );
    assert!(
        xml.contains("<p:cTn id=\"5\" presetID=\"1\" presetClass=\"mediacall\""),
        "{xml}"
    );
    assert_eq!(
        lost,
        [
            "an animation of something the deck does not hold",
            "playing a movie, sound or object in an animation",
        ]
    );
}
