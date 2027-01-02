// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Statements (MS-VBAL section 5.4).

use super::expression::MAX_CHAIN;
use super::{Parsed, Parser};
use crate::ast::*;
use crate::lex::TokenKind;

/// Words that cannot name a variable or a procedure (MS-VBAL section 3.3.5.2),
/// as far as telling statements apart needs them.
const RESERVED: [&str; 58] = [
    "and",
    "as",
    "byref",
    "byval",
    "call",
    "case",
    "const",
    "declare",
    "dim",
    "do",
    "each",
    "else",
    "elseif",
    "end",
    "enum",
    "eqv",
    "erase",
    "exit",
    "for",
    "friend",
    "function",
    "global",
    "gosub",
    "goto",
    "if",
    "imp",
    "implements",
    "in",
    "is",
    "let",
    "like",
    "loop",
    "lset",
    "mod",
    "next",
    "not",
    "on",
    "option",
    "optional",
    "or",
    "paramarray",
    "preserve",
    "private",
    "public",
    "raiseevent",
    "redim",
    "resume",
    "return",
    "rset",
    "select",
    "set",
    "static",
    "stop",
    "sub",
    "then",
    "to",
    "wend",
    "while",
];

pub(super) fn is_reserved(word: &str) -> bool {
    RESERVED.contains(&word) || matches!(word, "until" | "with" | "xor" | "type" | "step")
}

impl Parser<'_> {
    /// Whether the cursor is at a word that closes or divides a block.
    fn at_block_end(&self) -> bool {
        match self.word().as_deref() {
            Some("else" | "elseif" | "case" | "next" | "loop" | "wend") => true,
            Some("end") => ["if", "sub", "function", "property", "with", "select"]
                .iter()
                .any(|w| self.is_word_at(1, w)),
            _ => false,
        }
    }

    fn at_line_start(&self) -> bool {
        self.at
            .checked_sub(1)
            .is_none_or(|at| self.tokens[at].kind == TokenKind::Newline)
    }

    /// A label or a line number at the start of a line.
    fn label(&mut self) -> Option<Statement> {
        if !self.at_line_start() {
            return None;
        }
        let line = self.line();
        let label = match &self.peek().kind {
            TokenKind::Literal(Literal::Integer(n)) => n.to_string(),
            TokenKind::Literal(Literal::Long(n)) => n.to_string(),
            TokenKind::Name(n) if self.is_punct_at(1, ":") => {
                let key = n.to_lowercase();
                if is_reserved(&key) {
                    return None;
                }
                key
            }
            _ => return None,
        };
        self.advance();
        self.take_punct(":");
        Some(Statement {
            line,
            kind: StatementKind::Label(label),
        })
    }

    pub(super) fn block(&mut self) -> Parsed<Vec<Statement>> {
        self.enter()?;
        let mut statements = Vec::new();
        loop {
            // A `Next` naming this loop too has been read already.
            if self.pending_next > 0 {
                break;
            }
            self.skip_separators();
            if self.at_block_end() || matches!(self.peek().kind, TokenKind::End) {
                break;
            }
            if let Some(label) = self.label() {
                statements.push(label);
                continue;
            }
            if let Some(statement) = self.statement()? {
                statements.push(statement);
                self.end_statement()?;
            }
        }
        self.leave();
        Ok(statements)
    }

    /// The statements of one part of a one-line `If`. Each `If` among them
    /// is a level deeper, as a block `If` would be.
    fn line_statements(&mut self) -> Parsed<Vec<Statement>> {
        self.enter()?;
        let statements = self.line_part();
        self.leave();
        statements
    }

    fn line_part(&mut self) -> Parsed<Vec<Statement>> {
        let mut statements = Vec::new();
        loop {
            while self.take_punct(":") {}
            if self.at_line_end() || self.is_word("else") {
                return Ok(statements);
            }
            let line = self.line();
            // A bare line number jumps there.
            if let TokenKind::Literal(Literal::Integer(n)) = self.peek().kind {
                self.advance();
                statements.push(Statement {
                    line,
                    kind: StatementKind::GoTo(n.to_string()),
                });
            } else if let Some(statement) = self.statement()? {
                statements.push(statement);
            }
            if !self.is_punct(":") {
                return Ok(statements);
            }
        }
    }

    fn label_reference(&mut self) -> Parsed<String> {
        match &self.peek().kind {
            TokenKind::Literal(Literal::Integer(n)) => {
                let n = n.to_string();
                self.advance();
                Ok(n)
            }
            TokenKind::Literal(Literal::Long(n)) => {
                let n = n.to_string();
                self.advance();
                Ok(n)
            }
            _ => Ok(self.name()?.key),
        }
    }

    fn if_statement(&mut self) -> Parsed<StatementKind> {
        let line = self.line();
        self.advance();
        let condition = self.expression()?;
        if !self.is_word("goto") {
            self.expect_word("then")?;
        }
        if !self.at_line_end() {
            let outer = std::mem::replace(&mut self.one_line, true);
            let body = if self.take_word("goto") {
                let label = self.label_reference()?;
                vec![Statement {
                    line,
                    kind: StatementKind::GoTo(label),
                }]
            } else {
                self.line_statements()?
            };
            let otherwise = if self.take_word("else") {
                self.line_statements()?
            } else {
                Vec::new()
            };
            self.one_line = outer;
            return Ok(StatementKind::If {
                branches: vec![Branch {
                    condition,
                    body,
                    line,
                }],
                otherwise,
            });
        }
        let mut branches = vec![Branch {
            condition,
            body: self.block()?,
            line,
        }];
        let mut otherwise = Vec::new();
        loop {
            let line = self.line();
            if self.take_word("elseif") {
                let condition = self.expression()?;
                self.expect_word("then")?;
                let body = self.block()?;
                branches.push(Branch {
                    condition,
                    body,
                    line,
                });
            } else if self.take_word("else") {
                otherwise = self.block()?;
                break;
            } else {
                break;
            }
        }
        if !(self.is_word("end") && self.is_word_at(1, "if")) {
            return self.unexpected("'End If'");
        }
        self.advance();
        self.advance();
        Ok(StatementKind::If {
            branches,
            otherwise,
        })
    }

    fn case_clause(&mut self) -> Parsed<CaseClause> {
        let is = self.take_word("is");
        let comparison = match self.peek().kind {
            TokenKind::Punct("=") => Some(BinaryOp::Equal),
            TokenKind::Punct("<>" | "><") => Some(BinaryOp::NotEqual),
            TokenKind::Punct("<") => Some(BinaryOp::Less),
            TokenKind::Punct(">") => Some(BinaryOp::Greater),
            TokenKind::Punct("<=" | "=<") => Some(BinaryOp::LessOrEqual),
            TokenKind::Punct(">=" | "=>") => Some(BinaryOp::GreaterOrEqual),
            _ => None,
        };
        if let Some(op) = comparison {
            self.advance();
            return Ok(CaseClause::Is(op, self.expression()?));
        }
        if is {
            return self.unexpected("a comparison");
        }
        let first = self.expression()?;
        Ok(if self.take_word("to") {
            CaseClause::Range(first, self.expression()?)
        } else {
            CaseClause::Value(first)
        })
    }

    fn select_statement(&mut self) -> Parsed<StatementKind> {
        self.advance();
        self.expect_word("case")?;
        let number = self.next_block();
        let subject = self.expression()?;
        let mut cases = Vec::new();
        let mut otherwise = Vec::new();
        let mut closed_by_else = false;
        self.skip_separators();
        while self.is_word("case") {
            let line = self.line();
            self.advance();
            if closed_by_else {
                return self.fail("no 'Case' may follow 'Case Else'");
            }
            if self.take_word("else") {
                closed_by_else = true;
                otherwise = self.block()?;
                continue;
            }
            let mut clauses = vec![self.case_clause()?];
            while self.take_punct(",") {
                clauses.push(self.case_clause()?);
            }
            let body = self.block()?;
            cases.push(Case {
                clauses,
                body,
                line,
            });
        }
        if !(self.is_word("end") && self.is_word_at(1, "select")) {
            return self.unexpected("'Case' or 'End Select'");
        }
        self.advance();
        self.advance();
        Ok(StatementKind::Select {
            number,
            subject,
            cases,
            otherwise,
        })
    }

    fn next_block(&mut self) -> usize {
        self.blocks += 1;
        self.blocks - 1
    }

    /// The `Next` that closes a loop, which may name several loops.
    fn next(&mut self) -> Parsed<u32> {
        let line = self.line();
        if self.pending_next > 0 {
            self.pending_next -= 1;
            return Ok(line);
        }
        self.expect_word("next")?;
        if !self.at_statement_end() {
            self.postfix_name()?;
            while self.take_punct(",") {
                self.postfix_name()?;
                self.pending_next += 1;
            }
        }
        Ok(line)
    }

    /// The control variable of a `For`, without its `=`.
    fn postfix_name(&mut self) -> Parsed<Expr> {
        let primary = self.primary()?;
        self.suffixes(primary, false)
    }

    fn for_statement(&mut self) -> Parsed<StatementKind> {
        self.advance();
        let number = self.next_block();
        if self.take_word("each") {
            let variable = self.postfix_name()?;
            self.expect_word("in")?;
            let collection = self.expression()?;
            self.end_statement()?;
            let body = self.block()?;
            let next_line = self.next()?;
            return Ok(StatementKind::ForEach {
                number,
                variable,
                collection,
                body,
                next_line,
            });
        }
        let variable = self.postfix_name()?;
        self.expect_punct("=")?;
        let from = self.expression()?;
        self.expect_word("to")?;
        let to = self.expression()?;
        let step = if self.take_word("step") {
            Some(self.expression()?)
        } else {
            None
        };
        self.end_statement()?;
        let body = self.block()?;
        let next_line = self.next()?;
        Ok(StatementKind::For {
            number,
            variable,
            from,
            to,
            step,
            body,
            next_line,
        })
    }

    fn loop_test(&mut self) -> Parsed<Option<LoopTest>> {
        let until = self.is_word("until");
        if !until && !self.is_word("while") {
            return Ok(None);
        }
        let line = self.line();
        self.advance();
        Ok(Some(LoopTest {
            until,
            condition: self.expression()?,
            line,
        }))
    }

    fn do_statement(&mut self) -> Parsed<StatementKind> {
        self.advance();
        let before = self.loop_test()?;
        self.end_statement()?;
        let body = self.block()?;
        self.expect_word("loop")?;
        let after = self.loop_test()?;
        Ok(StatementKind::Do {
            before,
            after,
            body,
            wend: false,
        })
    }

    fn while_statement(&mut self) -> Parsed<StatementKind> {
        let line = self.line();
        self.advance();
        let condition = self.expression()?;
        self.end_statement()?;
        let body = self.block()?;
        self.expect_word("wend")?;
        Ok(StatementKind::Do {
            before: Some(LoopTest {
                until: false,
                condition,
                line,
            }),
            after: None,
            body,
            wend: true,
        })
    }

    fn with_statement(&mut self) -> Parsed<StatementKind> {
        self.advance();
        let object = self.expression()?;
        self.end_statement()?;
        let number = self.next_block();
        self.withs.push(number);
        let body = self.block()?;
        self.withs.pop();
        if !(self.is_word("end") && self.is_word_at(1, "with")) {
            return self.unexpected("'End With'");
        }
        self.advance();
        self.advance();
        Ok(StatementKind::With {
            number,
            object,
            body,
        })
    }

    fn on_statement(&mut self) -> Parsed<StatementKind> {
        self.advance();
        self.take_word("local");
        if self.take_word("error") {
            if self.take_word("resume") {
                self.expect_word("next")?;
                return Ok(StatementKind::OnError(OnError::ResumeNext));
            }
            self.expect_word("goto")?;
            if self.take_punct("-") {
                self.label_reference()?;
                return Ok(StatementKind::OnError(OnError::Clear));
            }
            let label = self.label_reference()?;
            return Ok(StatementKind::OnError(if label == "0" {
                OnError::Off
            } else {
                OnError::GoTo(label)
            }));
        }
        let selector = self.expression()?;
        let gosub = self.take_word("gosub");
        if !gosub {
            self.expect_word("goto")?;
        }
        let mut labels = vec![self.label_reference()?];
        while self.take_punct(",") {
            labels.push(self.label_reference()?);
        }
        Ok(StatementKind::OnBranch {
            selector,
            labels,
            gosub,
        })
    }

    fn redim_statement(&mut self) -> Parsed<StatementKind> {
        self.advance();
        let preserve = self.take_word("preserve");
        let mut targets = Vec::new();
        loop {
            let mut target = self.primary()?;
            let mut links = 0;
            while self.take_punct(".") {
                links += 1;
                if links > MAX_CHAIN {
                    return self.fail("an expression chains too many members");
                }
                target = Expr::Member(Box::new(target), self.name()?);
            }
            self.expect_punct("(")?;
            let dimensions = self.dimensions()?;
            if dimensions.is_empty() {
                return self.fail("'ReDim' needs the bounds of the array");
            }
            let ty = self.optional_type()?;
            targets.push((target, dimensions, ty));
            if !self.take_punct(",") {
                return Ok(StatementKind::ReDim { preserve, targets });
            }
        }
    }

    fn mid_statement(&mut self) -> Parsed<StatementKind> {
        self.advance();
        self.expect_punct("(")?;
        let target = self.expression()?;
        self.expect_punct(",")?;
        let start = self.expression()?;
        let length = if self.take_punct(",") {
            Some(self.expression()?)
        } else {
            None
        };
        self.expect_punct(")")?;
        self.expect_punct("=")?;
        let value = self.expression()?;
        Ok(StatementKind::Mid {
            target,
            start,
            length,
            value,
        })
    }

    fn debug_statement(&mut self) -> Parsed<StatementKind> {
        self.advance();
        self.advance();
        if self.take_word("assert") {
            return Ok(StatementKind::DebugAssert(self.expression()?));
        }
        self.expect_word("print")?;
        let mut items = Vec::new();
        while !self.at_statement_end() {
            items.push(if self.take_punct(";") {
                PrintItem::Join
            } else if self.take_punct(",") {
                PrintItem::Zone
            } else {
                PrintItem::Value(self.expression()?)
            });
        }
        Ok(StatementKind::DebugPrint(items))
    }

    /// Whether the line from the cursor holds the word `word`.
    fn line_holds(&self, word: &str) -> bool {
        (1..)
            .take_while(|&i| !matches!(self.peek_at(i).kind, TokenKind::Newline | TokenKind::End))
            .any(|i| self.is_word_at(i, word))
    }

    /// The name of the file statement at the cursor, if one is there.
    fn file_statement(&self, word: &str) -> Option<&'static str> {
        let number = self.is_punct_at(1, "#");
        let ends = matches!(self.peek_at(1).kind, TokenKind::Newline | TokenKind::End)
            || self.is_punct_at(1, ":");
        let own = !self.is_punct_at(1, "=") && !self.is_punct_at(1, ".");
        let spaced = self.peek_at(1).spaced;
        match word {
            "open" if own && self.line_holds("for") || own && self.line_holds("as") => Some("Open"),
            "close" if number || ends => Some("Close"),
            "print" if number => Some("Print #"),
            "write" if number => Some("Write #"),
            "input" if number => Some("Input #"),
            "line" if self.is_word_at(1, "input") => Some("Line Input #"),
            "get" if own && spaced => Some("Get"),
            "put" if own && spaced => Some("Put"),
            "seek" if number => Some("Seek"),
            "lock" if number => Some("Lock"),
            "unlock" if number => Some("Unlock"),
            "width" if number => Some("Width #"),
            "name" if own && spaced && self.line_holds("as") => Some("Name"),
            _ => None,
        }
    }

    fn exit_statement(&mut self) -> Parsed<StatementKind> {
        self.advance();
        let kind = match self.word().as_deref() {
            Some("do") => ExitKind::Do,
            Some("for") => ExitKind::For,
            Some("sub" | "function" | "property") => ExitKind::Procedure,
            _ => return self.unexpected("'Do', 'For', 'Sub', 'Function' or 'Property'"),
        };
        self.advance();
        Ok(StatementKind::Exit(kind))
    }

    /// A statement that begins with a name or a dot: an assignment or a call.
    fn assignment_or_call(&mut self) -> Parsed<StatementKind> {
        let head = self.primary()?;
        let target = self.suffixes(head, true)?;
        if matches!(
            target,
            Expr::Literal(_) | Expr::Paren(_) | Expr::New(_) | Expr::TypeOf(..)
        ) {
            return self.fail("this is not a statement");
        }
        if self.take_punct("=") {
            let value = self.expression()?;
            return Ok(StatementKind::Assign {
                kind: AssignKind::Let,
                target,
                value,
            });
        }
        let arguments = self.arguments_until("")?;
        match target {
            Expr::Apply(inner, inside) if arguments.is_empty() => Ok(StatementKind::Call {
                target: *inner,
                arguments: inside,
            }),
            Expr::Apply(..) => self.fail("expected '=' or the end of the statement"),
            target => Ok(StatementKind::Call { target, arguments }),
        }
    }

    fn keyword_statement(&mut self, word: &str) -> Parsed<Option<StatementKind>> {
        let assigned = self.is_punct_at(1, "=") || self.is_punct_at(1, ".");
        Ok(Some(match word {
            "if" => self.if_statement()?,
            "select" => self.select_statement()?,
            "for" => self.for_statement()?,
            "do" => self.do_statement()?,
            "while" => self.while_statement()?,
            "with" => self.with_statement()?,
            "on" => self.on_statement()?,
            "redim" => self.redim_statement()?,
            "exit" => self.exit_statement()?,
            "goto" | "gosub" => {
                self.advance();
                let label = self.label_reference()?;
                if word == "goto" {
                    StatementKind::GoTo(label)
                } else {
                    StatementKind::GoSub(label)
                }
            }
            "return" => {
                self.advance();
                StatementKind::Return
            }
            "resume" => {
                self.advance();
                let resume = if self.take_word("next") {
                    Resume::Next
                } else if self.at_statement_end() {
                    Resume::Retry
                } else {
                    match self.label_reference()? {
                        label if label == "0" => Resume::Retry,
                        label => Resume::At(label),
                    }
                };
                StatementKind::Resume(resume)
            }
            "end" => {
                self.advance();
                StatementKind::End
            }
            "stop" => {
                self.advance();
                StatementKind::Stop
            }
            "error" if !assigned => {
                self.advance();
                StatementKind::Raise(self.expression()?)
            }
            "raiseevent" => {
                self.advance();
                let name = self.name()?;
                let arguments = if self.take_punct("(") {
                    let arguments = self.arguments_until(")")?;
                    self.expect_punct(")")?;
                    arguments
                } else {
                    Vec::new()
                };
                StatementKind::RaiseEvent(name, arguments)
            }
            "dim" | "static" => {
                self.advance();
                let mut variables = self.variables()?;
                if word == "static" {
                    for variable in &mut variables {
                        variable.name.key.insert(0, STATIC_MARK);
                    }
                }
                StatementKind::Declare(variables)
            }
            "const" => {
                self.advance();
                StatementKind::Constants(self.constants(false)?)
            }
            "erase" => {
                self.advance();
                let mut targets = vec![self.postfix_name()?];
                while self.take_punct(",") {
                    targets.push(self.postfix_name()?);
                }
                StatementKind::Erase(targets)
            }
            "call" => {
                self.advance();
                match self.postfix_name()? {
                    Expr::Apply(target, arguments) => StatementKind::Call {
                        target: *target,
                        arguments,
                    },
                    target => StatementKind::Call {
                        target,
                        arguments: Vec::new(),
                    },
                }
            }
            "set" | "let" | "lset" | "rset" => {
                self.advance();
                let kind = match word {
                    "set" => AssignKind::Set,
                    "let" => AssignKind::Let,
                    "lset" => AssignKind::LSet,
                    _ => AssignKind::RSet,
                };
                let target = self.postfix_name()?;
                self.expect_punct("=")?;
                let value = self.expression()?;
                StatementKind::Assign {
                    kind,
                    target,
                    value,
                }
            }
            "mid" | "midb" if self.is_punct_at(1, "(") => self.mid_statement()?,
            "debug" if self.is_punct_at(1, ".") => self.debug_statement()?,
            _ => return Ok(None),
        }))
    }

    /// One statement; `None` for a line that only names an attribute.
    fn statement(&mut self) -> Parsed<Option<Statement>> {
        let line = self.line();
        let word = self.word().unwrap_or_default();
        if word == "attribute" {
            self.skip_line();
            return Ok(None);
        }
        let kind = if let Some(kind) = self.keyword_statement(&word)? {
            kind
        } else if let Some(name) = self.file_statement(&word) {
            self.skip_line();
            StatementKind::Refused(name)
        } else if is_reserved(&word) && word != "with" {
            return self.unexpected("a statement");
        } else {
            self.assignment_or_call()?
        };
        Ok(Some(Statement { line, kind }))
    }
}

/// Put before the key of a `Static` variable, which no name can start with.
pub(crate) const STATIC_MARK: char = '\u{1}';
