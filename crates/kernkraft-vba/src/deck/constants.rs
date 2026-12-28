// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! The enumerations of the Office and PowerPoint libraries a deck macro
//! names, with the values Microsoft's VBA reference gives them.

/// `MsoAutoShapeType` values with the preset (ECMA-376 Part 1, 20.1.10.56)
/// each draws.
pub const AUTO_SHAPES: [(&str, i32, &str); 37] = [
    ("msoshaperectangle", 1, "rect"),
    ("msoshapeparallelogram", 2, "parallelogram"),
    ("msoshapetrapezoid", 3, "trapezoid"),
    ("msoshapediamond", 4, "diamond"),
    ("msoshaperoundedrectangle", 5, "roundRect"),
    ("msoshapeoctagon", 6, "octagon"),
    ("msoshapeisoscelestriangle", 7, "triangle"),
    ("msoshaperighttriangle", 8, "rtTriangle"),
    ("msoshapeoval", 9, "ellipse"),
    ("msoshapehexagon", 10, "hexagon"),
    ("msoshapecross", 11, "plus"),
    ("msoshaperegularpentagon", 12, "pentagon"),
    ("msoshapecan", 13, "can"),
    ("msoshapecube", 14, "cube"),
    ("msoshapebevel", 15, "bevel"),
    ("msoshapefoldedcorner", 16, "foldedCorner"),
    ("msoshapesmileyface", 17, "smileyFace"),
    ("msoshapedonut", 18, "donut"),
    ("msoshapenosymbol", 19, "noSmoking"),
    ("msoshapeblockarc", 20, "blockArc"),
    ("msoshapeheart", 21, "heart"),
    ("msoshapelightningbolt", 22, "lightningBolt"),
    ("msoshapesun", 23, "sun"),
    ("msoshapemoon", 24, "moon"),
    ("msoshapearc", 25, "arc"),
    ("msoshaperightarrow", 33, "rightArrow"),
    ("msoshapeleftarrow", 34, "leftArrow"),
    ("msoshapeuparrow", 35, "upArrow"),
    ("msoshapedownarrow", 36, "downArrow"),
    ("msoshapeleftrightarrow", 37, "leftRightArrow"),
    ("msoshapeupdownarrow", 38, "upDownArrow"),
    ("msoshapepentagon", 51, "homePlate"),
    ("msoshapechevron", 52, "chevron"),
    ("msoshape4pointstar", 91, "star4"),
    ("msoshape5pointstar", 92, "star5"),
    ("msoshape8pointstar", 93, "star8"),
    ("msoshapeactionbuttoncustom", 125, "actionButtonBlank"),
];

/// `PpSlideLayout` values with the `ST_SlideLayoutType`s that stand for each,
/// the first a deck has being taken.
pub const SLIDE_LAYOUTS: [(&str, i32, &[&str]); 9] = [
    ("pplayouttitle", 1, &["title"]),
    ("pplayouttext", 2, &["tx", "obj"]),
    ("pplayouttwocolumntext", 3, &["twoColTx"]),
    ("pplayouttitleonly", 11, &["titleOnly"]),
    ("pplayoutblank", 12, &["blank"]),
    ("pplayoutobject", 16, &["obj"]),
    ("pplayouttwoobjects", 29, &["twoObj"]),
    ("pplayoutsectionheader", 33, &["secHead"]),
    ("pplayoutcomparison", 34, &["twoTxTwoObj"]),
];

/// `MsoThemeColorIndex` values with the `ST_SchemeColorVal` each names.
pub const THEME_COLOURS: [(&str, i32, &str); 16] = [
    ("msothemecolordark1", 1, "dk1"),
    ("msothemecolorlight1", 2, "lt1"),
    ("msothemecolordark2", 3, "dk2"),
    ("msothemecolorlight2", 4, "lt2"),
    ("msothemecoloraccent1", 5, "accent1"),
    ("msothemecoloraccent2", 6, "accent2"),
    ("msothemecoloraccent3", 7, "accent3"),
    ("msothemecoloraccent4", 8, "accent4"),
    ("msothemecoloraccent5", 9, "accent5"),
    ("msothemecoloraccent6", 10, "accent6"),
    ("msothemecolorhyperlink", 11, "hlink"),
    ("msothemecolorfollowedhyperlink", 12, "folHlink"),
    ("msothemecolortext1", 13, "tx1"),
    ("msothemecolorbackground1", 14, "bg1"),
    ("msothemecolortext2", 15, "tx2"),
    ("msothemecolorbackground2", 16, "bg2"),
];

/// `MsoLineDashStyle` values with the `ST_PresetLineDashVal` each draws.
pub const DASHES: [(&str, i32, &str); 8] = [
    ("msolinesolid", 1, "solid"),
    ("msolinesquaredot", 2, "sysDash"),
    ("msolinerounddot", 3, "sysDot"),
    ("msolinedash", 4, "dash"),
    ("msolinedashdot", 5, "dashDot"),
    ("msolinedashdotdot", 6, "sysDashDotDot"),
    ("msolinelongdash", 7, "lgDash"),
    ("msolinelongdashdot", 8, "lgDashDot"),
];

/// The other constants: `MsoTriState`, `MsoShapeType`, `MsoZOrderCmd`,
/// `MsoFlipCmd`, `MsoTextOrientation` and `PpParagraphAlignment`.
const OTHERS: [(&str, i32); 27] = [
    ("msotrue", -1),
    ("msofalse", 0),
    ("msoctrue", 1),
    ("msotristatemixed", -2),
    ("msotristatetoggle", -3),
    ("msoautoshape", 1),
    ("msochart", 3),
    ("msogroup", 6),
    ("msoline", 9),
    ("msopicture", 13),
    ("msoplaceholder", 14),
    ("msomedia", 16),
    ("msotextbox", 17),
    ("msotable", 19),
    ("msosmartart", 24),
    ("msobringtofront", 0),
    ("msosendtoback", 1),
    ("msobringforward", 2),
    ("msosendbackward", 3),
    ("msofliphorizontal", 0),
    ("msoflipvertical", 1),
    ("msotextorientationhorizontal", 1),
    ("ppalignleft", 1),
    ("ppaligncenter", 2),
    ("ppalignright", 3),
    ("ppalignjustify", 4),
    ("ppaligndistribute", 5),
];

/// The value of the constant `name`, given in lower case.
pub fn value(name: &str) -> Option<i32> {
    AUTO_SHAPES
        .iter()
        .map(|&(n, v, _)| (n, v))
        .chain(SLIDE_LAYOUTS.iter().map(|&(n, v, _)| (n, v)))
        .chain(THEME_COLOURS.iter().map(|&(n, v, _)| (n, v)))
        .chain(DASHES.iter().map(|&(n, v, _)| (n, v)))
        .chain(OTHERS.iter().copied())
        .find_map(|(n, v)| (n == name).then_some(v))
}
