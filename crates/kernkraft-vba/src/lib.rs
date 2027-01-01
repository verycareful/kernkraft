// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! VBA macro projects: reading one (MS-OVBA), parsing its language (MS-VBAL)
//! and running it.
//!
//! A running macro reaches nothing but its [`Host`]: the language opens no
//! file, starts no process and reads no environment or time zone, and a macro
//! that asks for one stops with [`VbaError::Refused`]. [`run_on_deck`] is the
//! host of a deck's macros, which reaches the open deck and nothing past it.

mod ast;
mod coerce;
mod compression;
mod control;
mod date;
mod decimal;
mod deck;
mod error;
mod fault;
mod format;
mod host;
mod inspect;
mod interp;
mod lex;
mod library;
mod ops;
mod parse;
mod program;
mod project;
mod value;

pub use control::Control;
pub use deck::{run_on_deck, Desk, Navigate, Outcome, ShowStand};
pub use error::VbaError;
pub use host::{Host, HostArg, HostError, HostObject, HostValue};
pub use inspect::{inspect, Notice, NoticeKind};
use kernkraft_pptx::SlideId;
pub use project::{ModuleKind, Project, SourceModule};

/// The stack a run has. Parsing and calls recurse, so a run gets its own
/// thread and does not depend on how much its caller has left. Only the pages
/// used are ever touched.
const STACK: usize = 64 * 1024 * 1024;

/// A `Sub` that can be run by name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MacroEntry {
    /// `Module.Name`, as [`run`] takes it.
    pub name: String,
    /// Whether it takes the shape whose action starts it.
    pub takes_shape: bool,
}

/// The `Module.Name` that runs the click handler of the control `control` on
/// `slide`, as [`run`] takes it; `None` where the slide's module has none.
pub fn click_handler(
    project: &Project,
    slide: SlideId,
    control: &str,
) -> Result<Option<String>, VbaError> {
    let program = program::compile(project)?;
    let wanted = format!("{control}_Click").to_lowercase();
    Ok(program
        .modules
        .iter()
        .filter(|m| m.is_document && deck::module_slide(&m.key) == Some(slide))
        .find_map(|module| {
            let handler = module.procedures.iter().find(|p| {
                p.key == wanted
                    && p.kind == ast::ProcedureKind::Sub
                    && p.parameters.iter().all(|q| q.optional || q.param_array)
            })?;
            Some(format!("{}.{}", module.name, handler.name))
        }))
}

/// The `Sub`s of `project` a user can choose to run, in the order they stand:
/// the public ones of its modules that are not classes, requiring no argument
/// or one.
pub fn macros(project: &Project) -> Result<Vec<MacroEntry>, VbaError> {
    let program = program::compile(project)?;
    Ok(program
        .modules
        .iter()
        .filter(|module| !module.is_class)
        .flat_map(|module| {
            module.procedures.iter().filter_map(|procedure| {
                let required = procedure
                    .parameters
                    .iter()
                    .filter(|p| !p.optional && !p.param_array)
                    .count();
                let runs =
                    procedure.public && procedure.kind == ast::ProcedureKind::Sub && required <= 1;
                runs.then(|| MacroEntry {
                    name: format!("{}.{}", module.name, procedure.name),
                    takes_shape: required == 1,
                })
            })
        })
        .collect())
}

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
    run_with(project, entry, &[], host, control)
}

/// [`run`] for a `Sub` that may take arguments, such as the shape whose
/// action started it: the `Sub` is given as many of `arguments` as it takes,
/// and must take all it requires from them.
pub fn run_with(
    project: &Project,
    entry: &str,
    arguments: &[HostValue],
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
                interp::Interpreter::new(&program, host, control, most).run(entry, arguments)
            })
            .map_err(|e| VbaError::Start { why: e.to_string() })?;
        run.join()
            .unwrap_or_else(|panic| std::panic::resume_unwind(panic))
    })
}
