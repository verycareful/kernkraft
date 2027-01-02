// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Conditional compilation (MS-VBAL section 3.4): the lines a module's `#If`
//! leaves out are dropped before parsing.

use std::collections::HashMap;

use super::Parser;
use crate::ast::{BinaryOp, Expr, Literal, UnaryOp};
use crate::lex::{Token, TokenKind};

/// VBA's `True`.
const TRUE: f64 = -1.0;

/// The constants the environment defines. Kern stands in for a 64-bit Office
/// on Windows, which is what decks' macros are written for.
const DEFINED: [(&str, f64); 6] = [
    ("vba6", TRUE),
    ("vba7", TRUE),
    ("win64", TRUE),
    ("win32", TRUE),
    ("win16", 0.0),
    ("mac", 0.0),
];

struct Block {
    /// The lines here are kept.
    active: bool,
    /// Some branch of this `#If` has been kept.
    taken: bool,
    /// The lines around the block are kept.
    outer: bool,
    /// Its `#Else` has been passed.
    closed: bool,
}

fn value(expr: &Expr, constants: &HashMap<String, f64>) -> Option<f64> {
    let truth = |b: bool| if b { TRUE } else { 0.0 };
    Some(match expr {
        Expr::Literal(Literal::Integer(n)) => f64::from(*n),
        Expr::Literal(Literal::Long(n)) => f64::from(*n),
        Expr::Literal(Literal::Double(n)) => *n,
        Expr::Literal(Literal::Boolean(b)) => truth(*b),
        // An undefined constant is Empty.
        Expr::Name(name) => constants.get(&name.key).copied().unwrap_or(0.0),
        Expr::Paren(inner) => value(inner, constants)?,
        Expr::Unary(op, inner) => {
            let v = value(inner, constants)?;
            match op {
                UnaryOp::Negate => -v,
                UnaryOp::Not => f64::from(!(v as i32)),
            }
        }
        Expr::Binary(first, rest) => {
            let mut left = value(first, constants)?;
            for (op, right) in rest {
                let right = value(right, constants)?;
                left = match op {
                    BinaryOp::Add => left + right,
                    BinaryOp::Subtract => left - right,
                    BinaryOp::Multiply => left * right,
                    BinaryOp::Equal => truth(left == right),
                    BinaryOp::NotEqual => truth(left != right),
                    BinaryOp::Less => truth(left < right),
                    BinaryOp::Greater => truth(left > right),
                    BinaryOp::LessOrEqual => truth(left <= right),
                    BinaryOp::GreaterOrEqual => truth(left >= right),
                    BinaryOp::And => f64::from(left as i32 & right as i32),
                    BinaryOp::Or => f64::from(left as i32 | right as i32),
                    BinaryOp::Xor => f64::from(left as i32 ^ right as i32),
                    _ => return None,
                };
            }
            left
        }
        _ => return None,
    })
}

type Failure = (u32, String);

/// The expression of a directive, and whether `Then` may follow it.
fn condition(line: &[Token], constants: &HashMap<String, f64>) -> Result<f64, Failure> {
    let at_line = line.first().map_or(0, |t| t.line);
    let mut tokens = line.to_vec();
    for kind in [TokenKind::Newline, TokenKind::End] {
        tokens.push(Token {
            kind,
            line: at_line,
            spaced: false,
            suffix: None,
        });
    }
    let mut parser = Parser::new("", tokens);
    let expr = parser.expression().map_err(|e| (at_line, e.to_string()))?;
    parser.take_word("then");
    value(&expr, constants)
        .filter(|_| parser.at_line_end())
        .ok_or_else(|| (at_line, "this '#' line cannot be worked out".to_owned()))
}

fn word(token: Option<&Token>) -> String {
    match token.map(|t| &t.kind) {
        Some(TokenKind::Name(n)) => n.to_lowercase(),
        _ => String::new(),
    }
}

pub(super) fn compile(tokens: Vec<Token>, set: &[(String, i64)]) -> Result<Vec<Token>, Failure> {
    let mut constants: HashMap<String, f64> = DEFINED
        .iter()
        .map(|&(n, v)| (n.to_owned(), v))
        .chain(set.iter().map(|(n, v)| (n.to_lowercase(), *v as f64)))
        .collect();
    let mut blocks: Vec<Block> = Vec::new();
    let mut kept = Vec::with_capacity(tokens.len());
    for line in tokens.split_inclusive(|t| t.kind == TokenKind::Newline) {
        let active = blocks.last().is_none_or(|b| b.active);
        let directive = matches!(line.first().map(|t| &t.kind), Some(TokenKind::Punct("#")));
        if !directive {
            if active || matches!(line.first().map(|t| &t.kind), Some(TokenKind::End)) {
                kept.extend_from_slice(line);
            }
            continue;
        }
        let at_line = line[0].line;
        let body = &line[1..];
        let body = match body.split_last() {
            Some((last, rest)) if last.kind == TokenKind::Newline => rest,
            _ => body,
        };
        let stray = || (at_line, "this '#' line has no '#If' before it".to_owned());
        match word(body.first()).as_str() {
            "const" if active => {
                let name = word(body.get(1));
                if !matches!(body.get(2).map(|t| &t.kind), Some(TokenKind::Punct("="))) {
                    return Err((at_line, "'#Const' needs a name, '=' and a value".to_owned()));
                }
                let value = condition(body.get(3..).unwrap_or_default(), &constants)?;
                constants.insert(name, value);
            }
            "const" => {}
            "if" => {
                let holds = active && condition(&body[1..], &constants)? != 0.0;
                blocks.push(Block {
                    active: holds,
                    taken: holds,
                    outer: active,
                    closed: false,
                });
            }
            "elseif" => {
                let block = blocks.last_mut().filter(|b| !b.closed).ok_or_else(stray)?;
                block.active =
                    block.outer && !block.taken && condition(&body[1..], &constants)? != 0.0;
                block.taken |= block.active;
            }
            "else" => {
                let block = blocks.last_mut().filter(|b| !b.closed).ok_or_else(stray)?;
                block.closed = true;
                block.active = block.outer && !block.taken;
                block.taken = true;
            }
            "end" if word(body.get(1)) == "if" => {
                blocks.pop().ok_or_else(stray)?;
            }
            _ => return Err((at_line, "this '#' line is not a directive".to_owned())),
        }
    }
    if !blocks.is_empty() {
        let line = kept.last().map_or(0, |t| t.line);
        return Err((line, "an '#If' has no '#End If'".to_owned()));
    }
    if !matches!(kept.last().map(|t| &t.kind), Some(TokenKind::End)) {
        let line = tokens.last().map_or(0, |t| t.line);
        kept.push(Token {
            kind: TokenKind::End,
            line,
            spaced: false,
            suffix: None,
        });
    }
    Ok(kept)
}
