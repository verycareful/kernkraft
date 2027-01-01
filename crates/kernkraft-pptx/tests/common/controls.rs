// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! A slide with controls: the parts PowerPoint writes for a label, a text box
//! and a command button, their stored forms laid out by hand after MS-OFORMS.

use kernkraft_opc::cfb::{self, Item};

use super::{Builder, Slide};

pub const LABEL: &str = "{978C9E23-D4B0-11CE-BF2D-00AA003F40D0}";
pub const TEXT_BOX: &str = "{8BD21D10-EC42-11CE-9E0D-00AA006002F3}";
pub const BUTTON: &str = "{D7053240-CE69-11CD-A777-00DD01143C57}";

const ACTIVEX: &str = "http://schemas.microsoft.com/office/2006/activeX";
const R: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";

/// A version 2.0 block: the mask, then what it says is there.
fn block(mask: &[u8], body: &[u8]) -> Vec<u8> {
    let mut out = vec![0, 2];
    out.extend(
        u16::try_from(mask.len() + body.len())
            .unwrap()
            .to_le_bytes(),
    );
    out.extend(mask);
    out.extend(body);
    out
}

fn padded(mut bytes: Vec<u8>) -> Vec<u8> {
    while !bytes.len().is_multiple_of(4) {
        bytes.push(0);
    }
    bytes
}

/// The count of a string of one byte to a letter.
fn count(text: &str) -> [u8; 4] {
    (u32::try_from(text.len()).unwrap() | 0x8000_0000).to_le_bytes()
}

/// A size in hundredths of a millimetre.
fn size(width: i32, height: i32) -> Vec<u8> {
    [width.to_le_bytes(), height.to_le_bytes()].concat()
}

/// Arial at 14 points, centred where `centred`.
fn font(centred: bool) -> Vec<u8> {
    // FontName, FontHeight, CharSet and PitchAndFamily, and the alignment.
    let mask: u32 = if centred { 0x75 } else { 0x35 };
    let mut body = Vec::new();
    body.extend(count("Arial"));
    body.extend(280_u32.to_le_bytes());
    body.extend([0, 2]);
    if centred {
        body.push(3);
    }
    let mut body = padded(body);
    body.extend(padded(b"Arial".to_vec()));
    block(&mask.to_le_bytes(), &body)
}

/// A label's or a button's stored form: its caption, and for a label its
/// colours.
fn captioned(caption: &str, colours: bool, centred: bool) -> Vec<u8> {
    let mask: u32 = if colours { 0x2B } else { 0x28 };
    let mut body = Vec::new();
    if colours {
        body.extend(0x8000_0008_u32.to_le_bytes());
        body.extend(0x8000_0005_u32.to_le_bytes());
    }
    body.extend(count(caption));
    body.extend(padded(caption.as_bytes().to_vec()));
    body.extend(size(5080, 1270));
    let mut out = block(&mask.to_le_bytes(), &body);
    out.extend(font(centred));
    out
}

/// A text box's stored form, holding nothing.
fn text_box() -> Vec<u8> {
    let mask: u64 = 0x8000_0101;
    let mut body = Vec::new();
    body.extend(0x2C80_481B_u32.to_le_bytes());
    body.extend(size(5080, 1270));
    let mut out = block(&mask.to_le_bytes(), &body);
    out.extend(font(false));
    out
}

fn stored(contents: Vec<u8>) -> Vec<u8> {
    cfb::write(&[Item::Stream {
        name: "contents".to_owned(),
        data: contents,
    }])
    .unwrap()
}

/// `p:controls` for `held`: shape id, name and place in points.
fn element(shape: u32, name: &str, [x, y, cx, cy]: [i64; 4]) -> String {
    format!(
        "<p:control name=\"{name}\" r:id=\"rIdC{shape}\" imgW=\"1\" imgH=\"1\"><p:pic>\
         <p:nvPicPr><p:cNvPr id=\"{shape}\" name=\"{name}\"/><p:cNvPicPr/><p:nvPr/></p:nvPicPr>\
         <p:blipFill><a:blip/><a:stretch><a:fillRect/></a:stretch></p:blipFill>\
         <p:spPr><a:xfrm><a:off x=\"{}\" y=\"{}\"/><a:ext cx=\"{}\" cy=\"{}\"/></a:xfrm>\
         <a:prstGeom prst=\"rect\"><a:avLst/></a:prstGeom></p:spPr></p:pic></p:control>",
        x * 12700,
        y * 12700,
        cx * 12700,
        cy * 12700
    )
}

/// One slide with `Label1` (shape 4), `TextBox1` (5) and `CommandButton1` (6),
/// stored in `ppt/activeX` in that order.
pub fn deck() -> Builder {
    let held = [
        (
            4,
            "Label1",
            LABEL,
            [40, 40, 200, 40],
            captioned("Label1", true, false),
        ),
        (5, "TextBox1", TEXT_BOX, [40, 120, 200, 40], text_box()),
        (
            6,
            "CommandButton1",
            BUTTON,
            [40, 200, 120, 60],
            captioned("Greet me", false, true),
        ),
    ];
    let mut slide = Slide::with("");
    let mut parts = Vec::new();
    let mut controls = String::from("<p:controls>");
    for (number, (shape, name, class, place, contents)) in held.into_iter().enumerate() {
        let number = number + 1;
        slide.rels.push((
            format!("rIdC{shape}"),
            "control".to_owned(),
            format!("../activeX/activeX{number}.xml"),
        ));
        controls.push_str(&element(shape, name, place));
        parts.push((
            format!("ppt/activeX/activeX{number}.xml"),
            format!(
                "<ax:ocx ax:classid=\"{class}\" ax:persistence=\"persistStorage\" r:id=\"rId1\" \
                 xmlns:ax=\"{ACTIVEX}\" xmlns:r=\"{R}\"/>"
            )
            .into_bytes(),
        ));
        parts.push((
            format!("ppt/activeX/_rels/activeX{number}.xml.rels"),
            format!(
                "<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">\
                 <Relationship Id=\"rId1\" Type=\"http://schemas.microsoft.com/office/2006/relationships/activeXControlBinary\" \
                 Target=\"activeX{number}.bin\"/></Relationships>"
            )
            .into_bytes(),
        ));
        parts.push((format!("ppt/activeX/activeX{number}.bin"), stored(contents)));
    }
    controls.push_str("</p:controls>");
    let mut builder = Builder::new(vec![slide]);
    builder.parts = parts;
    builder.controls = controls;
    builder
}
