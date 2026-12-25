// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! The model written in the linear form.

use crate::chars::is_integral;
use crate::model::{DelimiterNode, FractionKind, MathRun, NaryNode, Node, Position};

use super::{combining, ends_an_operand, is_arrow, normalized, operand, PAIRS, STRETCHY};

/// The characters that mean something in the linear form, and so are written
/// after a backslash where they stand for themselves.
const MEANING: &[char] = &[
    '\\', '/', '⁄', '∕', '¦', '_', '^', '┬', '┴', '&', '@', '(', ')', '[', ']', '{', '}', '⟨', '⟩',
    '⌈', '⌉', '⌊', '⌋', '⟦', '⟧', '‖', '|', '│', '∣', '〖', '〗', '├', '┤', '√', '∛', '∜', '▒',
    '█', '■', '⒨', '¯', '▁', '▭', '□', '⟡', '⬍', '"', '\u{2061}', ' ', '∑', '∏', '∐', '∫', '∬',
    '∭', '∮', '∯', '∰', '⋃', '⋂', '⋁', '⋀', '⨁', '⨂', '⨀', '⏞', '⏟', '⏜', '⏝', '⏠', '⏡', '⎴', '⎵',
];

/// `nodes` in the linear form.
pub fn to_linear(nodes: &[Node]) -> String {
    let mut out = String::new();
    write_list(&normalized(nodes), &mut out);
    out
}

/// Adds `piece`, with a space where it would otherwise run on into the
/// operand before it.
fn push(out: &mut String, piece: &str) {
    if runs_on(out, piece) {
        out.push(' ');
    }
    out.push_str(piece);
}

/// Whether `piece` would be read as more of the word `out` ends with:
/// letters and digits run together, as do the parts of a number.
fn runs_on(out: &str, piece: &str) -> bool {
    let mut before = out.chars().rev();
    let (last, earlier) = (before.next(), before.next());
    let mut after = piece.chars();
    let (first, second) = (after.next(), after.next());
    let digit = |c: Option<char>| c.is_some_and(|c| c.is_ascii_digit());
    let point = |c: Option<char>| matches!(c, Some('.' | ','));
    (last.is_some_and(operand) && first.is_some_and(operand))
        || (digit(last) && point(first) && digit(second))
        || (digit(earlier) && point(last) && digit(first))
}

fn write_list(nodes: &[Node], out: &mut String) {
    // Where an arrow written as an operator would take a bracket after it
    // for what it stretches over.
    let mut open_arrow = false;
    for node in nodes {
        let mut piece = written(node);
        // After an operand an arrow reads as an operator: invisible brackets
        // part the two.
        if matches!(node, Node::GroupCharacter { character, .. } if is_arrow(*character))
            && out.trim_end().chars().last().is_some_and(ends_an_operand)
        {
            piece = format!("〖{piece}〗");
        }
        if open_arrow && piece.starts_with(['(', '〖']) {
            out.push(' ');
        }
        push(out, &piece);
        open_arrow = matches!(node, Node::Run(run) if !run.style.normal
            && run.text.chars().last().is_some_and(is_arrow))
            && !out[..out.len() - out.chars().last().map_or(0, char::len_utf8)]
                .trim_end()
                .chars()
                .last()
                .is_some_and(ends_an_operand);
    }
}

fn list(nodes: &[Node]) -> String {
    let mut out = String::new();
    write_list(&normalized(nodes), &mut out);
    out
}

fn literal(text: &str) -> String {
    let mut out = String::new();
    for c in text.chars() {
        if MEANING.contains(&c) || combining(c) {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

/// `nodes` as the one argument of an operator: a single letter, number or
/// bracketed group as it is, anything longer in parentheses, which the
/// operator takes off again.
fn argument(nodes: &[Node]) -> String {
    let nodes = normalized(nodes);
    let written = list(&nodes);
    let simple = match &nodes[..] {
        [Node::Run(run)] if !run.style.normal => {
            !run.text.is_empty() && (run.text.chars().all(operand) || is_symbol(&run.text))
        }
        [Node::Delimiter(d)] => !is_parentheses(d),
        [Node::Radical { .. } | Node::Matrix { .. } | Node::EquationArray { .. }] => true,
        _ => false,
    };
    if simple {
        written
    } else {
        format!("({written})")
    }
}

/// Whether `text` is one symbol that needs no brackets as an argument, such
/// as a dagger or the infinity sign.
fn is_symbol(text: &str) -> bool {
    let mut chars = text.chars();
    matches!((chars.next(), chars.next()), (Some(c), None)
        if !MEANING.contains(&c)
            && !combining(c)
            // A sign waits for its operand.
            && !matches!(c, '+' | '-' | '−' | '±')
            && !STRETCHY.iter().any(|&(s, _)| s == c))
}

/// `nodes` as what an operator or function works on, which keeps its
/// parentheses.
fn body(nodes: &[Node]) -> String {
    let nodes = normalized(nodes);
    let written = list(&nodes);
    let simple = match &nodes[..] {
        // Nothing is written as empty brackets, or what comes next would be
        // taken for it.
        [] => false,
        [Node::Run(run)] => !run.style.normal && run.text.chars().all(operand),
        // A fraction's line would take the operator into its numerator.
        [Node::Fraction { .. }] => false,
        [_] => true,
        _ => false,
    };
    if simple {
        written
    } else {
        format!("〖{written}〗")
    }
}

/// A base of scripts: a letter or group as it is, longer in invisible
/// brackets.
fn base(nodes: &[Node]) -> String {
    let nodes = normalized(nodes);
    let written = list(&nodes);
    let simple = match &nodes[..] {
        [Node::Run(run)] => !run.style.normal && run.text.chars().all(operand),
        [Node::Delimiter(_)] => true,
        // A brace takes one operand, so what follows stands on the brace.
        [Node::GroupCharacter { character, .. }] => !is_arrow(*character),
        _ => false,
    };
    if simple {
        written
    } else {
        format!("〖{written}〗")
    }
}

/// A function's name: as it is where typing it would give the same, with
/// scripts or a limit as well, and in invisible brackets otherwise.
fn function_name(nodes: &[Node]) -> String {
    let nodes = normalized(nodes);
    match &nodes[..] {
        [Node::Scripts {
            base: of,
            before: false,
            ..
        }
        | Node::Limit { base: of, .. }]
            if matches!(&of[..], [Node::Run(run)] if !run.style.normal
                && run.text.chars().all(operand)) =>
        {
            list(&nodes)
        }
        _ => base(&nodes),
    }
}

fn is_parentheses(d: &DelimiterNode) -> bool {
    d.open == Some('(') && d.close == Some(')') && d.parts.len() == 1
}

fn run(run: &MathRun) -> String {
    if run.style.normal {
        format!(
            "\"{}\"",
            run.text.replace('\\', "\\\\").replace('"', "\\\"")
        )
    } else {
        literal(&run.text)
    }
}

fn delimiter(d: &DelimiterNode) -> String {
    let separator = match d.separator {
        Some('∣') => "∣",
        _ => "│",
    };
    let parts: Vec<String> = d.parts.iter().map(|p| list(p)).collect();
    let inside = parts.join(separator);
    match (d.open, d.close) {
        (Some(open), Some(close)) if PAIRS.contains(&(open, close)) => {
            format!("{open}{inside}{close}")
        }
        // Nothing closes it: `┤` and a space.
        (Some(open @ ('(' | '[' | '{' | '⟨' | '⌈' | '⌊' | '⟦')), None) => {
            format!("{open}{inside}┤ ")
        }
        (Some('|'), Some(close @ ('|' | '⟩'))) if !inside.contains('|') => {
            format!("|{inside}{close}")
        }
        (open, close) => {
            // A space stands for no bracket; a quote and a backslash are
            // only themselves after a backslash.
            let named = |c: Option<char>| match c {
                Some(c @ ('"' | '\\')) => format!("\\{c}"),
                Some(c) => c.to_string(),
                None => " ".to_owned(),
            };
            format!("├{}{inside}┤{}", named(open), named(close))
        }
    }
}

fn nary(n: &NaryNode) -> String {
    let mut out = n.operator.to_string();
    // A digit says where the limits go, where that is not the operator's way
    // (UTN 28, 3.4).
    if n.under_over == is_integral(n.operator) {
        out.push(if n.under_over { '1' } else { '2' });
    }
    if let Some(lower) = &n.lower {
        out.push('_');
        out.push_str(&argument(lower));
    }
    if let Some(upper) = &n.upper {
        out.push('^');
        out.push_str(&argument(upper));
    }
    out.push('▒');
    out.push_str(&body(&n.body));
    out
}

fn grid(mark: char, rows: &[Vec<Vec<Node>>]) -> String {
    let rows: Vec<String> = rows
        .iter()
        .map(|row| {
            let cells: Vec<String> = row.iter().map(|c| list(c)).collect();
            cells.join("&")
        })
        .collect();
    format!("{mark}({})", rows.join("@"))
}

fn written(node: &Node) -> String {
    match node {
        Node::Run(r) => run(r),
        Node::Fraction {
            kind,
            numerator,
            denominator,
            ..
        } => {
            let line = match kind {
                FractionKind::Bar => '/',
                FractionKind::Skewed => '⁄',
                FractionKind::Linear => '∕',
                FractionKind::Stack => '¦',
            };
            format!("{}{line}{}", argument(numerator), argument(denominator))
        }
        Node::Scripts {
            base: of,
            lower,
            upper,
            before,
            ..
        } => {
            let mut scripts = String::new();
            if let Some(lower) = lower {
                scripts.push('_');
                scripts.push_str(&argument(lower));
            }
            if let Some(upper) = upper {
                scripts.push('^');
                scripts.push_str(&argument(upper));
            }
            if *before {
                format!("({scripts}){}", base(of))
            } else {
                format!("{}{scripts}", base(of))
            }
        }
        Node::Radical {
            degree, body: of, ..
        } => match degree {
            Some(degree) => format!("√({}&{})", list(degree), list(of)),
            None => format!("√{}", argument(of)),
        },
        Node::Nary(n) => nary(n),
        Node::Delimiter(d) => delimiter(d),
        Node::Function { name, argument: of } => {
            format!("{}\u{2061}{}", function_name(name), body(of))
        }
        Node::Accent(a) => {
            let nodes = normalized(&a.body);
            let inside = list(&nodes);
            let single = matches!(&nodes[..], [Node::Run(r)] if r.text.chars().count() == 1
                && r.text.chars().all(operand));
            if single {
                format!("{inside}{}", a.accent)
            } else {
                format!("({inside}){}", a.accent)
            }
        }
        Node::Bar {
            position, body: of, ..
        } => {
            let mark = match position {
                Position::Top => '¯',
                Position::Bottom => '▁',
            };
            format!("{mark}{}", argument(of))
        }
        Node::Limit {
            position,
            base: of,
            limit,
        } => {
            let mark = match position {
                Position::Bottom => '┬',
                Position::Top => '┴',
            };
            format!("{}{mark}{}", base(of), argument(limit))
        }
        Node::GroupCharacter {
            character,
            body: of,
            ..
        } => {
            if is_arrow(*character) {
                format!("{character}({})", list(of))
            } else if STRETCHY.iter().any(|&(c, _)| c == *character) {
                format!("{character}{}", argument(of))
            } else {
                // A character with no form of its own here stays in the
                // equation being edited.
                format!("⏟{}", argument(of))
            }
        }
        Node::BorderBox(b) => format!("▭{}", argument(&b.body)),
        Node::Boxed { body: of, .. } => format!("□{}", argument(of)),
        Node::Phantom(p) => {
            let mark = if p.show { '⬍' } else { '⟡' };
            format!("{mark}{}", argument(&p.body))
        }
        Node::Matrix { rows, .. } => grid('■', rows),
        Node::EquationArray { rows, .. } => {
            let rows: Vec<String> = rows.iter().map(|r| row_of_array(r)).collect();
            format!("█({})", rows.join("@"))
        }
        Node::Resized { body: of, .. } => list(of),
    }
}

/// A row of an equation array: its `&` marks line it up, and are written as
/// they are.
fn row_of_array(row: &[Node]) -> String {
    list(row).replace("\\&", "&")
}
