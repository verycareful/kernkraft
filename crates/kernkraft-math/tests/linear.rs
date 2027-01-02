// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! The linear form read and written: each formula of the table is read and
//! written back as it stands, and what is written reads as the same tree.

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::sync::Arc;

use common::{para, run};
use kernkraft_math::{from_linear, normalized, to_linear, write, FractionKind, Node, Position};
use kernkraft_opc::{Limits, XmlDoc};

/// Formulas in the form Kern writes them.
const FORMULAS: &[&str] = &[
    "x",
    "a+b=c",
    "-x",
    "2.5+1,000",
    "x^2",
    "x_i",
    "x_i^2",
    "x^(n+1)",
    "x^(-1)",
    "a_ij",
    "e^(x^2)",
    "a b^2",
    "(a+b)^2",
    "〖a+b〗^2",
    "ab_1 c",
    "(_2^3)x",
    "1/2",
    "a/b+c",
    "(a+1)/(b-1)",
    "((a+b))/2",
    "(a/b)/c",
    "1⁄2",
    "1∕2",
    "n¦k",
    "(n¦k)",
    "√x",
    "√(x+1)",
    "√(3&x)",
    "√(n&a+b)",
    "√x+1",
    "1/√(2^n)",
    "∑_(i=0)^n▒a_i",
    "∑_k▒〖1/k〗",
    "∏_(i=1)^n▒i",
    "∫_0^1▒〖f(x)dx〗",
    "∫▒x",
    "∫1_a^b▒x",
    "∑2_i▒x",
    "⋃_i▒A_i",
    "∑_i▒∑_j▒a_ij",
    "(a)",
    "[a+b]",
    "{x}",
    "⟨ψ⟩",
    "⌈x⌉",
    "⌊x⌋",
    "‖v‖",
    "|x|",
    "|q⟩",
    "⟨a│b⟩",
    "(a│b)",
    "├ \\|q┤⟩",
    "├(a┤]",
    "├⟨x┤|",
    "|0⟩├⟨1┤|",
    "f(x)",
    "sin\u{2061}x",
    "cos\u{2061}(a+b)",
    "sin^2\u{2061}θ",
    "log_2\u{2061}n",
    "lim┬(n→∞)\u{2061}a_n",
    "max┬x\u{2061}f(x)",
    "x̂",
    "x̅+y⃗",
    "(ab)̂",
    "¯x",
    "¯(x+y)",
    "▁z",
    "x┬y",
    "x┴y",
    "⏞(a+b+c)",
    "⏟x┬n",
    "⏟(a+b)┬n",
    "⏟x_1",
    "▭(E=mc^2)",
    "□(a+b)",
    "⟡x",
    "⬍a",
    "■(a&b@c&d)",
    "[■(1@0)]",
    "(■(1&0@0&1))",
    "█(a&=b@c&=d)",
    "{█(x&y@z&w)┤ ",
    "x^∞",
    "\"if \"x>0",
    "a\\_b",
    "\\(x\\)",
    "a\\ b",
    "α+β=γ",
    "A^†=A^(-1)",
    "|q_1⋯q_n⟩",
    "H^(⊗n)|0⟩",
    "→(a+b)",
    "⬍x 1",
    "x→(y)",
    "├\\\"x┤\\\\",
    "a〖→(x)〗",
    "f:A→(B×C)",
    "x→0",
    "∑_i▒〖a/b〗",
];

#[test]
fn formulas_are_written_back_as_they_stand() {
    let mut wrong = Vec::new();
    assert!(FORMULAS.len() >= 80);
    for formula in FORMULAS {
        match from_linear(formula) {
            Ok(tree) => {
                let written = to_linear(&tree);
                let again = from_linear(&written).unwrap_or_else(|e| panic!("{written}: {e}"));
                assert_eq!(normalized(&again), normalized(&tree), "{formula}");
                if written != *formula {
                    wrong.push(format!("{formula:?} -> {written:?}"));
                }
            }
            Err(e) => wrong.push(format!("{formula:?}: {e}")),
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

fn one(text: &str) -> Node {
    let mut tree = from_linear(text).unwrap();
    assert_eq!(tree.len(), 1, "{text}: {tree:?}");
    tree.remove(0)
}

#[test]
fn what_is_typed_becomes_the_structures_it_names() {
    let Node::Fraction {
        kind,
        numerator,
        denominator,
        ..
    } = one("(a+1)/2")
    else {
        panic!();
    };
    assert_eq!(kind, FractionKind::Bar);
    assert_eq!(to_linear(&numerator), "a+1");
    assert_eq!(to_linear(&denominator), "2");
    let Node::Scripts {
        base, lower, upper, ..
    } = one("x_i^2")
    else {
        panic!();
    };
    assert_eq!(to_linear(&base), "x");
    assert_eq!(to_linear(&lower.unwrap()), "i");
    assert_eq!(to_linear(&upper.unwrap()), "2");
    let Node::Nary(n) = one("\\sum_(i=1)^n i") else {
        panic!();
    };
    assert_eq!((n.operator, n.under_over), ('∑', true));
    assert_eq!(to_linear(&n.body), "i");
    let Node::Function { name, argument } = one("sin x") else {
        panic!();
    };
    assert_eq!(
        (to_linear(&name), to_linear(&argument)),
        ("sin".into(), "x".into())
    );
    let Node::Delimiter(d) = one("\\langle a|b\\rangle") else {
        panic!();
    };
    assert_eq!((d.open, d.close, d.parts.len()), (Some('⟨'), Some('⟩'), 2));
    let Node::Limit { position, .. } = one("lim┬(x→0)") else {
        panic!();
    };
    assert_eq!(position, Position::Bottom);
    // Fractions of fractions go from the left, and a space parts letters
    // that are one run all the same.
    assert_eq!(
        from_linear("a/b/c").unwrap(),
        from_linear("(a/b)/c").unwrap()
    );
    assert_eq!(
        from_linear("a_(i j)").unwrap(),
        from_linear("a_ij").unwrap()
    );
    // An arrow stretches over what follows it, but after an operand it is
    // an operator.
    let Node::GroupCharacter { character, .. } = one("→(a+b)") else {
        panic!();
    };
    assert_eq!(character, '→');
    assert!(matches!(
        from_linear("A→(B)").unwrap()[..],
        [Node::Run(_), Node::Delimiter(_)]
    ));
    // Math italic letters and the minus sign, as PowerPoint stores them,
    // are the letters and hyphen typed.
    assert_eq!(
        normalized(&from_linear("𝑥−1").unwrap()),
        from_linear("x-1").unwrap()
    );
}

#[test]
fn what_does_not_make_an_equation_says_where() {
    for (typed, at) in [
        ("x^", 2),
        ("(a+b", 4),
        ("a)", 1),
        ("\"abc", 0),
        ("■(a&b", 5),
        ("〖x", 2),
        ("a\\", 1),
    ] {
        let error = from_linear(typed).unwrap_err();
        assert_eq!(error.at, at, "{typed}: {error}");
    }
}

/// An equation as PowerPoint stores it, with math italic letters, the minus
/// sign and properties on every structure, is written in the form and read
/// back as the same equation.
#[test]
fn a_stored_equation_is_written_and_read_back() {
    let omml = format!(
        "<m:oMath>{x}<m:f><m:fPr><m:type m:val=\"skw\"/></m:fPr><m:num>{minus}</m:num>\
         <m:den>{two}</m:den></m:f>\
         <m:nary><m:naryPr><m:chr m:val=\"∑\"/><m:supHide m:val=\"1\"/></m:naryPr>\
         <m:sub>{k}</m:sub><m:sup/><m:e><m:d><m:e>{a}</m:e><m:e>{b}</m:e></m:d></m:e></m:nary>\
         <m:rad><m:radPr><m:degHide m:val=\"1\"/></m:radPr><m:deg/><m:e>{two}</m:e></m:rad>\
         <m:func><m:fName>{sin}</m:fName><m:e>{x}</m:e></m:func>\
         <m:sSup><m:e>{x}</m:e><m:sup>{two}</m:sup></m:sSup></m:oMath>",
        x = run("𝑥"),
        minus = run("−1"),
        two = run("2"),
        k = run("𝑘"),
        a = run("𝑎"),
        b = run("𝑏"),
        sin = run("sin"),
    );
    let read = para(&omml);
    assert!(read.problems.is_empty(), "{:?}", read.problems);
    let nodes = &read.equations[0].nodes;
    let typed = to_linear(nodes);
    assert_eq!(typed, "x(-1)⁄2∑_k▒(a│b)√2 sin\u{2061}x x^2");
    assert_eq!(normalized(&from_linear(&typed).unwrap()), normalized(nodes));
}

/// A slide-like document holding `omml` in an `a14:m`.
fn held(omml: &str) -> XmlDoc {
    let text = format!(
        "<a:p xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\" \
         xmlns:a14=\"http://schemas.microsoft.com/office/drawing/2010/main\" \
         xmlns:m=\"http://schemas.openxmlformats.org/officeDocument/2006/math\">\
         <a14:m><m:oMath>{omml}</m:oMath></a14:m></a:p>"
    );
    XmlDoc::parse(Arc::from(text.as_bytes()), &Limits::default()).unwrap()
}

/// Puts `typed` in the place of the equation of `doc`, and gives the whole
/// document as it then reads.
fn retyped(doc: &mut XmlDoc, typed: &str) -> String {
    let old = doc.children(doc.root()).next().unwrap();
    let nodes = from_linear(typed).unwrap();
    let new = write(doc, &nodes, false, false, Some(old), None).unwrap();
    doc.remove(old).unwrap();
    doc.insert(doc.root(), 0, new).unwrap();
    doc.sweep();
    String::from_utf8(doc.to_bytes()).unwrap()
}

#[test]
fn every_formula_written_as_omml_reads_as_it_was_typed() {
    for formula in FORMULAS {
        let mut doc = held("");
        let text = retyped(&mut doc, formula);
        let again = XmlDoc::parse(Arc::from(text.as_bytes()), &Limits::default()).unwrap();
        let equation = again.children(again.root()).next().unwrap();
        let read = kernkraft_math::read(&again, equation);
        assert!(read.problems.is_empty(), "{formula}: {:?}", read.problems);
        assert_eq!(
            normalized(&read.equations[0].nodes),
            normalized(&from_linear(formula).unwrap()),
            "{formula}: {text}"
        );
    }
}

#[test]
fn an_element_not_edited_is_kept() {
    let red = "<a:rPr lang=\"en-US\" sz=\"3100\"><a:solidFill><a:srgbClr val=\"FF0000\"/>\
               </a:solidFill></a:rPr>";
    let fraction = format!(
        "<m:f><m:fPr><m:ctrlPr>{red}</m:ctrlPr></m:fPr><m:num><m:r>{red}<m:t>a</m:t></m:r></m:num>\
         <m:den><m:r><m:t>b</m:t></m:r></m:den></m:f>"
    );
    let box_with_no_left = "<m:borderBox><m:borderBoxPr><m:hideLeft m:val=\"1\"/></m:borderBoxPr>\
                            <m:e><m:r><m:t>z</m:t></m:r></m:e></m:borderBox>";
    let mut doc = held(&format!(
        "{fraction}<m:r><m:t>+c</m:t></m:r>{box_with_no_left}"
    ));
    let text = retyped(&mut doc, "a/b+d▭z");
    // The fraction and the box keep their properties, which the typed form
    // does not say; the run that changed is written again.
    assert!(text.contains("val=\"FF0000\""), "{text}");
    assert!(text.contains("hideLeft"), "{text}");
    assert!(text.contains(">+d<") && !text.contains(">+c<"), "{text}");
}

/// Each of these builds a level a turn in a loop, past any stack.
#[test]
fn a_typed_equation_too_deep_to_lay_out_is_refused() {
    for link in ["^2", "/a", "\u{302}", "┬b"] {
        let typed = format!("x{}", link.repeat(10_000));
        assert!(from_linear(&typed).is_err(), "{link}");
    }
}

/// A structure whose content changed keeps the properties the typed form
/// cannot say.
#[test]
fn an_edited_structure_keeps_its_own_properties() {
    let mut doc = held(
        "<m:borderBox><m:borderBoxPr><m:hideTop m:val=\"1\"/><m:strikeH m:val=\"1\"/>\
         </m:borderBoxPr><m:e><m:r><m:t>x</m:t></m:r></m:e></m:borderBox>",
    );
    let old = doc.children(doc.root()).next().unwrap();
    let typed = to_linear(&kernkraft_math::read(&doc, old).equations[0].nodes).replace('x', "y");
    let text = retyped(&mut doc, &typed);
    assert!(text.contains("hideTop"), "{text}");
    assert!(text.contains("strikeH"), "{text}");
}
