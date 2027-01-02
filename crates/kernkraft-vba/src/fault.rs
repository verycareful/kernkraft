// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Run-time errors and the other things that end a statement early (MS-VBAL
//! section 6.1.3.2).

use crate::host::HostError;

pub(crate) const BAD_CALL: i32 = 5;
pub(crate) const OVERFLOW: i32 = 6;
pub(crate) const OUT_OF_MEMORY: i32 = 7;
pub(crate) const SUBSCRIPT: i32 = 9;
pub(crate) const ARRAY_LOCKED: i32 = 10;
pub(crate) const DIVIDE_BY_ZERO: i32 = 11;
pub(crate) const TYPE_MISMATCH: i32 = 13;
pub(crate) const RESUME_WITHOUT_ERROR: i32 = 20;
pub(crate) const RETURN_WITHOUT_GOSUB: i32 = 3;
pub(crate) const OUT_OF_STACK: i32 = 28;
pub(crate) const NOT_DEFINED: i32 = 35;
pub(crate) const NOT_SET: i32 = 91;
pub(crate) const FOR_NOT_STARTED: i32 = 92;
pub(crate) const BAD_PATTERN: i32 = 93;
pub(crate) const INVALID_NULL: i32 = 94;
pub(crate) const OBJECT_REQUIRED: i32 = 424;
pub(crate) const CANNOT_CREATE: i32 = 429;
pub(crate) const NO_MEMBER: i32 = 438;
pub(crate) const NOT_OPTIONAL: i32 = 449;
pub(crate) const WRONG_ARGUMENTS: i32 = 450;
pub(crate) const NOT_A_COLLECTION: i32 = 451;
pub(crate) const DUPLICATE_KEY: i32 = 457;

/// What VBA says for each of its error numbers.
pub(crate) fn description(number: i32) -> &'static str {
    match number {
        RETURN_WITHOUT_GOSUB => "Return without GoSub",
        BAD_CALL => "Invalid procedure call or argument",
        OVERFLOW => "Overflow",
        OUT_OF_MEMORY => "Out of memory",
        SUBSCRIPT => "Subscript out of range",
        ARRAY_LOCKED => "This array is fixed or temporarily locked",
        DIVIDE_BY_ZERO => "Division by zero",
        TYPE_MISMATCH => "Type mismatch",
        RESUME_WITHOUT_ERROR => "Resume without error",
        OUT_OF_STACK => "Out of stack space",
        NOT_DEFINED => "Sub or Function not defined",
        NOT_SET => "Object variable or With block variable not set",
        FOR_NOT_STARTED => "For loop not initialized",
        BAD_PATTERN => "Invalid pattern string",
        INVALID_NULL => "Invalid use of Null",
        OBJECT_REQUIRED => "Object required",
        CANNOT_CREATE => "ActiveX component can't create object",
        NO_MEMBER => "Object doesn't support this property or method",
        NOT_OPTIONAL => "Argument not optional",
        WRONG_ARGUMENTS => "Wrong number of arguments or invalid property assignment",
        NOT_A_COLLECTION => "Object not a collection",
        DUPLICATE_KEY => "This key is already associated with an element of this collection",
        _ => "Application-defined or object-defined error",
    }
}

/// Where an error arose: the module's name and the line.
pub(crate) type Place = (String, u32);

#[derive(Debug, Clone)]
pub(crate) enum Fault {
    /// A run-time error, which `On Error` handles.
    Raise {
        number: i32,
        description: String,
        source: String,
        at: Option<Place>,
    },
    /// A call out of the document.
    Refused {
        name: String,
        at: Option<Place>,
    },
    Stopped,
    /// The `End` statement.
    End,
}

impl Fault {
    pub fn new(number: i32) -> Self {
        Self::described(number, description(number))
    }

    pub fn described(number: i32, text: impl Into<String>) -> Self {
        Self::Raise {
            number,
            description: text.into(),
            source: String::new(),
            at: None,
        }
    }

    pub fn refused(name: impl Into<String>) -> Self {
        Self::Refused {
            name: name.into(),
            at: None,
        }
    }

    /// Records where the fault arose, unless that is already known.
    pub fn locate(mut self, module: &str, line: u32) -> Self {
        if let Self::Raise { at, .. } | Self::Refused { at, .. } = &mut self {
            at.get_or_insert_with(|| (module.to_owned(), line));
        }
        self
    }
}

impl From<HostError> for Fault {
    fn from(error: HostError) -> Self {
        match error {
            HostError::Runtime {
                number,
                description,
            } => Self::described(number, description),
            HostError::Refused(name) => Self::refused(name),
        }
    }
}

pub(crate) type Result<T> = std::result::Result<T, Fault>;
