// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! The linear form equations are typed in: UnicodeMath (Unicode Technical
//! Note 28, version 3.2), for the structures of OMML. A property the form has
//! no way to say, such as a box's sides, is not written; [`crate::write`]
//! keeps it from the equation being edited.

mod parse;
mod print;

pub use parse::{from_linear, LinearError};
pub use print::to_linear;

use crate::model::{BorderBoxNode, MathRun, Node, Position, RunStyle};

/// Function names set upright and applied to what follows them.
pub(crate) const FUNCTIONS: [&str; 34] = [
    "arccos", "arccot", "arccsc", "arcsec", "arcsin", "arctan", "arg", "cos", "cosh", "cot",
    "coth", "csc", "csch", "deg", "det", "dim", "exp", "gcd", "hom", "inf", "ker", "lg", "lim",
    "liminf", "limsup", "ln", "log", "max", "min", "sec", "sech", "sin", "sinh", "sup",
];
/// Names that are applied, beside the above.
pub(crate) const MORE_FUNCTIONS: [&str; 3] = ["tan", "tanh", "Pr"];

/// The pairs of brackets that stand for themselves.
pub(crate) const PAIRS: [(char, char); 8] = [
    ('(', ')'),
    ('[', ']'),
    ('{', '}'),
    ('⟨', '⟩'),
    ('⌈', '⌉'),
    ('⌊', '⌋'),
    ('⟦', '⟧'),
    ('‖', '‖'),
];

/// The characters that stretch over or under their base, and whether over.
pub(crate) const STRETCHY: [(char, bool); 14] = [
    ('⏞', true),
    ('⏟', false),
    ('⏜', true),
    ('⏝', false),
    ('⏠', true),
    ('⏡', false),
    ('⎴', true),
    ('⎵', false),
    ('←', false),
    ('→', false),
    ('↔', false),
    ('⇐', false),
    ('⇒', false),
    ('⇔', false),
];

/// Whether a character is part of an operand: a letter or a digit.
pub(crate) fn operand(c: char) -> bool {
    c.is_alphanumeric()
}

/// Whether a character is a combining mark an accent is written with.
pub(crate) fn combining(c: char) -> bool {
    matches!(c, '\u{300}'..='\u{36f}' | '\u{20d0}'..='\u{20ff}')
}

/// The stretched characters that are also operators.
pub(crate) fn is_arrow(c: char) -> bool {
    matches!(c, '←' | '→' | '↔' | '⇐' | '⇒' | '⇔')
}

/// Whether a character can be the last one of an operand.
pub(crate) fn ends_an_operand(c: char) -> bool {
    operand(c) || combining(c) || c == '〗' || c == '┤' || PAIRS.iter().any(|&(_, end)| end == c)
}

/// The letter a mathematical italic letter stands for, and the hyphen for
/// the minus sign, as they are typed.
pub(crate) fn typed(c: char) -> char {
    let code = u32::from(c);
    let plain = match code {
        0x1D434..=0x1D44D => Some(u32::from('A') + code - 0x1D434),
        0x1D44E..=0x1D467 => Some(u32::from('a') + code - 0x1D44E),
        // The italic Greek letters, in the block's order.
        0x1D6E2..=0x1D6FA if code != 0x1D6F3 => Some(u32::from('Α') + code - 0x1D6E2),
        0x1D6FC..=0x1D714 => Some(u32::from('α') + code - 0x1D6FC),
        _ => None,
    };
    match c {
        'ℎ' => 'h',
        '−' => '-',
        '\u{1D715}' => '∂',
        '\u{1D716}' => 'ϵ',
        '\u{1D717}' => 'ϑ',
        '\u{1D719}' => 'ϕ',
        '\u{1D71A}' => 'ϱ',
        '\u{1D71B}' => 'ϖ',
        _ => plain.and_then(char::from_u32).unwrap_or(c),
    }
}

/// A list of nodes as the linear form can say it, all the way down:
/// properties left out, the letters as typed, neighbouring runs joined and
/// resized arguments opened. Two equations with the same answer here are
/// typed the same.
pub fn normalized(nodes: &[Node]) -> Vec<Node> {
    let mut out: Vec<Node> = Vec::new();
    for node in nodes {
        match node {
            Node::Run(run) => {
                let text: String = if run.style.normal {
                    run.text.clone()
                } else {
                    run.text.chars().map(typed).collect()
                };
                add_run(&mut out, text, run.style.normal);
            }
            Node::Resized { body, .. } => {
                for inner in normalized(body) {
                    match inner {
                        Node::Run(run) => add_run(&mut out, run.text, run.style.normal),
                        other => out.push(other),
                    }
                }
            }
            other => out.push(structure(other)),
        }
    }
    out
}

fn add_run(out: &mut Vec<Node>, text: String, normal: bool) {
    if text.is_empty() {
        return;
    }
    match out.last_mut() {
        Some(Node::Run(last)) if last.style.normal == normal => last.text.push_str(&text),
        _ => out.push(Node::Run(MathRun {
            text,
            style: RunStyle {
                normal,
                ..RunStyle::default()
            },
            break_before: false,
            properties: 0,
        })),
    }
}

/// A structure with its arguments normalized and the rest as typing it
/// would leave it.
fn structure(node: &Node) -> Node {
    let mut node = node.clone();
    let all = |list: &mut Vec<Node>| *list = normalized(list);
    let option = |list: &mut Option<Vec<Node>>| {
        if let Some(list) = list {
            all(list);
        }
    };
    match &mut node {
        Node::Run(_) | Node::Resized { .. } => {}
        Node::Fraction {
            numerator,
            denominator,
            properties,
            ..
        } => {
            all(numerator);
            all(denominator);
            *properties = 0;
        }
        Node::Scripts {
            base,
            lower,
            upper,
            aligned,
            ..
        } => {
            all(base);
            option(lower);
            option(upper);
            *aligned = false;
        }
        Node::Radical {
            degree,
            body,
            properties,
        } => {
            option(degree);
            if degree.as_ref().is_some_and(Vec::is_empty) {
                *degree = None;
            }
            all(body);
            *properties = 0;
        }
        Node::Nary(n) => {
            option(&mut n.lower);
            option(&mut n.upper);
            all(&mut n.body);
            n.grow = false;
            n.properties = 0;
        }
        Node::Delimiter(d) => {
            d.parts.iter_mut().for_each(all);
            if d.parts.len() < 2 {
                d.separator = Some('|');
            }
            d.grow = true;
            d.match_content = false;
            d.properties = 0;
        }
        Node::Function { name, argument } => {
            all(name);
            all(argument);
        }
        Node::Accent(a) => {
            all(&mut a.body);
            a.properties = 0;
        }
        Node::Bar {
            body, properties, ..
        } => {
            all(body);
            *properties = 0;
        }
        Node::Limit { base, limit, .. } => {
            all(base);
            all(limit);
        }
        Node::GroupCharacter {
            character,
            position,
            body,
            properties,
        } => {
            if let Some(&(_, over)) = STRETCHY.iter().find(|(c, _)| c == character) {
                *position = if over {
                    Position::Top
                } else {
                    Position::Bottom
                };
            }
            all(body);
            *properties = 0;
        }
        Node::BorderBox(b) => {
            *b = BorderBoxNode {
                top: true,
                bottom: true,
                left: true,
                right: true,
                body: normalized(&b.body),
                ..BorderBoxNode::default()
            };
        }
        Node::Boxed { operator, body } => {
            *operator = false;
            all(body);
        }
        Node::Phantom(p) => {
            all(&mut p.body);
            p.zero_width = false;
            p.zero_ascent = false;
            p.zero_descent = false;
        }
        Node::Matrix {
            rows,
            columns,
            properties,
        } => {
            rows.iter_mut().flatten().for_each(all);
            columns.clear();
            *properties = 0;
        }
        Node::EquationArray { rows, properties } => {
            rows.iter_mut().for_each(all);
            *properties = 0;
        }
    }
    node
}
