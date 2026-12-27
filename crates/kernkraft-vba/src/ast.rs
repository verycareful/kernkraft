// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! A module as the parser gives it (MS-VBAL sections 4 and 5).

use std::rc::Rc;

/// A value written in the source.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Literal {
    Integer(i16),
    Long(i32),
    LongLong(i64),
    Single(f32),
    Double(f64),
    Currency(i64),
    Date(f64),
    String(Rc<[u16]>),
    Boolean(bool),
    Empty,
    Null,
    Nothing,
}

/// A name, matched by its lowercase `key`.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Name {
    pub key: String,
    /// As written.
    pub text: String,
    pub suffix: Option<char>,
}

impl Name {
    pub fn new(text: &str, suffix: Option<char>) -> Self {
        Self {
            key: text.to_lowercase(),
            text: text.to_owned(),
            suffix,
        }
    }
}

/// A type as written after `As`.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct TypeName {
    /// The parts of a qualified name, such as `PowerPoint` and `Slide`.
    pub parts: Vec<String>,
    /// `As New`.
    pub new: bool,
    /// `String * length`.
    pub length: Option<Box<Expr>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum UnaryOp {
    Negate,
    Not,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum BinaryOp {
    Power,
    Multiply,
    Divide,
    IntegerDivide,
    Modulo,
    Add,
    Subtract,
    Concatenate,
    Equal,
    NotEqual,
    Less,
    Greater,
    LessOrEqual,
    GreaterOrEqual,
    Like,
    Is,
    And,
    Or,
    Xor,
    Eqv,
    Imp,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Expr {
    Literal(Literal),
    Name(Name),
    /// `Me`.
    Me,
    /// The object of the enclosing `With` with this number.
    With(usize),
    /// `base.name`.
    Member(Box<Expr>, Name),
    /// `base!name`.
    Bang(Box<Expr>, Name),
    /// `target(arguments)`: a call or an index.
    Apply(Box<Expr>, Vec<Argument>),
    Unary(UnaryOp, Box<Expr>),
    /// Operators of one precedence applied from the left.
    Binary(Box<Expr>, Vec<(BinaryOp, Expr)>),
    TypeOf(Box<Expr>, TypeName),
    New(TypeName),
    AddressOf(Name),
    /// Brackets make an argument pass by value.
    Paren(Box<Expr>),
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Argument {
    /// Left out between commas.
    Missing,
    Value(Expr),
    /// `ByVal x` at the call.
    ByVal(Expr),
    Named(Name, Expr),
}

/// One array dimension as declared: the lower bound, if written, and the
/// upper.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Dimension {
    pub lower: Option<Expr>,
    pub upper: Expr,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Variable {
    pub name: Name,
    pub ty: Option<TypeName>,
    /// `Some` for an array; empty for `name()`.
    pub dimensions: Option<Vec<Dimension>>,
    pub line: u32,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Constant {
    pub name: Name,
    pub ty: Option<TypeName>,
    pub value: Expr,
    pub public: bool,
    pub line: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ExitKind {
    Do,
    For,
    Procedure,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) enum OnError {
    GoTo(String),
    ResumeNext,
    /// `On Error GoTo 0`.
    Off,
    /// `On Error GoTo -1`.
    Clear,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Resume {
    Retry,
    Next,
    At(String),
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) enum PrintItem {
    Value(Expr),
    /// A comma: on to the next print zone.
    Zone,
    /// A semicolon: straight on.
    Join,
}

/// One clause of a `Case`.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum CaseClause {
    Value(Expr),
    Range(Expr, Expr),
    Is(BinaryOp, Expr),
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Case {
    pub clauses: Vec<CaseClause>,
    pub body: Vec<Statement>,
    pub line: u32,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Branch {
    pub condition: Expr,
    pub body: Vec<Statement>,
    pub line: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum AssignKind {
    Let,
    Set,
    LSet,
    RSet,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct LoopTest {
    pub until: bool,
    pub condition: Expr,
    pub line: u32,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) enum StatementKind {
    Label(String),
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
    /// Variables are made when the procedure starts.
    Declare(Vec<Variable>),
    /// Constants are made when the procedure starts.
    Constants(Vec<Constant>),
    ReDim {
        preserve: bool,
        targets: Vec<(Expr, Vec<Dimension>, Option<TypeName>)>,
    },
    Erase(Vec<Expr>),
    /// `Mid(target, start, length) = value`.
    Mid {
        target: Expr,
        start: Expr,
        length: Option<Expr>,
        value: Expr,
    },
    If {
        branches: Vec<Branch>,
        otherwise: Vec<Statement>,
    },
    Select {
        number: usize,
        subject: Expr,
        cases: Vec<Case>,
        otherwise: Vec<Statement>,
    },
    For {
        number: usize,
        variable: Expr,
        from: Expr,
        to: Expr,
        step: Option<Expr>,
        body: Vec<Statement>,
        next_line: u32,
    },
    ForEach {
        number: usize,
        variable: Expr,
        collection: Expr,
        body: Vec<Statement>,
        next_line: u32,
    },
    /// `While ... Wend` and every form of `Do ... Loop`.
    Do {
        before: Option<LoopTest>,
        after: Option<LoopTest>,
        body: Vec<Statement>,
        /// `While ... Wend`, which `Exit Do` does not leave.
        wend: bool,
    },
    With {
        number: usize,
        object: Expr,
        body: Vec<Statement>,
    },
    GoTo(String),
    GoSub(String),
    Return,
    /// `On n GoTo` and `On n GoSub`.
    OnBranch {
        selector: Expr,
        labels: Vec<String>,
        gosub: bool,
    },
    OnError(OnError),
    Resume(Resume),
    Exit(ExitKind),
    End,
    Stop,
    /// `Error number`.
    Raise(Expr),
    RaiseEvent(Name, Vec<Argument>),
    /// A statement that reaches outside the document, by name.
    Refused(&'static str),
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Statement {
    pub line: u32,
    pub kind: StatementKind,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ProcedureKind {
    Sub,
    Function,
    PropertyGet,
    PropertyLet,
    PropertySet,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Parameter {
    pub name: Name,
    pub ty: Option<TypeName>,
    pub by_value: bool,
    pub optional: bool,
    pub default: Option<Expr>,
    pub param_array: bool,
    pub array: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Procedure {
    pub name: Name,
    pub kind: ProcedureKind,
    pub parameters: Vec<Parameter>,
    pub returns: Option<TypeName>,
    /// A function that returns an array.
    pub returns_array: bool,
    pub body: Vec<Statement>,
    pub public: bool,
    pub statics: bool,
    pub line: u32,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Record {
    pub name: Name,
    pub fields: Vec<Variable>,
    pub public: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Enumeration {
    pub name: Name,
    /// Each member and its value, if written.
    pub members: Vec<(Name, Option<Expr>, u32)>,
    pub public: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct ModuleVariable {
    pub variable: Variable,
    pub public: bool,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct Module {
    pub explicit: bool,
    pub base: i64,
    pub compare_text: bool,
    pub variables: Vec<ModuleVariable>,
    pub constants: Vec<Constant>,
    pub records: Vec<Record>,
    pub enumerations: Vec<Enumeration>,
    pub procedures: Vec<Procedure>,
    /// Functions of other libraries declared with `Declare`, lowercased.
    pub declared: Vec<String>,
    /// Interfaces named by `Implements`.
    pub implements: Vec<String>,
    /// The default type of names by first letter (`DefInt` and the like).
    pub default_types: Vec<(char, char, String)>,
}
