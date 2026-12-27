// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! VBA macro projects: reading one (MS-OVBA), parsing its language (MS-VBAL)
//! and running it.
//!
//! A running macro reaches nothing but its [`Host`]: there is no function here
//! that opens a file, starts a process, reads the environment or a time zone,
//! and a macro that asks for one stops with [`VbaError::Refused`].

mod ast;
mod coerce;
mod compression;
mod control;
mod date;
mod decimal;
mod error;
mod fault;
mod format;
mod host;
mod interp;
mod lex;
mod library;
mod ops;
mod parse;
mod program;
mod project;
mod value;

pub use control::Control;
pub use error::VbaError;
pub use host::{Host, HostArg, HostError, HostObject, HostValue};
pub use project::{ModuleKind, Project, SourceModule};

/// The stack a run has. Parsing and calls recurse, so a run gets its own
/// thread and does not depend on how much its caller has left. Only the pages
/// used are ever touched.
const STACK: usize = 64 * 1024 * 1024;

/// Runs the public `Sub` of `project` named by `entry` (`Name` or
/// `Module.Name`) against `host`, and returns when it ends. Nothing runs
/// unless this is called: no module's automatic procedures are ever started on
/// their own.
///
/// The whole project is parsed first, and nothing runs when any of it is not
/// VBA.
pub fn run(
    project: &Project,
    entry: &str,
    host: &mut dyn Host,
    control: &Control,
) -> Result<(), VbaError> {
    std::thread::scope(|scope| {
        let run = std::thread::Builder::new()
            .name("vba".to_owned())
            .stack_size(STACK)
            .spawn_scoped(scope, || {
                let program = program::compile(project)?;
                // What is left after the run's own frames and the host's.
                let most = STACK - STACK / 8;
                interp::Interpreter::new(&program, host, control, most).run(entry)
            })
            .map_err(|e| VbaError::Start { why: e.to_string() })?;
        run.join()
            .unwrap_or_else(|panic| std::panic::resume_unwind(panic))
    })
}
