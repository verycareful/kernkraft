// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Kern's own layouts, written from the layout language (ECMA-376 Part 1,
//! 21.4.2): three of each kind. They are stored in the deck they are used in,
//! so any program that reads SmartArt lays them out.

/// What a layout is for, which is also the category its definition names.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Category {
    List,
    Process,
    Cycle,
    Hierarchy,
    Relationship,
    Matrix,
    Pyramid,
    Picture,
}

impl Category {
    pub fn name(self) -> &'static str {
        match self {
            Category::List => "list",
            Category::Process => "process",
            Category::Cycle => "cycle",
            Category::Hierarchy => "hierarchy",
            Category::Relationship => "relationship",
            Category::Matrix => "matrix",
            Category::Pyramid => "pyramid",
            Category::Picture => "picture",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Family {
    /// Boxes in rows, `per_row` to a row where given.
    Snake {
        shape: &'static str,
        tall: f64,
        gap: f64,
        per_row: Option<u32>,
    },
    /// Boxes in one row or column, with what stands between two of them.
    Line {
        down: bool,
        shape: &'static str,
        label: &'static str,
        /// Height as a share of the width the diagram or the box has.
        tall: f64,
        /// Whether the height follows the box's width, or the diagram's.
        square: bool,
        gap: f64,
        between: Between,
    },
    Columns,
    Cycle {
        shape: &'static str,
        arrows: bool,
        hub: bool,
        start: i32,
        span: i32,
    },
    Tree(Tree),
    FramedGrid,
    TitledGrid,
    Pyramid {
        shape: &'static str,
        inverted: bool,
    },
    PictureTiles,
    PictureRows,
    PictureStrip,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Between {
    Nothing,
    /// An arrow from the box before to the one after.
    Arrow,
    Sign(&'static str),
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Tree {
    Down,
    Across,
    Indented,
}

/// One of Kern's layouts.
#[derive(Debug, Clone, Copy)]
pub struct KernLayout {
    /// The last word of its `uniqueId`.
    pub key: &'static str,
    pub name: &'static str,
    pub category: Category,
    family: Family,
}

/// What every `uniqueId` of Kern's layouts starts with.
const LAYOUT_ID: &str = "urn:kern:diagram/layout/";

const fn layout(
    key: &'static str,
    name: &'static str,
    category: Category,
    family: Family,
) -> KernLayout {
    KernLayout {
        key,
        name,
        category,
        family,
    }
}

const fn line(
    down: bool,
    shape: &'static str,
    tall: f64,
    square: bool,
    gap: f64,
    between: Between,
) -> Family {
    Family::Line {
        down,
        shape,
        label: "node1",
        tall,
        square,
        gap,
        between,
    }
}

const fn cycle(shape: &'static str, arrows: bool, hub: bool, start: i32, span: i32) -> Family {
    Family::Cycle {
        shape,
        arrows,
        hub,
        start,
        span,
    }
}

/// The layouts, in the order a gallery shows them.
pub const LAYOUTS: [KernLayout; 24] = [
    layout(
        "tiles",
        "Tiles",
        Category::List,
        Family::Snake {
            shape: "roundRect",
            tall: 0.6,
            gap: 0.1,
            per_row: None,
        },
    ),
    layout(
        "bars",
        "Stacked bars",
        Category::List,
        line(true, "roundRect", 0.14, false, 0.02, Between::Nothing),
    ),
    layout("columns", "Headed columns", Category::List, Family::Columns),
    layout(
        "steps-across",
        "Steps across",
        Category::Process,
        line(false, "roundRect", 0.6, true, 0.04, Between::Arrow),
    ),
    layout(
        "steps-down",
        "Steps down",
        Category::Process,
        line(true, "roundRect", 0.11, false, 0.0, Between::Arrow),
    ),
    layout(
        "chevrons",
        "Chevrons",
        Category::Process,
        line(false, "chevron", 0.45, true, -0.08, Between::Nothing),
    ),
    layout(
        "round",
        "Round",
        Category::Cycle,
        cycle("ellipse", true, false, 0, 360),
    ),
    layout(
        "round-blocks",
        "Round blocks",
        Category::Cycle,
        cycle("roundRect", false, false, 0, 360),
    ),
    layout(
        "arch",
        "Arch",
        Category::Cycle,
        cycle("ellipse", true, false, -90, 180),
    ),
    layout(
        "tree-down",
        "Tree down",
        Category::Hierarchy,
        Family::Tree(Tree::Down),
    ),
    layout(
        "tree-across",
        "Tree across",
        Category::Hierarchy,
        Family::Tree(Tree::Across),
    ),
    layout(
        "indented",
        "Indented tree",
        Category::Hierarchy,
        Family::Tree(Tree::Indented),
    ),
    layout(
        "overlap",
        "Overlapping circles",
        Category::Relationship,
        Family::Line {
            down: false,
            shape: "ellipse",
            label: "vennNode1",
            tall: 1.0,
            square: true,
            gap: -0.2,
            between: Between::Nothing,
        },
    ),
    layout(
        "sum",
        "Adding up",
        Category::Relationship,
        line(false, "ellipse", 1.0, true, 0.04, Between::Sign("mathPlus")),
    ),
    layout(
        "hub",
        "Hub and circle",
        Category::Relationship,
        cycle("ellipse", false, true, 0, 360),
    ),
    layout(
        "quadrants",
        "Quadrants",
        Category::Matrix,
        Family::Snake {
            shape: "rect",
            tall: 0.75,
            gap: 0.04,
            per_row: Some(2),
        },
    ),
    layout(
        "framed-grid",
        "Framed grid",
        Category::Matrix,
        Family::FramedGrid,
    ),
    layout(
        "titled-grid",
        "Titled grid",
        Category::Matrix,
        Family::TitledGrid,
    ),
    layout(
        "pyramid",
        "Pyramid",
        Category::Pyramid,
        Family::Pyramid {
            shape: "trapezoid",
            inverted: false,
        },
    ),
    layout(
        "inverted-pyramid",
        "Inverted pyramid",
        Category::Pyramid,
        Family::Pyramid {
            shape: "trapezoid",
            inverted: true,
        },
    ),
    layout(
        "stepped-pyramid",
        "Stepped pyramid",
        Category::Pyramid,
        Family::Pyramid {
            shape: "rect",
            inverted: false,
        },
    ),
    layout(
        "picture-tiles",
        "Picture tiles",
        Category::Picture,
        Family::PictureTiles,
    ),
    layout(
        "picture-rows",
        "Picture rows",
        Category::Picture,
        Family::PictureRows,
    ),
    layout(
        "picture-strip",
        "Picture strip",
        Category::Picture,
        Family::PictureStrip,
    ),
];

/// The layout whose `uniqueId` or key is `id`.
pub fn find(id: &str) -> Option<&'static KernLayout> {
    let key = id.strip_prefix(LAYOUT_ID).unwrap_or(id);
    LAYOUTS.iter().find(|l| l.key == key)
}

fn layout_node(name: &str, label: &str, inner: &str) -> String {
    let label = if label.is_empty() {
        String::new()
    } else {
        format!(" styleLbl=\"{label}\"")
    };
    format!("<dgm:layoutNode name=\"{name}\"{label}>{inner}</dgm:layoutNode>")
}

fn alg(kind: &str, parameters: &[(&str, &str)]) -> String {
    let parameters: String = parameters
        .iter()
        .map(|(name, value)| format!("<dgm:param type=\"{name}\" val=\"{value}\"/>"))
        .collect();
    format!("<dgm:alg type=\"{kind}\">{parameters}</dgm:alg>")
}

fn shape(preset: &str) -> String {
    format!("<dgm:shape type=\"{preset}\"><dgm:adjLst/></dgm:shape>")
}

/// A shape that is not drawn: what holds others.
const NO_SHAPE: &str = "<dgm:shape><dgm:adjLst/></dgm:shape>";

fn pres_of(axis: &str) -> String {
    match axis {
        "" => "<dgm:presOf/>".to_owned(),
        axis => format!("<dgm:presOf axis=\"{axis}\" ptType=\"node\"/>"),
    }
}

/// `choose` between two algorithms by the diagram's direction.
fn either_way(left_to_right: &str, right_to_left: &str) -> String {
    format!(
        "<dgm:choose name=\"direction\"><dgm:if name=\"ltr\" func=\"var\" arg=\"dir\" op=\"equ\" val=\"norm\">\
         {left_to_right}</dgm:if><dgm:else name=\"rtl\">{right_to_left}</dgm:else></dgm:choose>"
    )
}

/// A constraint that sets `what` of the nodes named `name` below (`for`) from
/// `from` of this node, times `factor`.
fn from_own(what: &str, scope: &str, name: &str, from: &str, factor: f64) -> String {
    format!(
        "<dgm:constr type=\"{what}\" for=\"{scope}\" forName=\"{name}\" refType=\"{from}\" fact=\"{factor}\"/>"
    )
}

/// A constraint that sets `what` of the nodes named `name` from `from` of
/// those named `of`.
fn from_other(what: &str, scope: &str, name: &str, from: &str, of: &str, factor: f64) -> String {
    format!(
        "<dgm:constr type=\"{what}\" for=\"{scope}\" forName=\"{name}\" refType=\"{from}\" \
         refFor=\"{scope}\" refForName=\"{of}\" fact=\"{factor}\"/>"
    )
}

/// The gap `what` of this node (`target` empty) or of those below it, as a
/// share of `from` of the nodes named `of` at `among` (`ch` or `des`).
fn gap_of(what: &str, target: &str, among: &str, from: &str, of: &str, factor: f64) -> String {
    let target = if target.is_empty() {
        String::new()
    } else {
        format!(" for=\"{target}\"")
    };
    format!(
        "<dgm:constr type=\"{what}\"{target} refType=\"{from}\" refFor=\"{among}\" refForName=\"{of}\" fact=\"{factor}\"/>"
    )
}

/// The text of every node named `name` below takes one size.
fn one_size(name: &str) -> String {
    format!(
        "<dgm:constr type=\"primFontSz\" for=\"des\" forName=\"{name}\" op=\"equ\" val=\"65\"/>"
    )
}

fn constraints(inner: &str) -> String {
    format!("<dgm:constrLst>{inner}</dgm:constrLst>")
}

/// A node that shows text: its margins follow the text's size, which gives
/// way down to 5 points.
fn words(name: &str, label: &str, preset: &str, axis: &str, parameters: &[(&str, &str)]) -> String {
    let margins: String = [
        ("lMarg", 0.25),
        ("rMarg", 0.25),
        ("tMarg", 0.1),
        ("bMarg", 0.1),
    ]
    .iter()
    .map(|(side, share)| {
        format!("<dgm:constr type=\"{side}\" refType=\"primFontSz\" fact=\"{share}\"/>")
    })
    .collect();
    let shape = if preset.is_empty() {
        NO_SHAPE.to_owned()
    } else {
        shape(preset)
    };
    layout_node(
        name,
        label,
        &format!(
            "{}{shape}{}{}<dgm:ruleLst><dgm:rule type=\"primFontSz\" val=\"5\"/></dgm:ruleLst>",
            alg("tx", parameters),
            pres_of(axis),
            constraints(&margins),
        ),
    )
}

/// Runs `inner` once for each item below the node.
fn each_item(name: &str, select: &str, inner: &str) -> String {
    format!(
        "<dgm:forEach name=\"{name}\" axis=\"ch\" ptType=\"node\"{select}>{inner}</dgm:forEach>"
    )
}

/// Runs `inner` for the transition after the item, `closing` the one after the
/// last item too.
fn after_item(closing: bool, inner: &str) -> String {
    let last = if closing { " hideLastTrans=\"0\"" } else { "" };
    format!(
        "<dgm:forEach name=\"following\" axis=\"followSib\" ptType=\"sibTrans\" cnt=\"1\"{last}>{inner}</dgm:forEach>"
    )
}

fn arrow() -> String {
    layout_node(
        "arrow",
        "sibTrans2D1",
        &format!("{}{}{}", alg("conn", &[]), shape("conn"), pres_of("")),
    )
}

fn space(preset: &str, label: &str) -> String {
    let shape = if preset.is_empty() {
        NO_SHAPE.to_owned()
    } else {
        shape(preset)
    };
    layout_node(
        "between",
        label,
        &format!("{}{shape}{}", alg("sp", &[]), pres_of("")),
    )
}

fn snake(per_row: Option<u32>, start: &str) -> String {
    let count = per_row.map(|n| n.to_string());
    let mut parameters = vec![("grDir", start), ("flowDir", "row")];
    if let Some(count) = &count {
        parameters.push(("bkpt", "fixed"));
        parameters.push(("bkPtFixedVal", count));
    }
    alg("snake", &parameters)
}

/// The algorithm and constraints of boxes in rows, and the boxes.
fn grid(shape_name: &str, tall: f64, gap: f64, per_row: Option<u32>, from: &str) -> String {
    let rules = [
        from_own("w", "ch", "node", "w", 1.0),
        from_other("h", "ch", "node", "w", "node", tall),
        from_other("w", "ch", "between", "w", "node", gap),
        gap_of("sp", "", "ch", "w", "between", 1.0),
        one_size("node"),
    ]
    .concat();
    format!(
        "{}{}{}",
        either_way(&snake(per_row, "tL"), &snake(per_row, "tR")),
        constraints(&rules),
        each_item(
            "items",
            from,
            &format!(
                "{}{}",
                words("node", "node1", shape_name, "desOrSelf", &[]),
                after_item(false, &space("", ""))
            )
        )
    )
}

/// The algorithm, constraints and items of one row or column.
fn row(family: Family) -> String {
    let Family::Line {
        down,
        shape: preset,
        label,
        tall,
        square,
        gap,
        between,
    } = family
    else {
        return String::new();
    };
    let (forward, backward) = if down {
        ("fromT", "fromT")
    } else {
        ("fromL", "fromR")
    };
    let mut rules = from_own("w", "ch", "node", "w", 1.0);
    rules += &if square {
        from_other("h", "ch", "node", "w", "node", tall)
    } else {
        from_own("h", "ch", "node", "w", tall)
    };
    let side = if down { "h" } else { "w" };
    let mut after = String::new();
    match between {
        Between::Nothing => {
            rules += &gap_of("sp", "", "ch", side, "node", gap);
        }
        Between::Arrow => {
            let (long, thick) = if down { (0.55, 1.0) } else { (0.22, 1.2) };
            rules += &from_other(side, "ch", "arrow", side, "node", long);
            rules += &if down {
                from_other("w", "ch", "arrow", "h", "arrow", thick)
            } else {
                from_other("h", "ch", "arrow", "w", "arrow", thick)
            };
            rules += &gap_of("sp", "", "ch", side, "node", gap);
            after = after_item(false, &arrow());
        }
        Between::Sign(sign) => {
            rules += &from_other("w", "ch", "between", "w", "node", 0.35);
            rules += &from_other("h", "ch", "between", "w", "node", 0.35);
            rules += &gap_of("sp", "", "ch", side, "node", gap);
            after = after_item(false, &space(sign, "sibTrans2D1"));
        }
    }
    rules += &one_size("node");
    let text_align: &[(&str, &str)] = if down && between == Between::Nothing {
        &[("parTxLTRAlign", "l")]
    } else {
        &[]
    };
    format!(
        "{}{}{}",
        either_way(
            &alg("lin", &[("linDir", forward)]),
            &alg("lin", &[("linDir", backward)])
        ),
        constraints(&rules),
        each_item(
            "items",
            "",
            &format!(
                "{}{after}",
                words("node", label, preset, "desOrSelf", text_align)
            )
        )
    )
}

/// A box placed in its parent by shares of the parent's size.
fn placed(name: &str, left: f64, top: f64, width: f64, height: f64) -> String {
    [
        from_own("l", "ch", name, "w", left),
        from_own("t", "ch", name, "h", top),
        from_own("w", "ch", name, "w", width),
        from_own("h", "ch", name, "h", height),
    ]
    .concat()
}

fn columns() -> String {
    let inside = format!(
        "{}{NO_SHAPE}{}{}{}{}",
        alg("composite", &[]),
        pres_of(""),
        constraints(
            &[
                placed("head", 0.0, 0.0, 1.0, 0.22),
                placed("body", 0.0, 0.22, 1.0, 0.78)
            ]
            .concat()
        ),
        words("head", "node1", "rect", "self", &[]),
        words(
            "body",
            "bgAccFollowNode1",
            "rect",
            "des",
            &[
                ("parTxLTRAlign", "l"),
                ("shpTxLTRAlignCh", "l"),
                ("txAnchorVert", "t"),
                ("txAnchorVertCh", "t"),
                ("stBulletLvl", "1")
            ]
        ),
    );
    let rules = [
        from_own("w", "ch", "column", "w", 1.0),
        from_own("h", "ch", "column", "h", 1.0),
        gap_of("sp", "", "ch", "w", "column", 0.06),
        one_size("head"),
        one_size("body"),
    ]
    .concat();
    format!(
        "{}{}{}",
        either_way(
            &alg("lin", &[("linDir", "fromL")]),
            &alg("lin", &[("linDir", "fromR")])
        ),
        constraints(&rules),
        each_item(
            "items",
            "",
            &format!(
                "{}{}",
                layout_node("column", "", &inside),
                after_item(false, &space("", ""))
            )
        )
    )
}

fn round(family: Family) -> String {
    let Family::Cycle {
        shape: preset,
        arrows,
        hub,
        start,
        span,
    } = family
    else {
        return String::new();
    };
    let (start_back, start) = ((-start).to_string(), start.to_string());
    let (span_back, span_forward) = ((-span).to_string(), span.to_string());
    let way = |from: &str, over: &str| {
        let mut parameters = vec![("stAng", from), ("spanAng", over)];
        if hub {
            parameters.push(("ctrShpMap", "fNode"));
        }
        alg("cycle", &parameters)
    };
    let tall = if preset == "ellipse" { 1.0 } else { 0.62 };
    let mut rules = from_own("w", "ch", "node", "w", 0.3);
    rules += &from_other("h", "ch", "node", "w", "node", tall);
    rules += &gap_of("sibSp", "", "ch", "w", "node", 0.35);
    if arrows {
        rules += &from_other("w", "ch", "arrow", "w", "node", 0.25);
        rules += &from_other("h", "ch", "arrow", "w", "node", 0.3);
    }
    rules += &one_size("node");
    let after = if arrows {
        after_item(span.abs() >= 360, &arrow())
    } else {
        String::new()
    };
    format!(
        "{}{}{}",
        either_way(&way(&start, &span_forward), &way(&start_back, &span_back)),
        constraints(&rules),
        each_item(
            "items",
            "",
            &format!(
                "{}{after}",
                words("node", "node1", preset, "desOrSelf", &[])
            )
        )
    )
}

/// A line from a card to a card below it, leaving at `from`, arriving at `to`.
fn joining(from: &str, to: &str) -> String {
    alg(
        "conn",
        &[
            ("dim", "1D"),
            ("connRout", "bend"),
            ("endSty", "noArr"),
            ("srcNode", "card"),
            ("dstNode", "card"),
            ("begPts", from),
            ("endPts", to),
        ],
    )
}

fn tree(kind: Tree) -> String {
    let hang = |alignment: &str| alg("hierRoot", &[("hierAlign", alignment)]);
    let across = |direction: &str| alg("hierChild", &[("linDir", direction)]);
    let side_by_side = || either_way(&across("fromL"), &across("fromR"));
    // A branch's own algorithm, its line's, and that of its branches.
    let (root, line, below) = match kind {
        Tree::Down => (hang("tCtrCh"), joining("bCtr", "tCtr"), side_by_side()),
        Tree::Across => (
            either_way(&hang("lCtrCh"), &hang("rCtrCh")),
            either_way(&joining("midR", "midL"), &joining("midL", "midR")),
            across("fromT"),
        ),
        Tree::Indented => (
            hang("tL"),
            joining("bCtr", "midL"),
            alg("hierChild", &[("linDir", "fromT"), ("chAlign", "l")]),
        ),
    };
    // The branch of one item: its card, then its own branches.
    let branch = |children: &str| {
        layout_node(
            "branch",
            "",
            &format!(
                "{root}{NO_SHAPE}{}{}{}",
                pres_of(""),
                words("card", "node1", "rect", "self", &[]),
                layout_node(
                    "children",
                    "",
                    &format!("{below}{NO_SHAPE}{}{children}", pres_of(""))
                )
            ),
        )
    };
    let joined = format!(
        "<dgm:forEach name=\"up\" axis=\"precedSib\" ptType=\"parTrans\" st=\"-1\" cnt=\"1\">{}</dgm:forEach>",
        layout_node(
            "line",
            "parChTrans1D2",
            &format!("{line}{}{}", shape("conn"), pres_of(""))
        )
    );
    let again = "<dgm:forEach name=\"again\" ref=\"below\"/>";
    let below_items = each_item("below", "", &format!("{joined}{}", branch(again)));
    let (card_wide, card_tall, sibling, level) = match kind {
        Tree::Down => (1.0, 0.6, 0.12, 0.3),
        Tree::Across => (1.0, 0.45, 0.12, 0.25),
        Tree::Indented => (1.0, 0.3, 0.1, 0.1),
    };
    let mut rules = from_own("w", "des", "card", "w", card_wide);
    rules += &from_other("h", "des", "card", "w", "card", card_tall);
    rules += &gap_of("sibSp", "", "des", "w", "card", sibling);
    rules += &gap_of("sibSp", "des", "des", "w", "card", sibling);
    rules += &gap_of("sp", "des", "des", "w", "card", level);
    if kind == Tree::Indented {
        rules += "<dgm:constr type=\"alignOff\" for=\"des\" val=\"0.25\"/>";
    }
    rules += &one_size("card");
    let top = if kind == Tree::Across {
        across("fromT")
    } else {
        side_by_side()
    };
    format!(
        "{top}{}{}",
        constraints(&rules),
        each_item("tops", "", &branch(&below_items))
    )
}

fn framed_grid() -> String {
    let inner = layout_node(
        "grid",
        "",
        &format!(
            "{NO_SHAPE}{}{}",
            pres_of(""),
            grid("rect", 0.75, 0.04, None, "")
        ),
    );
    let back = layout_node(
        "frame",
        "bgShp",
        &format!("{}{}{}", alg("sp", &[]), shape("roundRect"), pres_of("")),
    );
    format!(
        "{}{}{back}{inner}",
        alg("composite", &[]),
        constraints(
            &[
                placed("frame", 0.0, 0.0, 1.0, 1.0),
                placed("grid", 0.04, 0.05, 0.92, 0.9)
            ]
            .concat()
        ),
    )
}

fn titled_grid() -> String {
    let title = each_item(
        "first",
        " st=\"1\" cnt=\"1\"",
        &words("title", "node1", "rect", "desOrSelf", &[]),
    );
    let rest = layout_node(
        "rest",
        "",
        &format!(
            "{NO_SHAPE}{}{}",
            pres_of(""),
            grid("rect", 0.62, 0.04, None, " st=\"2\"")
        ),
    );
    let rules = [
        from_own("w", "ch", "title", "w", 1.0),
        from_own("h", "ch", "title", "h", 0.2),
        from_own("w", "ch", "rest", "w", 1.0),
        from_own("h", "ch", "rest", "h", 0.76),
        "<dgm:constr type=\"sp\" refType=\"h\" fact=\"0.04\"/>".to_owned(),
        one_size("title"),
    ]
    .concat();
    format!(
        "{}{}{title}{rest}",
        alg("lin", &[("linDir", "fromT")]),
        constraints(&rules)
    )
}

fn pyramid(preset: &str, inverted: bool) -> String {
    let direction = if inverted { "fromT" } else { "fromB" };
    let level = words("level", "node1", preset, "desOrSelf", &[]);
    format!(
        "{}{}{}",
        alg("pyra", &[("linDir", direction)]),
        constraints(&one_size("level")),
        each_item("items", "", &level)
    )
}

/// The placeholder for an item's picture.
fn picture(preset: &str) -> String {
    layout_node(
        "picture",
        "bgImgPlace1",
        &format!(
            "{}<dgm:shape type=\"{preset}\" blipPhldr=\"1\"><dgm:adjLst/></dgm:shape>{}",
            alg("sp", &[]),
            pres_of("")
        ),
    )
}

/// One item as a picture and its caption, placed by `rules`.
fn pictured(preset: &str, rules: &str, caption: &[(&str, &str)]) -> String {
    layout_node(
        "tile",
        "",
        &format!(
            "{}{NO_SHAPE}{}{}{}{}",
            alg("composite", &[]),
            pres_of(""),
            constraints(rules),
            picture(preset),
            words("caption", "node1", "rect", "desOrSelf", caption),
        ),
    )
}

fn picture_tiles() -> String {
    let inside = [
        placed("picture", 0.0, 0.0, 1.0, 0.7),
        placed("caption", 0.0, 0.7, 1.0, 0.3),
    ]
    .concat();
    let rules = [
        from_own("w", "ch", "tile", "w", 1.0),
        from_other("h", "ch", "tile", "w", "tile", 0.8),
        from_other("w", "ch", "between", "w", "tile", 0.1),
        gap_of("sp", "", "ch", "w", "between", 1.0),
        one_size("caption"),
    ]
    .concat();
    format!(
        "{}{}{}",
        either_way(&snake(None, "tL"), &snake(None, "tR")),
        constraints(&rules),
        each_item(
            "items",
            "",
            &format!(
                "{}{}",
                pictured("rect", &inside, &[]),
                after_item(false, &space("", ""))
            )
        )
    )
}

fn picture_rows() -> String {
    // The picture is as wide as the row is high: an eighth of its width.
    let inside = [
        placed("picture", 0.0, 0.0, 0.125, 1.0),
        placed("caption", 0.15, 0.0, 0.85, 1.0),
    ]
    .concat();
    let rules = [
        from_own("w", "ch", "tile", "w", 1.0),
        from_other("h", "ch", "tile", "w", "tile", 0.125),
        gap_of("sp", "", "ch", "h", "tile", 0.2),
        one_size("caption"),
    ]
    .concat();
    format!(
        "{}{}{}",
        alg("lin", &[("linDir", "fromT")]),
        constraints(&rules),
        each_item(
            "items",
            "",
            &pictured("ellipse", &inside, &[("parTxLTRAlign", "l")])
        )
    )
}

fn picture_strip() -> String {
    let inside = [
        placed("picture", 0.0, 0.0, 1.0, 0.75),
        placed("caption", 0.0, 0.77, 1.0, 0.23),
    ]
    .concat();
    let rules = [
        from_own("w", "ch", "tile", "w", 1.0),
        from_other("h", "ch", "tile", "w", "tile", 1.3),
        gap_of("sp", "", "ch", "w", "tile", 0.06),
        one_size("caption"),
    ]
    .concat();
    format!(
        "{}{}{}",
        either_way(
            &alg("lin", &[("linDir", "fromL")]),
            &alg("lin", &[("linDir", "fromR")])
        ),
        constraints(&rules),
        each_item("items", "", &pictured("rect", &inside, &[]))
    )
}

impl KernLayout {
    /// The `uniqueId` of its definition.
    pub fn id(&self) -> String {
        format!("{LAYOUT_ID}{}", self.key)
    }

    /// Its `layoutDef` part, in the transitional or the strict form.
    pub fn definition(&self, strict: bool) -> Vec<u8> {
        let body = match self.family {
            Family::Snake {
                shape,
                tall,
                gap,
                per_row,
            } => grid(shape, tall, gap, per_row, ""),
            family @ Family::Line { .. } => row(family),
            Family::Columns => columns(),
            family @ Family::Cycle { .. } => round(family),
            Family::Tree(kind) => tree(kind),
            Family::FramedGrid => framed_grid(),
            Family::TitledGrid => titled_grid(),
            Family::Pyramid { shape, inverted } => pyramid(shape, inverted),
            Family::PictureTiles => picture_tiles(),
            Family::PictureRows => picture_rows(),
            Family::PictureStrip => picture_strip(),
        };
        let root = layout_node(
            "diagram",
            "",
            &format!("<dgm:varLst><dgm:dir/><dgm:resizeHandles val=\"exact\"/></dgm:varLst>{body}"),
        );
        let (diagram, drawing) = crate::namespaces(strict);
        format!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\
             <dgm:layoutDef xmlns:dgm=\"{diagram}\" xmlns:a=\"{drawing}\" uniqueId=\"{}\">\
             <dgm:title val=\"{}\"/><dgm:desc val=\"\"/><dgm:catLst><dgm:cat type=\"{}\" pri=\"10000\"/></dgm:catLst>\
             {root}</dgm:layoutDef>",
            self.id(),
            self.name,
            self.category.name(),
        )
        .into_bytes()
    }
}
