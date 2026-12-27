// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

/// Every failure `kernkraft-vba` reports.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum VbaError {
    /// The macro project is damaged or uses something that cannot be read.
    #[error("the macro project cannot be read: {why}")]
    Project { why: String },
    /// A module holds something that is not VBA.
    #[error("{module}, line {line}: {why}")]
    Syntax {
        module: String,
        line: u32,
        why: String,
    },
    /// A run-time error the macro did not handle.
    #[error("{module}, line {line}: run-time error {number}: {description}")]
    Runtime {
        number: i32,
        description: String,
        module: String,
        line: u32,
    },
    /// The macro asked for something outside the open document.
    #[error("{module}, line {line}: the macro calls {name}, which is not allowed")]
    Refused {
        name: String,
        module: String,
        line: u32,
    },
    /// The thread the macro runs on could not be started.
    #[error("the macro could not be started: {why}")]
    Start { why: String },
    #[error("the macro was stopped")]
    Stopped,
    #[error("there is no macro named {name} that takes no arguments")]
    NoSuchMacro { name: String },
}
