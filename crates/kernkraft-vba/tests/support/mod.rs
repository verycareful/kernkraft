// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! A host that records what a macro shows, and helpers to run source.

#![allow(dead_code, clippy::unwrap_used)]

use kernkraft_vba::{
    run, Control, Host, HostArg, HostError, HostObject, HostValue, ModuleKind, Project,
    SourceModule, VbaError,
};

/// 2026-03-14 15:09:26 as a date serial.
pub const NOW: f64 = 46_095.0 + 54_566.0 / 86_400.0;

#[derive(Default)]
pub struct Recorder {
    pub printed: Vec<String>,
    pub asked: Vec<String>,
    /// The text of the one box of a tiny document.
    pub text: String,
    pub writes: Vec<String>,
}

const APPLICATION: HostObject = HostObject {
    id: 1,
    class: "Application",
};
const BOXES: HostObject = HostObject {
    id: 2,
    class: "Shapes",
};
const BOX: HostObject = HostObject {
    id: 3,
    class: "Shape",
};

impl Host for Recorder {
    fn now(&mut self) -> f64 {
        NOW
    }

    fn message_box(&mut self, prompt: &str, buttons: i32, _title: &str) -> Result<i32, HostError> {
        self.asked.push(prompt.to_owned());
        // `vbYes` to a yes-or-no box, `vbOK` otherwise.
        Ok(if buttons & 7 == 4 { 6 } else { 1 })
    }

    fn input_box(
        &mut self,
        prompt: &str,
        _title: &str,
        default: &str,
    ) -> Result<String, HostError> {
        self.asked.push(prompt.to_owned());
        Ok(if default.is_empty() { "42" } else { default }.to_owned())
    }

    fn debug_print(&mut self, line: &str) {
        self.printed.push(line.to_owned());
    }

    fn global(&mut self, name: &str) -> Option<HostValue> {
        match name.to_ascii_lowercase().as_str() {
            "application" => Some(HostValue::Object(APPLICATION)),
            "boxes" => Some(HostValue::Object(BOXES)),
            "msotrue" => Some(HostValue::Long(-1)),
            _ => None,
        }
    }

    fn get(
        &mut self,
        object: HostObject,
        member: &str,
        args: &[HostArg],
    ) -> Result<HostValue, HostError> {
        match (object.class, member.to_ascii_lowercase().as_str()) {
            ("Application", "name") => Ok(HostValue::String("Kern".to_owned())),
            ("Shapes", "count") => Ok(HostValue::Long(1)),
            ("Shapes", "" | "item") if args.len() == 1 => Ok(HostValue::Object(BOX)),
            ("Shape", "text") => Ok(HostValue::String(self.text.clone())),
            _ => Err(HostError::no_member()),
        }
    }

    fn set(
        &mut self,
        object: HostObject,
        member: &str,
        _args: &[HostArg],
        value: HostValue,
        _by_reference: bool,
    ) -> Result<(), HostError> {
        match (object.class, value) {
            ("Shape", HostValue::String(s)) if member.eq_ignore_ascii_case("text") => {
                self.writes.push(s.clone());
                self.text = s;
                Ok(())
            }
            _ => Err(HostError::no_member()),
        }
    }

    fn items(&mut self, object: HostObject) -> Result<Vec<HostValue>, HostError> {
        match object.class {
            "Shapes" => Ok(vec![HostValue::Object(BOX)]),
            _ => Err(HostError::no_member()),
        }
    }
}

pub fn module(name: &str, kind: ModuleKind, source: &str) -> SourceModule {
    SourceModule {
        name: name.to_owned(),
        kind,
        source: source.to_owned(),
    }
}

pub fn project(modules: Vec<SourceModule>) -> Project {
    Project {
        constants: Vec::new(),
        name: "Test".to_owned(),
        modules,
        references: Vec::new(),
    }
}

/// Runs `Main` of one standard module and gives what it printed.
pub fn output(source: &str) -> Result<Vec<String>, VbaError> {
    let project = project(vec![module("Module1", ModuleKind::Standard, source)]);
    let mut host = Recorder::default();
    run(&project, "Main", &mut host, &Control::new())?;
    Ok(host.printed)
}

/// The lines `body` prints inside `Sub Main`.
pub fn printed(body: &str) -> Vec<String> {
    match output(&format!("Sub Main()\n{body}\nEnd Sub\n")) {
        Ok(lines) => lines,
        Err(e) => panic!("{e}\n{body}"),
    }
}

/// `TypeName` and text of each expression, after `declarations`.
pub fn typed(declarations: &str, expressions: &[&str]) -> Vec<String> {
    let mut body = format!("{declarations}\nDim r As Variant\n");
    for e in expressions {
        body.push_str(&format!(
            "r = {e}\nIf IsNull(r) Then\nDebug.Print \"Null\"\nElse\n\
             Debug.Print TypeName(r) & \" \" & CStr(r)\nEnd If\n"
        ));
    }
    printed(&body)
}

/// The number of the run-time error `body` ends with.
pub fn error_of(body: &str) -> i32 {
    match output(&format!("Sub Main()\n{body}\nEnd Sub\n")) {
        Err(VbaError::Runtime { number, .. }) => number,
        other => panic!("expected a run-time error, got {other:?}\n{body}"),
    }
}
