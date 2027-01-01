// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! What a macro sees outside its own language. The crate itself reaches no
//! file, process or time zone: the clock, the dialogs and the document's
//! objects all come from the host.

/// An object of the host, named by the host.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct HostObject {
    pub id: u64,
    /// What `TypeName` answers, such as `Slide`.
    pub class: &'static str,
}

/// A value as it crosses between a macro and its host.
#[derive(Debug, Clone, PartialEq)]
pub enum HostValue {
    Empty,
    Null,
    /// An argument left out.
    Missing,
    Boolean(bool),
    Integer(i16),
    Long(i32),
    Single(f32),
    Double(f64),
    Date(f64),
    String(String),
    Object(HostObject),
    Nothing,
}

/// One argument of a host member.
#[derive(Debug, Clone, PartialEq)]
pub struct HostArg {
    /// The name given with `:=`.
    pub name: Option<String>,
    pub value: HostValue,
}

/// Why the host did not do what was asked.
#[derive(Debug, Clone, PartialEq)]
pub enum HostError {
    /// A VBA run-time error, which the macro can handle.
    Runtime { number: i32, description: String },
    /// Something the macro may not do; the run ends and names it.
    Refused(String),
}

/// VBA's error for a member an object does not have.
pub(crate) const NO_MEMBER: i32 = 438;

impl HostError {
    /// The error for a member the object does not have.
    pub fn no_member() -> Self {
        Self::Runtime {
            number: NO_MEMBER,
            description: "Object doesn't support this property or method".to_owned(),
        }
    }
}

/// The document and the screen a macro runs against. Member names are given
/// as written in the macro, and are matched without regard to case. The empty
/// member name is the object's default member. A run calls its host from the
/// thread it runs on.
///
/// Arguments written after a member come with it, so `Slides(2)` reaches the
/// host as `Slides` with one argument: a member that takes none answers that
/// item of what it would give.
pub trait Host: Send {
    /// The local date and time as a VBA date serial: days since 1899-12-30.
    fn now(&mut self) -> f64;

    /// Shows a message and answers the button pressed (`vbOK` and so on).
    fn message_box(&mut self, prompt: &str, buttons: i32, title: &str) -> Result<i32, HostError>;

    /// Asks for text; a cancelled box answers the empty string.
    fn input_box(&mut self, prompt: &str, title: &str, default: &str) -> Result<String, HostError>;

    /// A line of `Debug.Print`.
    fn debug_print(&mut self, _line: &str) {}

    /// Lets the host act on its own events (`DoEvents`).
    fn do_events(&mut self) {}

    /// The system's short date pattern, made of `d`, `M` and `y` and
    /// separators, used to read and write dates as text.
    fn short_date(&mut self) -> String {
        "M/d/yyyy".to_owned()
    }

    /// A name that no module and no part of the VBA library defines, such as
    /// `ActivePresentation` or `msoTrue`; `None` when the host has none.
    fn global(&mut self, _name: &str) -> Option<HostValue> {
        None
    }

    /// What `name` stands for among the members of the object that the
    /// document module `module` is the code of, such as a control of a slide.
    fn document_member(&mut self, _module: &str, _name: &str) -> Option<HostValue> {
        None
    }

    /// Reads a property or calls a method. A method without a result answers
    /// `Empty`.
    fn get(
        &mut self,
        _object: HostObject,
        _member: &str,
        _args: &[HostArg],
    ) -> Result<HostValue, HostError> {
        Err(HostError::no_member())
    }

    /// Writes a property; `by_reference` is `Set`.
    fn set(
        &mut self,
        _object: HostObject,
        _member: &str,
        _args: &[HostArg],
        _value: HostValue,
        _by_reference: bool,
    ) -> Result<(), HostError> {
        Err(HostError::no_member())
    }

    /// The items `For Each` goes through.
    fn items(&mut self, _object: HostObject) -> Result<Vec<HostValue>, HostError> {
        Err(HostError::no_member())
    }
}
