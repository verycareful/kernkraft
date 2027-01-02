// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Parsing a module (MS-VBAL sections 4 and 5). Anything that is not the
//! language is a [`VbaError::Syntax`] with its line.

mod conditional;
mod expression;
mod statement;

pub(crate) use statement::STATIC_MARK;

use crate::ast::*;
use crate::error::VbaError;
use crate::lex::{self, Token, TokenKind};

/// How deeply brackets and blocks may nest. It keeps the parser, and whatever
/// walks its tree, inside the thread's stack; VBA itself stops far earlier at
/// its line and continuation limits for brackets.
const MAX_NESTING: usize = 64;

struct Parser<'a> {
    module: &'a str,
    tokens: Vec<Token>,
    at: usize,
    depth: usize,
    /// The numbers of the `With` blocks around the statement being read.
    withs: Vec<usize>,
    /// The next number for a `For`, `Select` or `With` in this procedure.
    blocks: usize,
    /// Loops still to be closed by a `Next` that named several.
    pending_next: usize,
    /// Inside the parts of a one-line `If`, where `Else` ends a statement.
    one_line: bool,
}

type Parsed<T> = Result<T, VbaError>;

impl Parser<'_> {
    fn peek(&self) -> &Token {
        self.peek_at(0)
    }

    fn peek_at(&self, ahead: usize) -> &Token {
        // The last token is `End`, which nothing passes.
        &self.tokens[(self.at + ahead).min(self.tokens.len() - 1)]
    }

    fn line(&self) -> u32 {
        self.peek().line
    }

    fn advance(&mut self) -> Token {
        let token = self.peek().clone();
        if self.at + 1 < self.tokens.len() {
            self.at += 1;
        }
        token
    }

    fn fail<T>(&self, why: impl Into<String>) -> Parsed<T> {
        Err(VbaError::Syntax {
            module: self.module.to_owned(),
            line: self.line(),
            why: why.into(),
        })
    }

    fn unexpected<T>(&self, wanted: &str) -> Parsed<T> {
        let found = match &self.peek().kind {
            TokenKind::Name(n) | TokenKind::Bracketed(n) => format!("'{n}'"),
            TokenKind::Literal(_) => "a value".to_owned(),
            TokenKind::Punct(p) => format!("'{p}'"),
            TokenKind::Newline => "the end of the line".to_owned(),
            TokenKind::End => "the end of the module".to_owned(),
        };
        self.fail(format!("expected {wanted}, found {found}"))
    }

    fn is_word_at(&self, ahead: usize, word: &str) -> bool {
        matches!(&self.peek_at(ahead).kind, TokenKind::Name(n) if n.eq_ignore_ascii_case(word))
    }

    fn is_word(&self, word: &str) -> bool {
        self.is_word_at(0, word)
    }

    fn take_word(&mut self, word: &str) -> bool {
        let found = self.is_word(word);
        if found {
            self.advance();
        }
        found
    }

    fn expect_word(&mut self, word: &str) -> Parsed<()> {
        if self.take_word(word) {
            Ok(())
        } else {
            self.unexpected(&format!("'{word}'"))
        }
    }

    /// The next name, lowercased, if the next token is one.
    fn word(&self) -> Option<String> {
        match &self.peek().kind {
            TokenKind::Name(n) => Some(n.to_lowercase()),
            _ => None,
        }
    }

    fn is_punct_at(&self, ahead: usize, punct: &str) -> bool {
        matches!(self.peek_at(ahead).kind, TokenKind::Punct(p) if p == punct)
    }

    fn is_punct(&self, punct: &str) -> bool {
        self.is_punct_at(0, punct)
    }

    fn take_punct(&mut self, punct: &str) -> bool {
        let found = self.is_punct(punct);
        if found {
            self.advance();
        }
        found
    }

    fn expect_punct(&mut self, punct: &str) -> Parsed<()> {
        if self.take_punct(punct) {
            Ok(())
        } else {
            self.unexpected(&format!("'{punct}'"))
        }
    }

    /// A name, which may be a reserved word after a dot.
    fn name(&mut self) -> Parsed<Name> {
        let suffix = self.peek().suffix;
        match &self.peek().kind {
            TokenKind::Name(n) | TokenKind::Bracketed(n) => {
                let name = Name::new(n, suffix);
                self.advance();
                Ok(name)
            }
            _ => self.unexpected("a name"),
        }
    }

    fn at_line_end(&self) -> bool {
        matches!(self.peek().kind, TokenKind::Newline | TokenKind::End)
    }

    fn at_statement_end(&self) -> bool {
        self.at_line_end() || self.is_punct(":") || (self.one_line && self.is_word("else"))
    }

    fn end_statement(&mut self) -> Parsed<()> {
        if !self.at_statement_end() {
            return self.unexpected("the end of the statement");
        }
        Ok(())
    }

    fn skip_separators(&mut self) {
        while matches!(self.peek().kind, TokenKind::Newline) || self.is_punct(":") {
            self.advance();
        }
    }

    fn skip_line(&mut self) {
        while !self.at_line_end() {
            self.advance();
        }
    }

    fn enter(&mut self) -> Parsed<()> {
        self.depth += 1;
        if self.depth > MAX_NESTING {
            return self.fail("brackets or blocks are nested too deeply");
        }
        Ok(())
    }

    fn leave(&mut self) {
        self.depth -= 1;
    }

    fn type_name(&mut self) -> Parsed<TypeName> {
        let new = self.take_word("new");
        let mut parts = vec![self.name()?.text];
        while self.take_punct(".") {
            parts.push(self.name()?.text);
        }
        let length = if self.take_punct("*") {
            Some(Box::new(self.expression()?))
        } else {
            None
        };
        Ok(TypeName { parts, new, length })
    }

    fn optional_type(&mut self) -> Parsed<Option<TypeName>> {
        if self.take_word("as") {
            Ok(Some(self.type_name()?))
        } else {
            Ok(None)
        }
    }

    /// The bounds inside the brackets of a declaration.
    fn dimensions(&mut self) -> Parsed<Vec<Dimension>> {
        let mut dimensions = Vec::new();
        if self.take_punct(")") {
            return Ok(dimensions);
        }
        loop {
            let first = self.expression()?;
            dimensions.push(if self.take_word("to") {
                Dimension {
                    lower: Some(first),
                    upper: self.expression()?,
                }
            } else {
                Dimension {
                    lower: None,
                    upper: first,
                }
            });
            if !self.take_punct(",") {
                break;
            }
        }
        self.expect_punct(")")?;
        Ok(dimensions)
    }

    fn variable(&mut self) -> Parsed<Variable> {
        let line = self.line();
        // Events are not delivered, so `WithEvents` changes nothing.
        self.take_word("withevents");
        let name = self.name()?;
        let dimensions = if self.take_punct("(") {
            Some(self.dimensions()?)
        } else {
            None
        };
        let ty = self.optional_type()?;
        Ok(Variable {
            name,
            ty,
            dimensions,
            line,
        })
    }

    fn variables(&mut self) -> Parsed<Vec<Variable>> {
        let mut variables = vec![self.variable()?];
        while self.take_punct(",") {
            variables.push(self.variable()?);
        }
        Ok(variables)
    }

    fn constants(&mut self, public: bool) -> Parsed<Vec<Constant>> {
        let mut constants = Vec::new();
        loop {
            let line = self.line();
            let name = self.name()?;
            let ty = self.optional_type()?;
            self.expect_punct("=")?;
            let value = self.expression()?;
            constants.push(Constant {
                name,
                ty,
                value,
                public,
                line,
            });
            if !self.take_punct(",") {
                return Ok(constants);
            }
        }
    }

    fn parameters(&mut self) -> Parsed<Vec<Parameter>> {
        let mut parameters = Vec::new();
        if !self.take_punct("(") || self.take_punct(")") {
            return Ok(parameters);
        }
        loop {
            let optional = self.take_word("optional");
            let by_value = self.take_word("byval");
            if !by_value {
                self.take_word("byref");
            }
            let param_array = self.take_word("paramarray");
            let name = self.name()?;
            let array = self.take_punct("(");
            if array {
                self.expect_punct(")")?;
            }
            let ty = self.optional_type()?;
            let default = if self.take_punct("=") {
                Some(self.expression()?)
            } else {
                None
            };
            parameters.push(Parameter {
                name,
                ty,
                by_value,
                optional,
                default,
                param_array,
                array,
            });
            if !self.take_punct(",") {
                break;
            }
        }
        self.expect_punct(")")?;
        Ok(parameters)
    }

    fn procedure(&mut self, public: bool, statics: bool) -> Parsed<Procedure> {
        let line = self.line();
        let word = self.word().unwrap_or_default();
        self.advance();
        let (kind, closing) = match word.as_str() {
            "sub" => (ProcedureKind::Sub, "sub"),
            "function" => (ProcedureKind::Function, "function"),
            _ => {
                let kind = if self.take_word("get") {
                    ProcedureKind::PropertyGet
                } else if self.take_word("let") {
                    ProcedureKind::PropertyLet
                } else if self.take_word("set") {
                    ProcedureKind::PropertySet
                } else {
                    return self.unexpected("'Get', 'Let' or 'Set'");
                };
                (kind, "property")
            }
        };
        let name = self.name()?;
        let parameters = self.parameters()?;
        let returns = self.optional_type()?;
        let returns_array = self.take_punct("(");
        if returns_array {
            self.expect_punct(")")?;
        }
        self.blocks = 0;
        self.end_statement()?;
        let body = self.block()?;
        if !(self.is_word("end") && self.is_word_at(1, closing)) {
            return self.unexpected(&format!("'End {closing}'"));
        }
        self.advance();
        self.advance();
        Ok(Procedure {
            name,
            kind,
            parameters,
            returns,
            returns_array,
            body,
            public,
            statics,
            line,
        })
    }

    fn record(&mut self, public: bool) -> Parsed<Record> {
        let name = self.name()?;
        let mut fields = Vec::new();
        loop {
            self.skip_separators();
            if self.is_word("end") && self.is_word_at(1, "type") {
                self.advance();
                self.advance();
                return Ok(Record {
                    name,
                    fields,
                    public,
                });
            }
            fields.push(self.variable()?);
            self.end_statement()?;
        }
    }

    fn enumeration(&mut self, public: bool) -> Parsed<Enumeration> {
        let name = self.name()?;
        let mut members = Vec::new();
        loop {
            self.skip_separators();
            if self.is_word("end") && self.is_word_at(1, "enum") {
                self.advance();
                self.advance();
                return Ok(Enumeration {
                    name,
                    members,
                    public,
                });
            }
            let line = self.line();
            let member = self.name()?;
            let value = if self.take_punct("=") {
                Some(self.expression()?)
            } else {
                None
            };
            members.push((member, value, line));
            self.end_statement()?;
        }
    }

    /// `Declare [PtrSafe] Sub|Function name Lib "..." [(...)] [As type]`.
    fn declaration_of_library(&mut self, module: &mut Module) -> Parsed<()> {
        self.take_word("ptrsafe");
        if !self.take_word("sub") && !self.take_word("function") {
            return self.unexpected("'Sub' or 'Function'");
        }
        module.declared.push(self.name()?.key);
        self.skip_line();
        Ok(())
    }

    fn default_type(&mut self, module: &mut Module, ty: &str) -> Parsed<()> {
        loop {
            let first = self.name()?.key;
            let last = if self.take_punct("-") {
                self.name()?.key
            } else {
                first.clone()
            };
            if let (Some(a), Some(b)) = (first.chars().next(), last.chars().next()) {
                module.default_types.push((a, b, ty.to_owned()));
            }
            if !self.take_punct(",") {
                return Ok(());
            }
        }
    }

    fn option(&mut self, module: &mut Module) -> Parsed<()> {
        if self.take_word("explicit") {
            module.explicit = true;
        } else if self.take_word("base") {
            module.base = match self.advance().kind {
                TokenKind::Literal(Literal::Integer(n @ (0 | 1))) => i64::from(n),
                _ => return self.fail("'Option Base' takes 0 or 1"),
            };
        } else if self.take_word("compare") {
            if self.take_word("text") || self.take_word("database") {
                module.compare_text = true;
            } else if !self.take_word("binary") {
                return self.unexpected("'Binary' or 'Text'");
            }
        } else if self.take_word("private") {
            // Hides the module from other projects, of which there are none.
            self.expect_word("module")?;
        } else {
            return self.unexpected("an option");
        }
        Ok(())
    }

    fn module_item(&mut self, module: &mut Module) -> Parsed<()> {
        if self.take_word("attribute") {
            self.skip_line();
            return Ok(());
        }
        if self.take_word("option") {
            self.option(module)?;
            return self.end_statement();
        }
        if self.take_word("implements") {
            module.implements.push(self.type_name()?.parts.join("."));
            return self.end_statement();
        }
        let default = match self.word().as_deref() {
            Some("defbool") => Some("Boolean"),
            Some("defbyte") => Some("Byte"),
            Some("defint") => Some("Integer"),
            Some("deflng") => Some("Long"),
            Some("deflnglng" | "deflngptr") => Some("LongLong"),
            Some("defcur") => Some("Currency"),
            Some("defsng") => Some("Single"),
            Some("defdbl") => Some("Double"),
            Some("defdate") => Some("Date"),
            Some("defstr") => Some("String"),
            Some("defobj") => Some("Object"),
            Some("defvar" | "defdec") => Some("Variant"),
            _ => None,
        };
        if let Some(ty) = default {
            self.advance();
            self.default_type(module, ty)?;
            return self.end_statement();
        }
        let explicit_scope = match self.word().as_deref() {
            Some("public" | "global" | "friend") => Some(true),
            Some("private") => Some(false),
            _ => None,
        };
        if explicit_scope.is_some() {
            self.advance();
        }
        let statics = self.take_word("static");
        match self.word().as_deref() {
            Some("sub" | "function" | "property") => {
                // Procedures are public unless they say otherwise.
                let procedure = self.procedure(explicit_scope.unwrap_or(true), statics)?;
                module.procedures.push(procedure);
            }
            _ if statics => return self.unexpected("'Sub', 'Function' or 'Property'"),
            Some("declare") => {
                self.advance();
                self.declaration_of_library(module)?;
            }
            Some("type") => {
                self.advance();
                let record = self.record(explicit_scope.unwrap_or(true))?;
                module.records.push(record);
            }
            Some("enum") => {
                self.advance();
                let enumeration = self.enumeration(explicit_scope.unwrap_or(true))?;
                module.enumerations.push(enumeration);
            }
            Some("const") => {
                self.advance();
                let constants = self.constants(explicit_scope.unwrap_or(false))?;
                module.constants.extend(constants);
            }
            Some("event") => {
                // An event is only raised; its parameters need no record.
                self.advance();
                self.name()?;
                self.parameters()?;
            }
            word => {
                if word == Some("dim") {
                    self.advance();
                } else if explicit_scope.is_none() {
                    return self.unexpected("a declaration or a procedure");
                }
                let public = explicit_scope.unwrap_or(false);
                for variable in self.variables()? {
                    module.variables.push(ModuleVariable { variable, public });
                }
            }
        }
        self.end_statement()
    }

    fn module(&mut self) -> Parsed<Module> {
        let mut module = Module::default();
        loop {
            self.skip_separators();
            if matches!(self.peek().kind, TokenKind::End) {
                return Ok(module);
            }
            self.module_item(&mut module)?;
        }
    }
}

pub(crate) fn module(
    name: &str,
    source: &str,
    constants: &[(String, i64)],
) -> Result<Module, VbaError> {
    let syntax = |line, why| VbaError::Syntax {
        module: name.to_owned(),
        line,
        why,
    };
    let tokens = lex::tokens(source).map_err(|e| syntax(e.line, e.why))?;
    let tokens =
        conditional::compile(tokens, constants).map_err(|(line, why)| syntax(line, why))?;
    Parser::new(name, tokens).module()
}

impl<'a> Parser<'a> {
    fn new(module: &'a str, tokens: Vec<Token>) -> Self {
        Self {
            module,
            tokens,
            at: 0,
            depth: 0,
            withs: Vec::new(),
            blocks: 0,
            pending_next: 0,
            one_line: false,
        }
    }
}
