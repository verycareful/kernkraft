// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! A shape's effects: from its properties or from the theme's styles.

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use common::{element, parse, theme};
use kernkraft_drawing::{
    read_effects, shape_effects, with_effects, ColourMap, EffectSpec, Palette, StyleRef, Theme,
};
use kernkraft_scene::{Effect, Rect, Rgba, Step};

const BOX: Rect = Rect {
    x: 10.0,
    y: 20.0,
    width: 100.0,
    height: 40.0,
};

fn specs(inner: &str) -> Vec<EffectSpec> {
    let doc = element("spPr", "", &format!("<a:effectLst>{inner}</a:effectLst>"));
    read_effects(&doc, doc.root()).unwrap().unwrap()
}

fn worked(inner: &str) -> Vec<Effect> {
    let theme = Theme::read(&parse(&theme())).unwrap();
    let palette = Palette::new(&theme.colours, ColourMap::default());
    shape_effects(&specs(inner), BOX, &palette).unwrap()
}

#[test]
fn a_shadow_takes_its_distance_colour_and_anchor() {
    let effects = worked(
        "<a:outerShdw blurRad=\"50800\" dist=\"38100\" dir=\"5400000\" sx=\"200000\" algn=\"tl\">\
         <a:srgbClr val=\"000000\"><a:alpha val=\"40000\"/></a:srgbClr></a:outerShdw>",
    );
    let [Effect::OuterShadow {
        blur,
        distance,
        direction,
        colour,
        transform,
    }] = effects[..]
    else {
        panic!("a shadow");
    };
    assert_eq!((blur, distance, direction), (4.0, 3.0, 90.0));
    assert_eq!(
        colour,
        Rgba {
            r: 0,
            g: 0,
            b: 0,
            a: 102
        }
    );
    // Twice as wide about the top left corner, which stays.
    assert_eq!(transform.apply((10.0, 20.0)), (10.0, 20.0));
    assert_eq!(transform.apply((110.0, 60.0)), (210.0, 60.0));
}

#[test]
fn a_reflection_is_mirrored_and_fades_away_from_the_shape() {
    let effects = worked(
        "<a:reflection stA=\"50000\" endPos=\"50000\" dist=\"12700\" dir=\"5400000\" sy=\"-100000\" algn=\"bl\"/>",
    );
    let [Effect::Reflection {
        transform, fade, ..
    }] = effects[..]
    else {
        panic!("a reflection");
    };
    // Mirrored about the bottom edge, y = 60.
    assert_eq!(transform.apply((10.0, 20.0)), (10.0, 100.0));
    // From the reflected shape's near edge, moved a point down, to its far
    // edge; gone half way.
    assert_eq!((fade.from.1, fade.to.1), (61.0, 101.0));
    assert_eq!(
        (fade.start_alpha, fade.end_alpha, fade.end),
        (0.5, 0.0, 0.5)
    );
}

#[test]
fn glow_soft_edge_blur_and_inner_shadow_are_read_in_order() {
    let effects = worked(
        "<a:blur rad=\"12700\"/><a:glow rad=\"25400\"><a:schemeClr val=\"accent2\"/></a:glow>\
         <a:innerShdw dist=\"12700\"><a:srgbClr val=\"000000\"/></a:innerShdw><a:softEdge rad=\"38100\"/>",
    );
    assert!(matches!(effects[0], Effect::Blur { radius } if radius == 1.0));
    assert!(
        matches!(effects[1], Effect::Glow { radius, colour } if radius == 2.0 && colour == Rgba::opaque(255, 0, 0))
    );
    assert!(matches!(effects[2], Effect::InnerShadow { distance, .. } if distance == 1.0));
    assert!(matches!(effects[3], Effect::SoftEdge { radius } if radius == 3.0));
}

#[test]
fn the_themes_effect_style_takes_the_reference_colour() {
    let styled = theme().replace(
        "<a:effectStyleLst/>",
        "<a:effectStyleLst><a:effectStyle><a:effectLst/></a:effectStyle>\
         <a:effectStyle><a:effectLst><a:glow rad=\"12700\"><a:schemeClr val=\"phClr\"/></a:glow>\
         </a:effectLst></a:effectStyle></a:effectStyleLst>",
    );
    let theme = Theme::read(&parse(&styled)).unwrap();
    let doc = element("effectRef", "idx=\"2\"", "<a:srgbClr val=\"0000FF\"/>");
    let reference = StyleRef::read(&doc, doc.root()).unwrap();
    let (specs, palette) = theme
        .styled_effects(
            &reference,
            Palette::new(&theme.colours, ColourMap::default()),
        )
        .unwrap()
        .expect("a style");
    let effects = shape_effects(specs, BOX, &palette).unwrap();
    assert!(matches!(effects[0], Effect::Glow { colour, .. } if colour == Rgba::opaque(0, 0, 255)));
}

#[test]
fn steps_with_effects_are_grouped() {
    assert!(with_effects(Vec::new(), Vec::new()).is_empty());
    let grouped = with_effects(Vec::new(), worked("<a:blur rad=\"12700\"/>"));
    assert!(matches!(&grouped[..], [Step::Group { effects, .. }] if effects.len() == 1));
}
