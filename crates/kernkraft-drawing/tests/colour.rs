// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Colours and their transforms. The expected values are those of the
//! examples in ECMA-376 Part 1, 20.1.2.3, or worked out by hand from its
//! definitions.

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use common::{element, parse, theme};
use kernkraft_drawing::{Colour, ColourMap, DrawingError, Palette, Theme};
use kernkraft_scene::Rgba;

/// The colour written inside a `solidFill`, against the test theme.
fn resolved(inner: &str) -> Result<Rgba, DrawingError> {
    let theme = Theme::read(&parse(&theme())).unwrap();
    let doc = element("solidFill", "", inner);
    let colour = Colour::inside(&doc, doc.root())?.expect("a colour");
    let palette = Palette::new(&theme.colours, ColourMap::default());
    Ok(colour.resolve(&palette)?.to_rgba())
}

fn srgb(rgb: &str, changes: &str) -> String {
    let changes: String = changes
        .split_whitespace()
        .map(|c| match c.split_once('=') {
            Some((name, value)) => format!("<a:{name} val=\"{value}\"/>"),
            None => format!("<a:{c}/>"),
        })
        .collect();
    format!("<a:srgbClr val=\"{rgb}\">{changes}</a:srgbClr>")
}

fn rgb(hex: u32) -> Rgba {
    let [_, r, g, b] = hex.to_be_bytes();
    Rgba::opaque(r, g, b)
}

#[test]
fn each_transform_gives_its_worked_value() {
    let cases = [
        ("00FF00", "tint=50000", 0xBCFFBC),
        ("00FF00", "shade=50000", 0x00BC00),
        ("00FF00", "satMod=20000", 0x669966),
        ("00FF00", "sat=20000", 0x669966),
        ("00FF00", "satOff=-40000", 0x33CC33),
        ("00FF00", "lum=20000", 0x006600),
        ("00FF00", "lumOff=-20000", 0x009900),
        ("00FF00", "lumMod=40000", 0x006600),
        ("FF0000", "hue=14400000", 0x0000FF),
        ("FF0000", "hueOff=3600000", 0xFFFF00),
        // A shift past the end of the circle stops there (20.1.2.3.16).
        ("FF0000", "hueOff=-1800000", 0xFF0000),
        ("00FF00", "hueMod=50000", 0xFFFF00),
        ("FF0000", "comp", 0x00FFFF),
        ("FF0000", "inv", 0x00FFFF),
        // Luminance 0.2126 in linear light.
        ("FF0000", "gray", 0x7F7F7F),
        ("00FF00", "red=100000", 0xFFFF00),
        ("FF0000", "redMod=20000", 0x330000),
        ("FF0000", "redOff=-20000", 0xCC0000),
        ("0000FF", "green=100000", 0x00FFFF),
        ("00FF00", "greenMod=40000", 0x006600),
        ("00FF00", "greenOff=-20000", 0x00CC00),
        ("00FF00", "blue=100000", 0x00FFFF),
        ("0000FF", "blueMod=40000", 0x000066),
        ("0000FF", "blueOff=-20000", 0x0000CC),
        // Between the two gamma shifts a shade works on the sRGB value.
        ("FF0000", "gamma shade=40000 invGamma", 0x660000),
        // Strict documents write percentages with a sign.
        ("00FF00", "lum=20%", 0x006600),
    ];
    for (start, change, expected) in cases {
        assert_eq!(
            resolved(&srgb(start, change)).unwrap(),
            rgb(expected),
            "{start} {change}"
        );
    }
}

#[test]
fn gamma_shifts_work_on_linear_values() {
    let half = "<a:scrgbClr r=\"40000\" g=\"40000\" b=\"40000\">";
    // The linear 0.4 read as an sRGB value and back is written as 0.4.
    let inverse = resolved(&format!("{half}<a:invGamma/></a:scrgbClr>")).unwrap();
    assert_eq!(inverse, rgb(0x666666));
    let shifted = resolved(&format!("{half}<a:gamma/></a:scrgbClr>")).unwrap();
    assert_eq!(shifted, rgb(0xD5D5D5));
}

#[test]
fn alpha_transforms_give_their_worked_values() {
    let cases = [
        ("alpha=50000", 128),
        ("alpha=50000 alphaMod=50000", 64),
        ("alphaOff=-10000", 230),
        ("alphaMod=200000", 255),
    ];
    for (change, alpha) in cases {
        assert_eq!(
            resolved(&srgb("000000", change)).unwrap().a,
            alpha,
            "{change}"
        );
    }
}

#[test]
fn transforms_apply_in_document_order() {
    assert_eq!(
        resolved(&srgb("00FF00", "lumMod=40000 lumOff=20000")).unwrap(),
        rgb(0x00CC00)
    );
    assert_eq!(
        resolved(&srgb("00FF00", "lumOff=20000 lumMod=40000")).unwrap(),
        rgb(0x008F00)
    );
}

#[test]
fn each_colour_kind_is_read() {
    let cases = [
        (
            "<a:scrgbClr r=\"50000\" g=\"50000\" b=\"50000\"/>",
            0xBCBCBC,
        ),
        (
            "<a:hslClr hue=\"14400000\" sat=\"100000\" lum=\"50000\"/>",
            0x0000FF,
        ),
        (
            "<a:sysClr val=\"windowText\" lastClr=\"123456\"/>",
            0x123456,
        ),
        ("<a:sysClr val=\"window\"/>", 0xFFFFFF),
        ("<a:prstClr val=\"cornflowerBlue\"/>", 0x6495ED),
        ("<a:schemeClr val=\"accent2\"/>", 0xFF0000),
        ("<a:schemeClr val=\"tx1\"/>", 0x000000),
        ("<a:schemeClr val=\"bg2\"/>", 0xC0C0C0),
        ("<a:schemeClr val=\"dk2\"/>", 0x000080),
    ];
    for (inner, expected) in cases {
        assert_eq!(resolved(inner).unwrap(), rgb(expected), "{inner}");
    }
    assert!(matches!(
        resolved("<a:sysClr val=\"btnFace\"/>"),
        Err(DrawingError::UnknownSystemColour(_))
    ));
    assert!(matches!(
        resolved("<a:schemeClr val=\"phClr\"/>"),
        Err(DrawingError::NoPlaceholder)
    ));
    assert!(matches!(
        resolved("<a:srgbClr val=\"12345\"/>"),
        Err(DrawingError::BadValue { .. })
    ));
}

#[test]
fn phclr_takes_the_reference_colour() {
    let theme = Theme::read(&parse(&theme())).unwrap();
    let reference = element("fillRef", "idx=\"1\"", &srgb("00FF00", "lumMod=40000"));
    let reference = Colour::inside(&reference, reference.root())
        .unwrap()
        .unwrap();
    let style = element(
        "solidFill",
        "",
        "<a:schemeClr val=\"phClr\"><a:alpha val=\"50000\"/></a:schemeClr>",
    );
    let style = Colour::inside(&style, style.root()).unwrap().unwrap();
    let palette = Palette::new(&theme.colours, ColourMap::default())
        .with_placeholder(Some(&reference))
        .unwrap();
    let got = style.resolve(&palette).unwrap().to_rgba();
    assert_eq!(
        got,
        Rgba {
            r: 0,
            g: 0x66,
            b: 0,
            a: 128
        }
    );
}

#[test]
fn layout_override_beats_the_master_map() {
    let theme = Theme::read(&parse(&theme())).unwrap();
    let dark = "bg1=\"dk1\" tx1=\"lt1\" bg2=\"dk2\" tx2=\"lt2\" accent1=\"accent2\" \
                accent2=\"accent2\" accent3=\"accent3\" accent4=\"accent4\" accent5=\"accent5\" \
                accent6=\"accent6\" hlink=\"hlink\" folHlink=\"folHlink\"";
    let layout = element("clrMapOvr", "", &format!("<a:overrideClrMapping {dark}/>"));
    let layout = ColourMap::read_override(&layout, layout.root()).unwrap();
    let slide = element("clrMapOvr", "", "<a:masterClrMapping/>");
    let slide = ColourMap::read_override(&slide, slide.root()).unwrap();
    assert_eq!(slide, None);

    let master = ColourMap::default();
    let in_force = ColourMap::in_force(master, layout, slide);
    let colour = |map, name: &str| {
        let doc = element("solidFill", "", &format!("<a:schemeClr val=\"{name}\"/>"));
        let colour = Colour::inside(&doc, doc.root()).unwrap().unwrap();
        let palette = Palette::new(&theme.colours, map);
        colour.resolve(&palette).unwrap().to_rgba()
    };
    assert_eq!(colour(in_force, "tx1"), rgb(0xFFFFFF));
    assert_eq!(colour(in_force, "accent1"), rgb(0xFF0000));
    assert_eq!(colour(master, "tx1"), rgb(0x000000));
}

#[test]
fn theme_fonts_resolve_by_reference_and_script() {
    let theme = Theme::read(&parse(&theme())).unwrap();
    let fonts = &theme.fonts;
    assert_eq!(fonts.resolve("+mj-lt", None), Some("Caladea"));
    assert_eq!(fonts.resolve("+mn-lt", Some("Jpan")), Some("Carlito"));
    assert_eq!(fonts.resolve("+mj-ea", Some("Jpan")), Some("Gothic"));
    assert_eq!(fonts.resolve("+mn-ea", Some("Jpan")), Some("Sun"));
    assert_eq!(fonts.resolve("+mn-cs", Some("Arab")), Some("Naskh"));
    assert_eq!(fonts.resolve("+mj-cs", Some("Arab")), None);
    assert_eq!(fonts.resolve("Verdana", None), Some("Verdana"));
    assert_eq!(fonts.resolve("", None), None);
}

#[test]
fn a_theme_override_replaces_only_what_it_holds() {
    let theme = Theme::read(&parse(&theme())).unwrap();
    let fonts = "<a:fontScheme name=\"o\">\
        <a:majorFont><a:latin typeface=\"Sans\"/><a:ea typeface=\"\"/><a:cs typeface=\"\"/></a:majorFont>\
        <a:minorFont><a:latin typeface=\"Sans\"/><a:ea typeface=\"\"/><a:cs typeface=\"\"/></a:minorFont>\
        </a:fontScheme>";
    let over = theme
        .overridden(&element("themeOverride", "", fonts))
        .unwrap();
    assert_eq!(over.fonts.resolve("+mn-lt", None), Some("Sans"));
    assert_eq!(over.colours, theme.colours);
}
