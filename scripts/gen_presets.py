#!/usr/bin/env python3
# SPDX-License-Identifier: AGPL-3.0-or-later
# Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)
"""Write the preset shapes of DrawingML as Rust tables.

    python3 -I scripts/gen_presets.py \
        presetShapeDefinitions.xml \
        crates/kernkraft-drawing/src/geometry/preset_data.rs
    rustfmt --edition 2021 crates/kernkraft-drawing/src/geometry/preset_data.rs

presetShapeDefinitions.xml is in OfficeOpenXML-DrawingMLGeometries.zip of
ECMA-376 Part 1 (5th edition, 2016), as is presetTextWarpDefinitions.xml,
which writes the text warps the same way; NOTICE carries their copyright
notice. It
defines `upDownArrow` twice and `upArrow` not at all, so `upArrow` is written
here as `downArrow` turned over. Eight guides of the circular arrows give `+-`
a fourth argument of 0, which is dropped, and a connection site of
`curvedLeftArrow` on the left side names `cd3`, which nothing defines: `cd2`,
as its other left side sites have.
"""

import sys
import xml.etree.ElementTree as ET

# ST_ShapeType has this many values (20.1.10.56).
SHAPES = 187
# presetTextWarpDefinitions.xml defines every ST_TextShapeType value
# (20.1.10.76) but textNoShape.
WARPS = 40


def root_file(warps):
    return "presetTextWarpDefinitions.xml" if warps else "presetShapeDefinitions.xml"

UP_ARROW = """<upArrow>
<avLst><gd name="adj1" fmla="val 50000"/><gd name="adj2" fmla="val 50000"/></avLst>
<gdLst>
<gd name="maxAdj2" fmla="*/ 100000 h ss"/>
<gd name="a1" fmla="pin 0 adj1 100000"/>
<gd name="a2" fmla="pin 0 adj2 maxAdj2"/>
<gd name="y2" fmla="*/ ss a2 100000"/>
<gd name="dx1" fmla="*/ w a1 200000"/>
<gd name="x1" fmla="+- hc 0 dx1"/>
<gd name="x2" fmla="+- hc dx1 0"/>
<gd name="dy1" fmla="*/ x1 y2 wd2"/>
<gd name="y1" fmla="+- y2 0 dy1"/>
</gdLst>
<ahLst>
<ahXY gdRefX="adj1" minX="0" maxX="100000"><pos x="x1" y="b"/></ahXY>
<ahXY gdRefY="adj2" minY="0" maxY="maxAdj2"><pos x="l" y="y2"/></ahXY>
</ahLst>
<cxnLst>
<cxn ang="3cd4"><pos x="hc" y="t"/></cxn>
<cxn ang="cd2"><pos x="l" y="y2"/></cxn>
<cxn ang="cd2"><pos x="x1" y="b"/></cxn>
<cxn ang="cd4"><pos x="hc" y="b"/></cxn>
<cxn ang="0"><pos x="x2" y="b"/></cxn>
<cxn ang="0"><pos x="r" y="y2"/></cxn>
</cxnLst>
<rect l="x1" t="y1" r="x2" b="b"/>
<pathLst><path>
<moveTo><pt x="l" y="y2"/></moveTo>
<lnTo><pt x="hc" y="t"/></lnTo>
<lnTo><pt x="r" y="y2"/></lnTo>
<lnTo><pt x="x2" y="y2"/></lnTo>
<lnTo><pt x="x2" y="b"/></lnTo>
<lnTo><pt x="x1" y="b"/></lnTo>
<lnTo><pt x="x1" y="y2"/></lnTo>
<close/>
</path></pathLst>
</upArrow>"""

FILLS = {
    "none": "PathFill::None",
    "norm": "PathFill::Normal",
    "lighten": "PathFill::Lighten",
    "lightenLess": "PathFill::LightenLess",
    "darken": "PathFill::Darken",
    "darkenLess": "PathFill::DarkenLess",
}


def local(element):
    return element.tag.split("}")[-1]


def child(element, name):
    return next((c for c in element if local(c) == name), None)


def children(element, name):
    found = child(element, name)
    return [] if found is None else list(found)


def text(value):
    if '"' in value or "\\" in value:
        raise ValueError(value)
    return f't("{value}")'


def listed(items):
    return f"Cow::Borrowed(&[{', '.join(items)}])"


def optional(value):
    return "None" if value is None else f"Some({text(value)})"


def formula(value):
    words = value.split()
    if words[0] == "+-" and words[4:] == ["0"]:
        words = words[:4]
    return " ".join(words)


def guides(element, name):
    return listed(f"g({text(gd.get('name'))}, {text(formula(gd.get('fmla')))})"
                  for gd in children(element, name))


def point(element):
    return f"p({text(element.get('x'))}, {text(element.get('y'))})"


def command(element):
    name = local(element)
    points = [point(p) for p in element]
    if name == "moveTo":
        return f"Command::Move({points[0]})"
    if name == "lnTo":
        return f"Command::Line({points[0]})"
    if name == "quadBezTo":
        return f"Command::Quad({', '.join(points)})"
    if name == "cubicBezTo":
        return f"Command::Cubic({', '.join(points)})"
    if name == "arcTo":
        parts = ", ".join(text(element.get(k)) for k in ("wR", "hR", "stAng", "swAng"))
        return f"Command::Arc({parts})"
    if name == "close":
        return "Command::Close"
    raise ValueError(name)


def path(element):
    stroke = element.get("stroke", "true") in ("true", "1")
    return (
        "PathSpec {"
        f" width: {int(element.get('w', 0))}.0,"
        f" height: {int(element.get('h', 0))}.0,"
        f" fill: {FILLS[element.get('fill', 'norm')]},"
        f" stroke: {str(stroke).lower()},"
        f" commands: {listed(command(c) for c in element)} }}"
    )


def axis(element, name, low, high):
    guide = element.get(name)
    if guide is None:
        return "None"
    return (f"Some(AxisSpec {{ guide: {text(guide)}, min: {text(element.get(low, '0'))},"
            f" max: {text(element.get(high, '0'))} }})")


def handle(element):
    at = point(child(element, "pos"))
    if local(element) == "ahXY":
        first = axis(element, "gdRefX", "minX", "maxX")
        second = axis(element, "gdRefY", "minY", "maxY")
        polar = "false"
    else:
        first = axis(element, "gdRefR", "minR", "maxR")
        second = axis(element, "gdRefAng", "minAng", "maxAng")
        polar = "true"
    return f"HandleSpec {{ at: {at}, polar: {polar}, first: {first}, second: {second} }}"


def angle(shape, site):
    value = site.get("ang")
    return "cd2" if local(shape) == "curvedLeftArrow" and value == "cd3" else value


def definition(shape):
    rect = child(shape, "rect")
    box = "None" if rect is None else (
        "Some([" + ", ".join(text(rect.get(k)) for k in "ltrb") + "])")
    sites = listed(
        f"c({text(angle(shape, cxn))}, {point(child(cxn, 'pos'))})"
        for cxn in children(shape, "cxnLst"))
    return (
        "Definition {"
        f" adjustments: {guides(shape, 'avLst')},"
        f" guides: {guides(shape, 'gdLst')},"
        f" text_box: {box},"
        f" connections: {sites},"
        f" handles: {listed(handle(h) for h in children(shape, 'ahLst'))},"
        f" paths: {listed(path(p) for p in children(shape, 'pathLst'))} }}"
    )


def main():
    source, target = sys.argv[1], sys.argv[2]
    root = ET.parse(source).getroot()
    warps = local(root) == "presetTextWarpDefinitions"
    shapes = {}
    for shape in root:
        shapes[local(shape)] = shape
    if not warps:
        shapes.setdefault("upArrow", ET.fromstring(UP_ARROW))
    expected = WARPS if warps else SHAPES
    if len(shapes) != expected:
        sys.exit(f"{len(shapes)} shapes, not {expected}")
    table, section, title = ("WARPS", "20.1.9.19", "text warps") if warps else (
        "PRESETS", "20.1.9.18", "preset shapes")
    used = "c, g, p, t, AxisSpec, Command, Definition, HandleSpec, PathSpec"
    if warps:
        used = "g, p, t, AxisSpec, Command, Definition, HandleSpec, PathSpec"
    out = [
        "// SPDX-License-Identifier: AGPL-3.0-or-later",
        "// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)",
        "",
        f"//! The {title} of ECMA-376 Part 1 ({section}), in the order of their",
        "//! names. Written by scripts/gen_presets.py from the standard's",
        f"//! {root_file(warps)}, Copyright (c) Ecma International: see NOTICE.",
        "",
        "use std::borrow::Cow;",
        "",
        f"use super::definition::{{{used}}};",
        "use super::PathFill;",
        "",
        f"pub(super) static {table}: &[(&str, Definition)] = &[",
    ]
    for name in sorted(shapes):
        out.append(f'    ("{name}", {definition(shapes[name])}),')
    out.append("];")
    with open(target, "w", encoding="utf-8") as written:
        written.write("\n".join(out) + "\n")


if __name__ == "__main__":
    main()
