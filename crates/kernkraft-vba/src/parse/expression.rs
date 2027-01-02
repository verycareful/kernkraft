// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Expressions (MS-VBAL section 5.6), from the loosest operator to the
//! tightest.

use super::{Parsed, Parser};
use crate::ast::*;
use crate::lex::TokenKind;

/// How many `.name`, `!name` and `(...)` one expression may chain.
pub(super) const MAX_CHAIN: usize = 64;

impl Parser<'_> {
    pub(super) fn expression(&mut self) -> Parsed<Expr> {
        self.enter()?;
        let expr = self.level(0);
        self.leave();
        expr
    }

    /// The binary operator at the cursor and how tightly it binds.
    fn operator(&self) -> Option<(BinaryOp, usize)> {
        use BinaryOp::*;
        Some(match self.peek().kind {
            TokenKind::Punct(punct) => match punct {
                "=" => (Equal, 6),
                "<>" | "><" => (NotEqual, 6),
                "<" => (Less, 6),
                ">" => (Greater, 6),
                "<=" | "=<" => (LessOrEqual, 6),
                ">=" | "=>" => (GreaterOrEqual, 6),
                "&" => (Concatenate, 7),
                "+" => (Add, 8),
                "-" => (Subtract, 8),
                "\\" => (IntegerDivide, 10),
                "*" => (Multiply, 11),
                "/" => (Divide, 11),
                _ => return None,
            },
            _ => match self.word()?.as_str() {
                "imp" => (Imp, 0),
                "eqv" => (Eqv, 1),
                "xor" => (Xor, 2),
                "or" => (Or, 3),
                "and" => (And, 4),
                "like" => (Like, 6),
                "is" => (Is, 6),
                "mod" => (Modulo, 9),
                _ => return None,
            },
        })
    }

    /// The operators that bind at least as tightly as `least`. Operators of
    /// one level are gathered into one node, so a long chain is not deep.
    fn level(&mut self, least: usize) -> Parsed<Expr> {
        /// `Not` stands between `And` and the comparisons.
        const NOT_LEVEL: usize = 5;
        let mut first = if least <= NOT_LEVEL && self.take_word("not") {
            self.enter()?;
            let inner = self.level(NOT_LEVEL);
            self.leave();
            Expr::Unary(UnaryOp::Not, Box::new(inner?))
        } else {
            self.negation()?
        };
        while let Some((_, level)) = self.operator().filter(|&(_, level)| level >= least) {
            let mut rest = Vec::new();
            while let Some((op, _)) = self.operator().filter(|&(_, l)| l == level) {
                self.advance();
                rest.push((op, self.level(level + 1)?));
            }
            first = Expr::Binary(Box::new(first), rest);
        }
        Ok(first)
    }

    fn negation(&mut self) -> Parsed<Expr> {
        if self.take_punct("-") {
            self.enter()?;
            let inner = self.negation();
            self.leave();
            return Ok(Expr::Unary(UnaryOp::Negate, Box::new(inner?)));
        }
        if self.take_punct("+") {
            self.enter()?;
            let inner = self.negation();
            self.leave();
            return inner;
        }
        let first = self.postfix()?;
        let mut rest = Vec::new();
        while self.take_punct("^") {
            // The exponent may carry its own sign.
            let negated = self.take_punct("-");
            let mut operand = self.postfix()?;
            if negated {
                operand = Expr::Unary(UnaryOp::Negate, Box::new(operand));
            }
            rest.push((BinaryOp::Power, operand));
        }
        Ok(if rest.is_empty() {
            first
        } else {
            Expr::Binary(Box::new(first), rest)
        })
    }

    fn postfix(&mut self) -> Parsed<Expr> {
        let primary = self.primary()?;
        self.suffixes(primary, false)
    }

    /// What may follow a primary expression. In the first part of a statement
    /// a bracket after a space begins the first argument instead.
    pub(super) fn suffixes(&mut self, mut expr: Expr, statement: bool) -> Parsed<Expr> {
        let mut links = 0;
        loop {
            links += 1;
            if links > MAX_CHAIN {
                return self.fail("an expression chains too many members");
            }
            if self.is_punct(".") {
                self.advance();
                expr = Expr::Member(Box::new(expr), self.name()?);
            } else if self.is_punct("!") {
                self.advance();
                expr = Expr::Bang(Box::new(expr), self.name()?);
            } else if self.is_punct("(") && !(statement && self.peek().spaced) {
                self.advance();
                let arguments = self.arguments_until(")")?;
                self.expect_punct(")")?;
                expr = Expr::Apply(Box::new(expr), arguments);
            } else {
                return Ok(expr);
            }
        }
    }

    fn argument(&mut self) -> Parsed<Argument> {
        if self.take_word("byval") {
            return Ok(Argument::ByVal(self.expression()?));
        }
        if matches!(self.peek().kind, TokenKind::Name(_)) && self.is_punct_at(1, ":=") {
            let name = self.name()?;
            self.advance();
            return Ok(Argument::Named(name, self.expression()?));
        }
        Ok(Argument::Value(self.expression()?))
    }

    /// Arguments up to `closing`, or to the end of the statement when
    /// `closing` is empty.
    pub(super) fn arguments_until(&mut self, closing: &str) -> Parsed<Vec<Argument>> {
        let done = |p: &Self| {
            if closing.is_empty() {
                p.at_statement_end()
            } else {
                p.is_punct(closing)
            }
        };
        let mut arguments = Vec::new();
        if done(self) {
            return Ok(arguments);
        }
        loop {
            if done(self) || self.is_punct(",") {
                arguments.push(Argument::Missing);
            } else {
                arguments.push(self.argument()?);
            }
            if !self.take_punct(",") {
                return Ok(arguments);
            }
        }
    }

    /// The name after a leading `.` or `!` and the `With` it belongs to.
    fn with_member(&mut self, bang: bool) -> Parsed<Expr> {
        let Some(&number) = self.withs.last() else {
            return self.fail("a leading '.' or '!' needs a 'With' around it");
        };
        self.advance();
        let object = Box::new(Expr::With(number));
        let name = self.name()?;
        Ok(if bang {
            Expr::Bang(object, name)
        } else {
            Expr::Member(object, name)
        })
    }

    pub(super) fn primary(&mut self) -> Parsed<Expr> {
        match &self.peek().kind {
            TokenKind::Literal(literal) => {
                let literal = literal.clone();
                self.advance();
                Ok(Expr::Literal(literal))
            }
            TokenKind::Punct("(") => {
                self.advance();
                let inner = self.expression()?;
                self.expect_punct(")")?;
                Ok(Expr::Paren(Box::new(inner)))
            }
            TokenKind::Punct(".") => self.with_member(false),
            TokenKind::Punct("!") => self.with_member(true),
            // A file number, as in `Input(1, #2)`.
            TokenKind::Punct("#") => {
                self.advance();
                self.enter()?;
                let number = self.primary();
                self.leave();
                number
            }
            TokenKind::Bracketed(_) => Ok(Expr::Name(self.name()?)),
            TokenKind::Name(name) => {
                let literal = match name.to_ascii_lowercase().as_str() {
                    "true" => Some(Literal::Boolean(true)),
                    "false" => Some(Literal::Boolean(false)),
                    "nothing" => Some(Literal::Nothing),
                    "null" => Some(Literal::Null),
                    "empty" => Some(Literal::Empty),
                    "me" => {
                        self.advance();
                        return Ok(Expr::Me);
                    }
                    "new" => {
                        self.advance();
                        return Ok(Expr::New(self.type_name()?));
                    }
                    "addressof" => {
                        self.advance();
                        return Ok(Expr::AddressOf(self.name()?));
                    }
                    "typeof" => {
                        self.advance();
                        self.enter()?;
                        let object = self.postfix();
                        self.leave();
                        let object = object?;
                        self.expect_word("is")?;
                        return Ok(Expr::TypeOf(Box::new(object), self.type_name()?));
                    }
                    word if super::statement::is_reserved(word) => {
                        return self.unexpected("a value");
                    }
                    _ => None,
                };
                match literal {
                    Some(literal) => {
                        self.advance();
                        Ok(Expr::Literal(literal))
                    }
                    None => Ok(Expr::Name(self.name()?)),
                }
            }
            _ => self.unexpected("a value"),
        }
    }
}
