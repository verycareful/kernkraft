// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! A project's modules made ready to run: names resolved to types, and each
//! procedure's statements laid out in a line with jumps, so that `GoTo`,
//! `Resume` and `On Error Resume Next` are positions in it.

use std::collections::HashMap;

use crate::ast::*;
use crate::error::VbaError;
use crate::parse::{self, STATIC_MARK};
use crate::project::{ModuleKind, Project};
use crate::value::Type;

#[derive(Debug)]
pub(crate) struct Program {
    pub modules: Vec<CompiledModule>,
    pub records: Vec<RecordType>,
}

#[derive(Debug)]
pub(crate) struct RecordType {
    pub key: String,
    /// The module that declares it.
    pub module: usize,
    pub fields: Vec<Declared>,
}

/// A variable as declared.
#[derive(Debug, Clone)]
pub(crate) struct Declared {
    pub key: String,
    pub ty: Type,
    /// `Some` for an array, empty when `ReDim` gives the bounds.
    pub dimensions: Option<Vec<Dimension>>,
    /// `As New`: made when first used.
    pub auto_new: bool,
    pub public: bool,
}

#[derive(Debug)]
pub(crate) struct ConstantDef {
    pub ty: Option<Type>,
    pub value: Expr,
    pub public: bool,
}

#[derive(Debug)]
pub(crate) struct CompiledModule {
    pub name: String,
    pub key: String,
    pub is_class: bool,
    /// Whether it is the code of one of the document's objects.
    pub is_document: bool,
    pub explicit: bool,
    pub base: i64,
    pub compare_text: bool,
    pub variables: Vec<Declared>,
    pub constants: HashMap<String, ConstantDef>,
    /// Each enumeration's name, whether it is public, and its members.
    pub enumerations: HashMap<String, (bool, Vec<String>)>,
    pub procedures: Vec<CompiledProcedure>,
    pub declared: Vec<String>,
    pub implements: Vec<String>,
    default_types: Vec<(char, char, Type)>,
}

impl CompiledModule {
    /// The procedure of this name; for a property, the one of this kind.
    pub fn procedure(&self, key: &str, wanted: Wanted) -> Option<usize> {
        self.procedures.iter().position(|p| {
            p.key == key
                && match wanted {
                    Wanted::Call => !matches!(
                        p.kind,
                        ProcedureKind::PropertyLet | ProcedureKind::PropertySet
                    ),
                    Wanted::Let => p.kind == ProcedureKind::PropertyLet,
                    Wanted::Set => p.kind == ProcedureKind::PropertySet,
                }
        })
    }

    pub fn has_property(&self, key: &str) -> bool {
        self.procedure(key, Wanted::Let).is_some() || self.procedure(key, Wanted::Set).is_some()
    }

    /// The type an undeclared name takes (`DefInt` and the like).
    pub fn default_type(&self, key: &str) -> Type {
        let first = key.chars().next().unwrap_or(' ');
        self.default_types
            .iter()
            .find(|(from, to, _)| (*from..=*to).contains(&first))
            .map_or(Type::Variant, |(_, _, ty)| ty.clone())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Wanted {
    /// A `Sub`, a `Function` or a `Property Get`.
    Call,
    Let,
    Set,
}

#[derive(Debug)]
pub(crate) struct CompiledParameter {
    pub key: String,
    pub ty: Type,
    pub by_value: bool,
    pub optional: bool,
    pub default: Option<Expr>,
    pub param_array: bool,
}

#[derive(Debug)]
pub(crate) struct CompiledProcedure {
    pub key: String,
    /// The name as written.
    pub name: String,
    pub kind: ProcedureKind,
    pub parameters: Vec<CompiledParameter>,
    pub returns: Type,
    pub public: bool,
    /// Where the procedure starts.
    pub line: u32,
    pub locals: Vec<Declared>,
    /// Locals that keep their value between calls.
    pub statics: Vec<Declared>,
    pub constants: HashMap<String, ConstantDef>,
    pub ops: Vec<Op>,
    /// Numbered `For`, `Select` and `With` blocks.
    pub blocks: usize,
}

#[derive(Debug)]
pub(crate) enum OpKind {
    Assign {
        kind: AssignKind,
        target: Expr,
        value: Expr,
    },
    Call {
        target: Expr,
        arguments: Vec<Argument>,
    },
    DebugPrint(Vec<PrintItem>),
    DebugAssert(Expr),
    ReDim {
        preserve: bool,
        targets: Vec<(Expr, Vec<Dimension>, Option<Type>)>,
    },
    Erase(Vec<Expr>),
    Mid {
        target: Expr,
        start: Expr,
        length: Option<Expr>,
        value: Expr,
    },
    /// Goes to `otherwise` unless the condition holds.
    Test {
        condition: Expr,
        /// The condition must be false to go on, for `Until`.
        negated: bool,
        otherwise: usize,
    },
    Jump(usize),
    ForStart {
        number: usize,
        variable: Expr,
        from: Expr,
        to: Expr,
        step: Option<Expr>,
        exit: usize,
    },
    ForNext {
        number: usize,
        variable: Expr,
        top: usize,
    },
    EachStart {
        number: usize,
        variable: Expr,
        collection: Expr,
        exit: usize,
    },
    EachNext {
        number: usize,
        variable: Expr,
        top: usize,
    },
    SelectStart {
        number: usize,
        subject: Expr,
    },
    Case {
        number: usize,
        clauses: Vec<CaseClause>,
        otherwise: usize,
    },
    WithStart {
        number: usize,
        object: Expr,
    },
    WithEnd(usize),
    GoSub(usize),
    Return,
    OnBranch {
        selector: Expr,
        targets: Vec<usize>,
        gosub: bool,
    },
    OnErrorGoTo(usize),
    OnErrorResumeNext,
    OnErrorOff,
    OnErrorClear,
    ResumeRetry,
    ResumeNext,
    ResumeAt(usize),
    ExitProcedure,
    End,
    Stop,
    Raise(Expr),
    RaiseEvent(Name, Vec<Argument>),
    Refused(&'static str),
}

#[derive(Debug)]
pub(crate) struct Op {
    pub line: u32,
    /// Ops with the same number belong to one statement.
    pub statement: u32,
    pub kind: OpKind,
}

/// The types declared anywhere, by lowercase name.
struct Names {
    classes: HashMap<String, usize>,
    /// Record types: their module, whether public, and index.
    records: HashMap<String, Vec<(usize, bool, usize)>>,
    enumerations: HashMap<String, Vec<(usize, bool)>>,
}

impl Names {
    fn resolve(&self, parts: &[String], module: usize) -> Type {
        let keys: Vec<String> = parts.iter().map(|p| p.to_lowercase()).collect();
        // `VBA.Collection` or `Module1.Kind` name the same as the last part.
        let key = keys.last().map(String::as_str).unwrap_or_default();
        match key {
            "variant" => Type::Variant,
            "boolean" => Type::Boolean,
            "byte" => Type::Byte,
            "integer" => Type::Integer,
            "long" => Type::Long,
            "longlong" | "longptr" => Type::LongLong,
            "single" => Type::Single,
            "double" => Type::Double,
            "currency" => Type::Currency,
            "date" => Type::Date,
            "string" => Type::String,
            "object" => Type::Object,
            "collection" => Type::Collection,
            _ => {
                let visible = |&&(m, public): &&(usize, bool)| m == module || public;
                if let Some(&class) = self.classes.get(key) {
                    Type::Class(class)
                } else if let Some(found) = self.records.get(key).and_then(|all| {
                    all.iter()
                        .find(|r| r.0 == module)
                        .or_else(|| all.iter().find(|r| r.1))
                }) {
                    Type::Record(found.2)
                } else if self
                    .enumerations
                    .get(key)
                    .is_some_and(|all| all.iter().any(|e| visible(&e)))
                {
                    Type::Long
                } else {
                    Type::Host(parts.join(".").into())
                }
            }
        }
    }
}

fn suffix_type(suffix: Option<char>) -> Option<Type> {
    Some(match suffix? {
        '%' => Type::Integer,
        '&' => Type::Long,
        '^' => Type::LongLong,
        '!' => Type::Single,
        '#' => Type::Double,
        '@' => Type::Currency,
        '$' => Type::String,
        _ => return None,
    })
}

/// The parts of a module needed while compiling its procedures.
struct Compiler<'a> {
    names: &'a Names,
    module: usize,
    module_name: &'a str,
    base: i64,
    default_types: &'a [(char, char, Type)],
}

impl Compiler<'_> {
    fn syntax(&self, line: u32, why: impl Into<String>) -> VbaError {
        VbaError::Syntax {
            module: self.module_name.to_owned(),
            line,
            why: why.into(),
        }
    }

    fn type_of(&self, name: &Name, ty: Option<&TypeName>, line: u32) -> Result<Type, VbaError> {
        match ty {
            Some(written) => {
                let resolved = self.names.resolve(&written.parts, self.module);
                match &written.length {
                    Some(length) => match (&**length, resolved) {
                        (Expr::Literal(Literal::Integer(n)), Type::String) if *n >= 0 => {
                            Ok(Type::Fixed(*n as usize))
                        }
                        _ => Err(self.syntax(line, "'String *' takes a number")),
                    },
                    None => Ok(resolved),
                }
            }
            None => Ok(suffix_type(name.suffix).unwrap_or_else(|| {
                let first = name.key.chars().next().unwrap_or(' ');
                self.default_types
                    .iter()
                    .find(|(from, to, _)| (*from..=*to).contains(&first))
                    .map_or(Type::Variant, |(_, _, ty)| ty.clone())
            })),
        }
    }

    fn declared(&self, variable: &Variable, public: bool) -> Result<Declared, VbaError> {
        let ty = self.type_of(&variable.name, variable.ty.as_ref(), variable.line)?;
        let auto_new = variable.ty.as_ref().is_some_and(|t| t.new);
        if auto_new && !matches!(ty, Type::Class(_) | Type::Collection | Type::Host(_)) {
            return Err(self.syntax(variable.line, "'As New' needs a class"));
        }
        Ok(Declared {
            key: variable.name.key.clone(),
            ty,
            dimensions: variable.dimensions.clone(),
            auto_new,
            public,
        })
    }

    fn constant(&self, constant: &Constant) -> Result<ConstantDef, VbaError> {
        let ty = match (&constant.ty, suffix_type(constant.name.suffix)) {
            (Some(written), _) => Some(self.names.resolve(&written.parts, self.module)),
            (None, suffix) => suffix,
        };
        Ok(ConstantDef {
            ty,
            value: constant.value.clone(),
            public: constant.public,
        })
    }

    fn procedure(&self, procedure: &Procedure) -> Result<CompiledProcedure, VbaError> {
        let mut parameters = Vec::new();
        let count = procedure.parameters.len();
        for (at, p) in procedure.parameters.iter().enumerate() {
            let mut ty = self.type_of(&p.name, p.ty.as_ref(), procedure.line)?;
            if p.param_array && (at + 1 != count || !p.array) {
                return Err(self.syntax(procedure.line, "'ParamArray' must be a last array"));
            }
            if p.array {
                ty = Type::Array(Box::new(ty));
            }
            parameters.push(CompiledParameter {
                key: p.name.key.clone(),
                ty,
                by_value: p.by_value,
                optional: p.optional,
                default: p.default.clone(),
                param_array: p.param_array,
            });
        }
        let mut returns =
            self.type_of(&procedure.name, procedure.returns.as_ref(), procedure.line)?;
        if procedure.returns_array {
            returns = Type::Array(Box::new(returns));
        }
        let mut body = Body {
            compiler: self,
            ops: Vec::new(),
            statement: 0,
            locals: Vec::new(),
            statics: Vec::new(),
            constants: HashMap::new(),
            labels: HashMap::new(),
            jumps: Vec::new(),
            exits: Vec::new(),
            blocks: 0,
            all_static: procedure.statics,
        };
        body.statements(&procedure.body)?;
        body.patch()?;
        let mut taken: std::collections::HashSet<&str> =
            parameters.iter().map(|p| p.key.as_str()).collect();
        for local in body.locals.iter().chain(&body.statics) {
            if !taken.insert(&local.key) {
                return Err(
                    self.syntax(procedure.line, format!("'{}' is declared twice", local.key))
                );
            }
        }
        Ok(CompiledProcedure {
            key: procedure.name.key.clone(),
            name: procedure.name.text.clone(),
            kind: procedure.kind,
            parameters,
            returns,
            public: procedure.public,
            line: procedure.line,
            locals: body.locals,
            statics: body.statics,
            constants: body.constants,
            ops: body.ops,
            blocks: body.blocks,
        })
    }
}

/// Where a jump's target is written once every label is placed.
enum Patch {
    Label(String),
    /// The end of the innermost loop that was open.
    ExitDo,
    ExitFor,
}

struct Body<'a> {
    compiler: &'a Compiler<'a>,
    ops: Vec<Op>,
    statement: u32,
    locals: Vec<Declared>,
    statics: Vec<Declared>,
    constants: HashMap<String, ConstantDef>,
    labels: HashMap<String, usize>,
    /// Ops whose target is a label: the op, which target, the label.
    jumps: Vec<(usize, usize, String, u32)>,
    /// The loops open: whether each is a `For`, and the ops that leave it.
    exits: Vec<(bool, Vec<usize>)>,
    blocks: usize,
    all_static: bool,
}

/// The target of a jump until it is known.
const UNPLACED: usize = usize::MAX;

impl Body<'_> {
    fn emit(&mut self, line: u32, kind: OpKind) -> usize {
        self.ops.push(Op {
            line,
            statement: self.statement,
            kind,
        });
        self.ops.len() - 1
    }

    /// Sets where the op at `at` goes.
    fn aim(&mut self, at: usize, to: usize) {
        match &mut self.ops[at].kind {
            OpKind::Test { otherwise, .. } | OpKind::Case { otherwise, .. } => *otherwise = to,
            OpKind::Jump(target) | OpKind::GoSub(target) => *target = to,
            OpKind::OnErrorGoTo(target) | OpKind::ResumeAt(target) => *target = to,
            OpKind::ForStart { exit, .. } | OpKind::EachStart { exit, .. } => *exit = to,
            _ => {}
        }
    }

    fn jump_to_label(&mut self, line: u32, kind: OpKind, label: &str) {
        let at = self.emit(line, kind);
        self.jumps.push((at, 0, label.to_owned(), line));
    }

    fn patch(&mut self) -> Result<(), VbaError> {
        for (at, which, label, line) in std::mem::take(&mut self.jumps) {
            let Some(&to) = self.labels.get(&label) else {
                return Err(self
                    .compiler
                    .syntax(line, format!("there is no label '{label}'")));
            };
            match &mut self.ops[at].kind {
                OpKind::OnBranch { targets, .. } => targets[which] = to,
                _ => self.aim(at, to),
            }
        }
        Ok(())
    }

    fn exit(&mut self, line: u32, patch: Patch) -> Result<(), VbaError> {
        let wanted_for = matches!(patch, Patch::ExitFor);
        let at = self.emit(line, OpKind::Jump(UNPLACED));
        match patch {
            Patch::Label(label) => self.jumps.push((at, 0, label, line)),
            Patch::ExitDo | Patch::ExitFor => {
                let Some((_, exits)) = self
                    .exits
                    .iter_mut()
                    .rev()
                    .find(|(is_for, _)| *is_for == wanted_for)
                else {
                    return Err(self
                        .compiler
                        .syntax(line, "'Exit' outside the loop it leaves"));
                };
                exits.push(at);
            }
        }
        Ok(())
    }

    fn statements(&mut self, statements: &[Statement]) -> Result<(), VbaError> {
        statements.iter().try_for_each(|s| self.statement(s))
    }

    fn new_statement(&mut self) {
        self.statement += 1;
    }

    fn statement(&mut self, statement: &Statement) -> Result<(), VbaError> {
        self.new_statement();
        let line = statement.line;
        self.blocks = self.blocks.max(match &statement.kind {
            StatementKind::For { number, .. }
            | StatementKind::ForEach { number, .. }
            | StatementKind::Select { number, .. }
            | StatementKind::With { number, .. } => number + 1,
            _ => 0,
        });
        match &statement.kind {
            StatementKind::Label(label) => {
                if self.labels.insert(label.clone(), self.ops.len()).is_some() {
                    return Err(self
                        .compiler
                        .syntax(line, format!("the label '{label}' is used twice")));
                }
            }
            StatementKind::Assign {
                kind,
                target,
                value,
            } => {
                self.emit(
                    line,
                    OpKind::Assign {
                        kind: *kind,
                        target: target.clone(),
                        value: value.clone(),
                    },
                );
            }
            StatementKind::Call { target, arguments } => {
                self.emit(
                    line,
                    OpKind::Call {
                        target: target.clone(),
                        arguments: arguments.clone(),
                    },
                );
            }
            StatementKind::DebugPrint(items) => {
                self.emit(line, OpKind::DebugPrint(items.clone()));
            }
            StatementKind::DebugAssert(condition) => {
                self.emit(line, OpKind::DebugAssert(condition.clone()));
            }
            StatementKind::Declare(variables) => {
                for variable in variables {
                    let mut declared = self.compiler.declared(variable, false)?;
                    let marked = declared.key.starts_with(STATIC_MARK);
                    declared.key = declared.key.trim_start_matches(STATIC_MARK).to_owned();
                    if marked || self.all_static {
                        self.statics.push(declared);
                    } else {
                        self.locals.push(declared);
                    }
                }
            }
            StatementKind::Constants(constants) => {
                for constant in constants {
                    let def = self.compiler.constant(constant)?;
                    if self
                        .constants
                        .insert(constant.name.key.clone(), def)
                        .is_some()
                    {
                        return Err(self.compiler.syntax(
                            constant.line,
                            format!("'{}' is declared twice", constant.name.text),
                        ));
                    }
                }
            }
            StatementKind::ReDim { preserve, targets } => {
                let mut compiled = Vec::new();
                for (target, dimensions, written) in targets {
                    let ty = match (target, written) {
                        (Expr::Name(name), written) => {
                            let ty = self.compiler.type_of(name, written.as_ref(), line)?;
                            // A name not yet declared is declared here.
                            written.is_some().then_some(ty)
                        }
                        (_, Some(written)) => Some(
                            self.compiler
                                .names
                                .resolve(&written.parts, self.compiler.module),
                        ),
                        _ => None,
                    };
                    compiled.push((target.clone(), dimensions.clone(), ty));
                }
                self.emit(
                    line,
                    OpKind::ReDim {
                        preserve: *preserve,
                        targets: compiled,
                    },
                );
            }
            StatementKind::Erase(targets) => {
                self.emit(line, OpKind::Erase(targets.clone()));
            }
            StatementKind::Mid {
                target,
                start,
                length,
                value,
            } => {
                self.emit(
                    line,
                    OpKind::Mid {
                        target: target.clone(),
                        start: start.clone(),
                        length: length.clone(),
                        value: value.clone(),
                    },
                );
            }
            StatementKind::If {
                branches,
                otherwise,
            } => {
                let mut done = Vec::new();
                for branch in branches {
                    self.new_statement();
                    let test = self.emit(
                        branch.line,
                        OpKind::Test {
                            condition: branch.condition.clone(),
                            negated: false,
                            otherwise: UNPLACED,
                        },
                    );
                    self.statements(&branch.body)?;
                    done.push(self.emit(branch.line, OpKind::Jump(UNPLACED)));
                    self.aim(test, self.ops.len());
                }
                self.statements(otherwise)?;
                for at in done {
                    self.aim(at, self.ops.len());
                }
            }
            StatementKind::Select {
                number,
                subject,
                cases,
                otherwise,
            } => {
                self.emit(
                    line,
                    OpKind::SelectStart {
                        number: *number,
                        subject: subject.clone(),
                    },
                );
                let mut done = Vec::new();
                for case in cases {
                    self.new_statement();
                    let test = self.emit(
                        case.line,
                        OpKind::Case {
                            number: *number,
                            clauses: case.clauses.clone(),
                            otherwise: UNPLACED,
                        },
                    );
                    self.statements(&case.body)?;
                    done.push(self.emit(case.line, OpKind::Jump(UNPLACED)));
                    self.aim(test, self.ops.len());
                }
                self.statements(otherwise)?;
                for at in done {
                    self.aim(at, self.ops.len());
                }
            }
            StatementKind::For {
                number,
                variable,
                from,
                to,
                step,
                body,
                next_line,
            } => {
                let start = self.emit(
                    line,
                    OpKind::ForStart {
                        number: *number,
                        variable: variable.clone(),
                        from: from.clone(),
                        to: to.clone(),
                        step: step.clone(),
                        exit: UNPLACED,
                    },
                );
                let top = self.ops.len();
                self.exits.push((true, Vec::new()));
                self.statements(body)?;
                self.new_statement();
                self.emit(
                    *next_line,
                    OpKind::ForNext {
                        number: *number,
                        variable: variable.clone(),
                        top,
                    },
                );
                self.close_loop(Some(start));
            }
            StatementKind::ForEach {
                number,
                variable,
                collection,
                body,
                next_line,
            } => {
                let start = self.emit(
                    line,
                    OpKind::EachStart {
                        number: *number,
                        variable: variable.clone(),
                        collection: collection.clone(),
                        exit: UNPLACED,
                    },
                );
                let top = self.ops.len();
                self.exits.push((true, Vec::new()));
                self.statements(body)?;
                self.new_statement();
                self.emit(
                    *next_line,
                    OpKind::EachNext {
                        number: *number,
                        variable: variable.clone(),
                        top,
                    },
                );
                self.close_loop(Some(start));
            }
            StatementKind::Do {
                before,
                after,
                body,
                wend,
            } => {
                let top = self.ops.len();
                let test = before.as_ref().map(|t| {
                    self.emit(
                        t.line,
                        OpKind::Test {
                            condition: t.condition.clone(),
                            negated: t.until,
                            otherwise: UNPLACED,
                        },
                    )
                });
                if !wend {
                    self.exits.push((false, Vec::new()));
                }
                self.statements(body)?;
                self.new_statement();
                match after {
                    Some(t) => {
                        // Goes on to leave the loop when the test says so.
                        let again = self.emit(
                            t.line,
                            OpKind::Test {
                                condition: t.condition.clone(),
                                negated: t.until,
                                otherwise: UNPLACED,
                            },
                        );
                        self.emit(t.line, OpKind::Jump(top));
                        self.aim(again, self.ops.len());
                    }
                    None => {
                        self.emit(line, OpKind::Jump(top));
                    }
                }
                if let Some(test) = test {
                    self.aim(test, self.ops.len());
                }
                if !wend {
                    self.close_loop(None);
                }
            }
            StatementKind::With {
                number,
                object,
                body,
            } => {
                self.emit(
                    line,
                    OpKind::WithStart {
                        number: *number,
                        object: object.clone(),
                    },
                );
                self.statements(body)?;
                self.new_statement();
                self.emit(line, OpKind::WithEnd(*number));
            }
            StatementKind::GoTo(label) => self.exit(line, Patch::Label(label.clone()))?,
            StatementKind::GoSub(label) => {
                self.jump_to_label(line, OpKind::GoSub(UNPLACED), label);
            }
            StatementKind::Return => {
                self.emit(line, OpKind::Return);
            }
            StatementKind::OnBranch {
                selector,
                labels,
                gosub,
            } => {
                let at = self.emit(
                    line,
                    OpKind::OnBranch {
                        selector: selector.clone(),
                        targets: vec![UNPLACED; labels.len()],
                        gosub: *gosub,
                    },
                );
                for (which, label) in labels.iter().enumerate() {
                    self.jumps.push((at, which, label.clone(), line));
                }
            }
            StatementKind::OnError(on) => match on {
                OnError::GoTo(label) => {
                    self.jump_to_label(line, OpKind::OnErrorGoTo(UNPLACED), label);
                }
                OnError::ResumeNext => {
                    self.emit(line, OpKind::OnErrorResumeNext);
                }
                OnError::Off => {
                    self.emit(line, OpKind::OnErrorOff);
                }
                OnError::Clear => {
                    self.emit(line, OpKind::OnErrorClear);
                }
            },
            StatementKind::Resume(resume) => match resume {
                Resume::Retry => {
                    self.emit(line, OpKind::ResumeRetry);
                }
                Resume::Next => {
                    self.emit(line, OpKind::ResumeNext);
                }
                Resume::At(label) => {
                    self.jump_to_label(line, OpKind::ResumeAt(UNPLACED), label);
                }
            },
            StatementKind::Exit(kind) => match kind {
                ExitKind::Do => self.exit(line, Patch::ExitDo)?,
                ExitKind::For => self.exit(line, Patch::ExitFor)?,
                ExitKind::Procedure => {
                    self.emit(line, OpKind::ExitProcedure);
                }
            },
            StatementKind::End => {
                self.emit(line, OpKind::End);
            }
            StatementKind::Stop => {
                self.emit(line, OpKind::Stop);
            }
            StatementKind::Raise(number) => {
                self.emit(line, OpKind::Raise(number.clone()));
            }
            StatementKind::RaiseEvent(name, arguments) => {
                self.emit(line, OpKind::RaiseEvent(name.clone(), arguments.clone()));
            }
            StatementKind::Refused(name) => {
                self.emit(line, OpKind::Refused(name));
            }
        }
        Ok(())
    }

    /// Aims the loop's `Exit`s, and its start's, past its end.
    fn close_loop(&mut self, start: Option<usize>) {
        let end = self.ops.len();
        if let Some((_, exits)) = self.exits.pop() {
            for at in exits.into_iter().chain(start) {
                self.aim(at, end);
            }
        }
    }
}

fn parse_all(project: &Project) -> Result<Vec<Module>, VbaError> {
    project
        .modules
        .iter()
        .map(|m| parse::module(&m.name, &m.source, &project.constants))
        .collect()
}

pub(crate) fn compile(project: &Project) -> Result<Program, VbaError> {
    let parsed = parse_all(project)?;
    let mut names = Names {
        classes: HashMap::new(),
        records: HashMap::new(),
        enumerations: HashMap::new(),
    };
    let mut record_count = 0;
    for (at, (source, module)) in project.modules.iter().zip(&parsed).enumerate() {
        if source.kind == ModuleKind::Class {
            names.classes.insert(source.name.to_lowercase(), at);
        }
        for record in &module.records {
            names
                .records
                .entry(record.name.key.clone())
                .or_default()
                .push((at, record.public, record_count));
            record_count += 1;
        }
        for enumeration in &module.enumerations {
            names
                .enumerations
                .entry(enumeration.name.key.clone())
                .or_default()
                .push((at, enumeration.public));
        }
    }

    let mut modules = Vec::new();
    let mut records = Vec::new();
    for (at, (source, module)) in project.modules.iter().zip(parsed).enumerate() {
        let default_types: Vec<(char, char, Type)> = module
            .default_types
            .iter()
            .map(|(from, to, ty)| (*from, *to, names.resolve(std::slice::from_ref(ty), at)))
            .collect();
        let compiler = Compiler {
            names: &names,
            module: at,
            module_name: &source.name,
            base: module.base,
            default_types: &default_types,
        };
        let twice =
            |line: u32, name: &str| compiler.syntax(line, format!("'{name}' is declared twice"));
        for record in &module.records {
            let fields = record
                .fields
                .iter()
                .map(|f| compiler.declared(f, true))
                .collect::<Result<Vec<_>, _>>()?;
            records.push(RecordType {
                key: record.name.key.clone(),
                module: at,
                fields,
            });
        }
        let mut variables: Vec<Declared> = Vec::new();
        for v in &module.variables {
            let declared = compiler.declared(&v.variable, v.public)?;
            if variables.iter().any(|d| d.key == declared.key) {
                return Err(twice(v.variable.line, &declared.key));
            }
            variables.push(declared);
        }
        let mut constants = HashMap::new();
        for constant in &module.constants {
            let def = compiler.constant(constant)?;
            if constants.insert(constant.name.key.clone(), def).is_some() {
                return Err(twice(constant.line, &constant.name.text));
            }
        }
        let mut enumerations = HashMap::new();
        for enumeration in &module.enumerations {
            let mut previous: Option<&Name> = None;
            let mut members = Vec::new();
            for (name, value, line) in &enumeration.members {
                // A member without a value is one more than the one before.
                let value = value.clone().unwrap_or_else(|| match previous {
                    Some(before) => Expr::Binary(
                        Box::new(Expr::Name(before.clone())),
                        vec![(BinaryOp::Add, Expr::Literal(Literal::Integer(1)))],
                    ),
                    None => Expr::Literal(Literal::Integer(0)),
                });
                let def = ConstantDef {
                    ty: Some(Type::Long),
                    value,
                    public: enumeration.public,
                };
                if constants.insert(name.key.clone(), def).is_some() {
                    return Err(twice(*line, &name.text));
                }
                members.push(name.key.clone());
                previous = Some(name);
            }
            enumerations.insert(enumeration.name.key.clone(), (enumeration.public, members));
        }
        let mut procedures: Vec<CompiledProcedure> = Vec::new();
        for procedure in &module.procedures {
            let compiled = compiler.procedure(procedure)?;
            let property = |k: ProcedureKind| {
                matches!(
                    k,
                    ProcedureKind::PropertyGet
                        | ProcedureKind::PropertyLet
                        | ProcedureKind::PropertySet
                )
            };
            let clash = procedures.iter().any(|p| {
                p.key == compiled.key
                    && (p.kind == compiled.kind || !property(p.kind) || !property(compiled.kind))
            });
            if clash {
                return Err(twice(procedure.line, &procedure.name.text));
            }
            procedures.push(compiled);
        }
        modules.push(CompiledModule {
            name: source.name.clone(),
            key: source.name.to_lowercase(),
            is_class: source.kind == ModuleKind::Class,
            is_document: source.kind == ModuleKind::Document,
            explicit: module.explicit,
            base: compiler.base,
            compare_text: module.compare_text,
            variables,
            constants,
            enumerations,
            procedures,
            declared: module.declared,
            implements: module.implements.iter().map(|i| i.to_lowercase()).collect(),
            default_types,
        });
    }
    Ok(Program { modules, records })
}
