// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! The tokens of a module's source (MS-VBAL section 3).

use crate::ast::Literal;
use crate::date;

#[derive(Debug, Clone, PartialEq)]
pub(crate) enum TokenKind {
    /// A name; reserved words are names too, and the parser tells them apart.
    Name(String),
    /// `[a foreign name]`.
    Bracketed(String),
    Literal(Literal),
    Punct(&'static str),
    Newline,
    End,
}

#[derive(Debug, Clone)]
pub(crate) struct Token {
    pub kind: TokenKind,
    pub line: u32,
    /// Whether white space or a line continuation comes right before.
    pub spaced: bool,
    /// A type character written onto a name, such as the `$` of `Left$`.
    pub suffix: Option<char>,
}

/// A source line that cannot be split into tokens.
#[derive(Debug)]
pub(crate) struct LexError {
    pub line: u32,
    pub why: String,
}

/// Longest first, so that `<=` is not read as `<` and `=`.
const PUNCT: [&str; 28] = [
    ":=", "<>", "><", "<=", "=<", ">=", "=>", "(", ")", "+", "-", "*", "/", "\\", "^", "&", "=",
    "<", ">", ",", ".", "!", ":", ";", "#", "?", "{", "}",
];
/// Decimal digits a `Currency` literal holds after the point.
const CURRENCY_PLACES: i64 = 10_000;

struct Lexer {
    chars: Vec<char>,
    at: usize,
    line: u32,
    tokens: Vec<Token>,
    spaced: bool,
}

fn is_blank(c: char) -> bool {
    c == ' ' || c == '\t' || c == '\u{3000}' || c == '\u{19}'
}

fn is_line_end(c: char) -> bool {
    matches!(c, '\r' | '\n' | '\u{2028}' | '\u{2029}')
}

fn starts_name(c: char) -> bool {
    c.is_alphabetic()
}

fn in_name(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

impl Lexer {
    fn peek(&self, ahead: usize) -> Option<char> {
        self.chars.get(self.at + ahead).copied()
    }

    fn fail<T>(&self, why: impl Into<String>) -> Result<T, LexError> {
        Err(LexError {
            line: self.line,
            why: why.into(),
        })
    }

    fn push(&mut self, kind: TokenKind, suffix: Option<char>) {
        self.tokens.push(Token {
            kind,
            line: self.line,
            spaced: std::mem::take(&mut self.spaced),
            suffix,
        });
    }

    fn take_line_end(&mut self) {
        if self.peek(0) == Some('\r') && self.peek(1) == Some('\n') {
            self.at += 1;
        }
        self.at += 1;
        self.line += 1;
    }

    /// A `_` after white space at the end of a line joins the next line.
    fn continuation(&mut self) -> bool {
        if self.peek(0) != Some('_') {
            return false;
        }
        let before = self.at.checked_sub(1).map(|at| self.chars[at]);
        if before.is_some_and(|c| !is_blank(c) && !is_line_end(c)) {
            return false;
        }
        let mut ahead = 1;
        while self.peek(ahead).is_some_and(is_blank) {
            ahead += 1;
        }
        match self.peek(ahead) {
            Some(c) if is_line_end(c) => {
                self.at += ahead;
                self.take_line_end();
                self.spaced = true;
                true
            }
            None => {
                self.at += ahead;
                true
            }
            _ => false,
        }
    }

    fn comment(&mut self) {
        while let Some(c) = self.peek(0) {
            if is_line_end(c) {
                return;
            }
            if !self.continuation() {
                self.at += 1;
            }
        }
    }

    fn at_statement_start(&self) -> bool {
        self.tokens
            .last()
            .is_none_or(|t| matches!(t.kind, TokenKind::Newline | TokenKind::Punct(":")))
    }

    fn string(&mut self) -> Result<(), LexError> {
        self.at += 1;
        let mut text = String::new();
        loop {
            match self.peek(0) {
                Some('"') if self.peek(1) == Some('"') => {
                    text.push('"');
                    self.at += 2;
                }
                Some('"') => break,
                Some(c) if !is_line_end(c) => {
                    text.push(c);
                    self.at += 1;
                }
                _ => return self.fail("a string has no closing quote"),
            }
        }
        self.at += 1;
        let units: Vec<u16> = text.encode_utf16().collect();
        self.push(TokenKind::Literal(Literal::String(units.into())), None);
        Ok(())
    }

    fn name(&mut self) {
        let start = self.at;
        while self.peek(0).is_some_and(in_name) {
            self.at += 1;
        }
        let name: String = self.chars[start..self.at].iter().collect();
        if name.eq_ignore_ascii_case("rem") && self.at_statement_start() {
            self.comment();
            return;
        }
        let next = self.peek(1);
        let joined = |c: Option<char>| c.is_some_and(|c| in_name(c) || c == '"');
        let suffix = match self.peek(0) {
            Some(c @ ('%' | '@' | '$')) => Some(c),
            Some(c @ ('&' | '#')) if !joined(next) => Some(c),
            Some('^') if !joined(next) && next != Some('(') => Some('^'),
            // `a!b` is dictionary access, not a `Single`.
            Some('!') if !next.is_some_and(|c| starts_name(c) || c == '[') => Some('!'),
            _ => None,
        };
        if suffix.is_some() {
            self.at += 1;
        }
        self.push(TokenKind::Name(name), suffix);
    }

    fn digits(&mut self, radix: u32, into: &mut String) {
        while let Some(c) = self.peek(0).filter(|c| c.is_digit(radix)) {
            into.push(c);
            self.at += 1;
        }
    }

    /// `&H1F`, `&O17` or `&17`, with an optional `&` or `^` after it.
    fn radix_number(&mut self) -> Result<(), LexError> {
        let radix = match self.peek(1) {
            Some('h' | 'H') => {
                self.at += 2;
                16
            }
            Some('o' | 'O') => {
                self.at += 2;
                8
            }
            _ => {
                self.at += 1;
                8
            }
        };
        let mut digits = String::new();
        self.digits(radix, &mut digits);
        let Ok(bits) = u64::from_str_radix(&digits, radix) else {
            return self.fail("a number is too large");
        };
        let suffix = self.peek(0).filter(|c| matches!(c, '&' | '^' | '%'));
        if suffix.is_some() {
            self.at += 1;
        }
        // The bits of the type, read as signed.
        let value = match suffix {
            Some('^') => Literal::LongLong(bits as i64),
            Some('&') => match u32::try_from(bits) {
                Ok(b) => Literal::Long(b as i32),
                Err(_) => return self.fail("a number is too large for a Long"),
            },
            _ => match (u16::try_from(bits), u32::try_from(bits)) {
                (Ok(b), _) => Literal::Integer(b as i16),
                (_, Ok(b)) => Literal::Long(b as i32),
                _ => return self.fail("a number is too large for a Long"),
            },
        };
        self.push(TokenKind::Literal(value), None);
        Ok(())
    }

    fn number(&mut self) -> Result<(), LexError> {
        let mut text = String::new();
        self.digits(10, &mut text);
        let mut whole = true;
        if self.peek(0) == Some('.') && self.peek(1).is_none_or(|c| !starts_name(c)) {
            whole = false;
            text.push('.');
            self.at += 1;
            self.digits(10, &mut text);
        }
        if matches!(self.peek(0), Some('e' | 'E' | 'd' | 'D')) {
            let signed = matches!(self.peek(1), Some('+' | '-'));
            let digit_at = if signed { 2 } else { 1 };
            if self.peek(digit_at).is_some_and(|c| c.is_ascii_digit()) {
                whole = false;
                text.push('e');
                if signed {
                    text.extend(self.peek(1));
                }
                self.at += digit_at;
                self.digits(10, &mut text);
            }
        }
        let suffix = self
            .peek(0)
            .filter(|c| matches!(c, '%' | '&' | '^' | '!' | '#' | '@'));
        if suffix.is_some() {
            self.at += 1;
        }
        let Some(float) = text.parse::<f64>().ok().filter(|n| n.is_finite()) else {
            return self.fail("a number is not written well");
        };
        let integral = || text.parse::<i64>().ok().filter(|_| whole);
        let literal = match suffix {
            Some('%') => integral()
                .and_then(|n| i16::try_from(n).ok())
                .map(Literal::Integer),
            Some('&') => integral()
                .and_then(|n| i32::try_from(n).ok())
                .map(Literal::Long),
            Some('^') => integral().map(Literal::LongLong),
            Some('!') => Some(Literal::Single(float as f32)),
            Some('#') => Some(Literal::Double(float)),
            Some('@') => {
                let scaled = (float * CURRENCY_PLACES as f64).round_ties_even();
                (scaled.abs() < i64::MAX as f64).then_some(Literal::Currency(scaled as i64))
            }
            _ => Some(match integral() {
                Some(n) => match (i16::try_from(n), i32::try_from(n)) {
                    (Ok(n), _) => Literal::Integer(n),
                    (_, Ok(n)) => Literal::Long(n),
                    _ => Literal::Double(float),
                },
                None => Literal::Double(float),
            }),
        };
        match literal {
            Some(literal) if float.is_finite() => {
                self.push(TokenKind::Literal(literal), None);
                Ok(())
            }
            _ => self.fail("a number is too large for its type"),
        }
    }

    /// `#1/31/2020 4:05 PM#`, or a plain `#` when what follows is no date.
    fn date_or_hash(&mut self) {
        let closing = self.chars[self.at + 1..]
            .iter()
            .position(|&c| c == '#' || is_line_end(c));
        if let Some(length) = closing {
            let end = self.at + 1 + length;
            let text: String = self.chars[self.at + 1..end].iter().collect();
            let closed = self.chars[end] == '#';
            if let Some(serial) = date::parse(&text, false).filter(|_| closed) {
                self.at = end + 1;
                self.push(TokenKind::Literal(Literal::Date(serial)), None);
                return;
            }
        }
        self.at += 1;
        self.push(TokenKind::Punct("#"), None);
    }

    fn punct(&mut self) -> Result<(), LexError> {
        for mark in PUNCT {
            let found = mark
                .chars()
                .enumerate()
                .all(|(i, c)| self.peek(i) == Some(c));
            if found {
                self.at += mark.len();
                self.push(TokenKind::Punct(mark), None);
                return Ok(());
            }
        }
        let c = self.peek(0).unwrap_or(' ');
        self.fail(format!("the character {c:?} is not part of VBA"))
    }

    fn run(mut self) -> Result<Vec<Token>, LexError> {
        while let Some(c) = self.peek(0) {
            if is_blank(c) {
                self.spaced = true;
                self.at += 1;
            } else if is_line_end(c) {
                self.push(TokenKind::Newline, None);
                self.take_line_end();
            } else if c == '_' && self.continuation() {
            } else if c == '\'' {
                self.comment();
            } else if c == '"' {
                self.string()?;
            } else if starts_name(c) {
                self.name();
            } else if c == '[' {
                let Some(length) = self.chars[self.at + 1..]
                    .iter()
                    .position(|&c| c == ']' || is_line_end(c))
                    .filter(|&l| self.chars[self.at + 1 + l] == ']')
                else {
                    return self.fail("a name in brackets is not closed");
                };
                let name = self.chars[self.at + 1..self.at + 1 + length]
                    .iter()
                    .collect();
                self.at += length + 2;
                self.push(TokenKind::Bracketed(name), None);
            } else if c.is_ascii_digit()
                || (c == '.'
                    && self.peek(1).is_some_and(|c| c.is_ascii_digit())
                    && !self.tokens.last().is_some_and(|t| {
                        matches!(t.kind, TokenKind::Name(_) | TokenKind::Punct(")")) && !self.spaced
                    }))
            {
                self.number()?;
            } else if c == '&'
                && ((matches!(self.peek(1), Some('h' | 'H'))
                    && self.peek(2).is_some_and(|c| c.is_ascii_hexdigit()))
                    || (matches!(self.peek(1), Some('o' | 'O'))
                        && self.peek(2).is_some_and(|c| c.is_digit(8)))
                    || self.peek(1).is_some_and(|c| c.is_digit(8)))
            {
                self.radix_number()?;
            } else if c == '#' {
                self.date_or_hash();
            } else {
                self.punct()?;
            }
        }
        self.push(TokenKind::Newline, None);
        self.push(TokenKind::End, None);
        Ok(self.tokens)
    }
}

pub(crate) fn tokens(source: &str) -> Result<Vec<Token>, LexError> {
    Lexer {
        chars: source.chars().collect(),
        at: 0,
        line: 1,
        tokens: Vec::new(),
        spaced: false,
    }
    .run()
}
