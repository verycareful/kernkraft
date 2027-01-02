// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! A deck's macros: what they are, what in them to look at first, and running
//! one while the app answers its questions and draws what it changes.
//!
//! A run is on a thread of its own. The thread that asked for it speaks to
//! the app's [`MacroScreen`], one event at a time, until the run ends, and the
//! deck is locked only while the macro reads or changes it, so it can be drawn
//! all the while.

use std::sync::mpsc::{channel, sync_channel, Sender, SyncSender};
use std::sync::Arc;

use kernkraft_opc::Limits;
use kernkraft_pdf_engine::{Fields, WireError};
use kernkraft_pptx::{Changed, EditSession, SlideId};
use kernkraft_vba::{
    inspect, macros, run_on_deck, Control, Desk, HostError, ModuleKind, Navigate, NoticeKind,
    Project, ShowStand, VbaError,
};
use serde::Deserialize;
use serde_json::{json, Value};

use crate::editing::changed;
use crate::showing::standing;
use crate::{object, wire, Engine, HandleRequest, Session};

/// VBA's error when something outside the macro failed.
const FAILED: i32 = 0x8000_4005_u32 as i32;
/// VBA date serials count days from 1899-12-30.
const EPOCH: jiff::civil::DateTime = jiff::civil::datetime(1899, 12, 30, 0, 0, 0, 0);
const SECONDS_A_DAY: f64 = 86_400.0;

/// The shape whose action starts a macro.
#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MacroShape {
    pub slide: u32,
    pub shape: u32,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RunMacroRequest {
    pub handle: i64,
    /// `Name` or `Module.Name`, as a shape's action or the list of macros
    /// gives it.
    pub name: String,
    pub shape: Option<MacroShape>,
    /// The slide the editor shows, for `ActiveWindow.View.Slide`.
    pub slide: Option<u32>,
}

/// The app's side of a running macro. Every call is on the thread that asked
/// for the run.
///
/// An event is an object with a `type`:
/// - `message` (`prompt`, `buttons` and `title`, as `MsgBox` takes them):
///   answer `{ "button": n }`, the `vb` value of the button pressed.
/// - `input` (`prompt`, `title`, `default`): answer `{ "text": "..." }`, empty
///   where cancelled.
/// - `keep` (`error`): the macro failed after changing the deck; answer
///   `{ "keep": false }` to take back what it did.
/// - `changed`: what to draw again, as `slides_edit` answers. No answer.
/// - `show`: the macro moved the show, as `slides_show` answers. No answer.
/// - `print` (`line`): a line of `Debug.Print`. No answer.
///
/// A message or input box that is not answered so stops the macro.
pub trait MacroScreen {
    fn exchange(&mut self, event: Value) -> Value;
}

impl<F: FnMut(Value) -> Value> MacroScreen for F {
    fn exchange(&mut self, event: Value) -> Value {
        self(event)
    }
}

/// An event on its way to the screen, with where its answer goes.
type Sent = (Value, Option<Sender<Value>>);
/// The events a macro may be ahead of the screen by.
const QUEUED_EVENTS: usize = 64;

/// What a macro reaches, on its own thread.
struct EngineDesk<'e> {
    engine: &'e Engine,
    handle: i64,
    screen: SyncSender<Sent>,
    control: Arc<Control>,
    editor_slide: Option<SlideId>,
    /// What has changed since the screen was last told.
    pending: Changed,
}

impl EngineDesk<'_> {
    fn session<R>(
        &self,
        body: impl FnOnce(&mut Session) -> Result<R, WireError>,
    ) -> Result<R, HostError> {
        self.engine
            .sessions
            .with(self.handle, body)
            .map_err(|e| HostError::Runtime {
                number: FAILED,
                description: e.message,
            })
    }

    /// Tells the screen what to draw again.
    fn flush(&mut self) {
        let mut pending = std::mem::take(&mut self.pending);
        // A macro's changes move neither the user's caret nor the selection.
        pending.caret = None;
        pending.shapes.clear();
        if pending == Changed::default() {
            return;
        }
        // A deck that has been closed has nothing left to draw.
        if let Ok(fields) = self.session(|session| changed(session, &pending)) {
            self.tell("changed", fields);
        }
    }

    fn tell(&self, kind: &str, mut fields: Fields) {
        fields.insert("type".to_owned(), json!(kind));
        // Nothing listens once the caller has gone.
        let _ = self.screen.send((Value::Object(fields), None));
    }

    /// Asks the screen and waits for its answer.
    fn ask(&mut self, event: Value) -> Value {
        self.flush();
        let (reply, answer) = channel();
        if self.screen.send((event, Some(reply))).is_err() {
            return Value::Null;
        }
        answer.recv().unwrap_or(Value::Null)
    }

    /// Ends the run where the screen did not answer a box.
    fn unanswered(&self) -> HostError {
        self.control.stop();
        HostError::Runtime {
            number: FAILED,
            description: "the box was not answered".to_owned(),
        }
    }
}

impl Desk for EngineDesk<'_> {
    fn with_deck<R>(&mut self, body: impl FnOnce(&mut EditSession) -> R) -> Result<R, HostError> {
        self.session(|session| Ok(body(&mut session.edit)))
    }

    fn changed(&mut self, changed: &Changed) {
        self.pending.merge(changed.clone());
    }

    fn file_name(&mut self) -> String {
        self.session(|session| Ok(session.name.clone()))
            .unwrap_or_default()
    }

    fn now(&mut self) -> f64 {
        let now = jiff::ZonedDateTime::now().datetime();
        // Every date a clock gives is within the span of a duration.
        now.duration_since(EPOCH).as_secs_f64() / SECONDS_A_DAY
    }

    fn short_date(&mut self) -> String {
        self.session(|session| Ok(session.date_format.clone()))
            .ok()
            .flatten()
            .unwrap_or_else(|| "M/d/yyyy".to_owned())
    }

    fn message_box(&mut self, prompt: &str, buttons: i32, title: &str) -> Result<i32, HostError> {
        let answer = self.ask(json!({
            "type": "message",
            "prompt": prompt,
            "buttons": buttons,
            "title": title,
        }));
        answer["button"]
            .as_i64()
            .and_then(|n| i32::try_from(n).ok())
            .ok_or_else(|| self.unanswered())
    }

    fn input_box(&mut self, prompt: &str, title: &str, default: &str) -> Result<String, HostError> {
        let answer = self.ask(json!({
            "type": "input",
            "prompt": prompt,
            "title": title,
            "default": default,
        }));
        answer["text"]
            .as_str()
            .map(str::to_owned)
            .ok_or_else(|| self.unanswered())
    }

    fn debug_print(&mut self, line: &str) {
        let mut fields = Fields::new();
        fields.insert("line".to_owned(), json!(line));
        self.tell("print", fields);
    }

    fn do_events(&mut self) {
        self.flush();
    }

    fn show(&mut self) -> Option<ShowStand> {
        self.session(|session| {
            let Some(show) = session.showing.show.as_ref() else {
                return Ok(None);
            };
            let slide = show.slide();
            let position = slide
                .and_then(|id| session.edit.deck().slides().position(|s| s.id == id))
                .map_or(0, |at| at + 1);
            Ok(Some(ShowStand { slide, position }))
        })
        .ok()
        .flatten()
    }

    fn navigate(&mut self, to: Navigate) -> Result<(), HostError> {
        self.flush();
        let fields = self.session(|session| {
            let deck = session.edit.deck_mut();
            let Some(show) = session.showing.show.as_mut() else {
                return Err(WireError::bad_request("no show has been started"));
            };
            let ends = (
                deck.slides().next().map(|s| s.id),
                deck.slides().last().map(|s| s.id),
            );
            let done = match (to, ends) {
                (Navigate::To(slide), _) => show.go_to(deck, slide),
                (Navigate::Next, _) => show.next(deck),
                (Navigate::Previous, _) => show.previous(deck),
                (Navigate::First, (Some(first), _)) => show.go_to(deck, first),
                (Navigate::Last, (_, Some(last))) => show.go_to(deck, last),
                (Navigate::Exit | Navigate::First | Navigate::Last, _) => {
                    session.showing.show = None;
                    return Ok(object(json!({ "move": { "type": "exit" }, "slide": null })));
                }
            }
            .map_err(|e| wire(&e))?;
            standing(show, deck, done)
        })?;
        self.tell("show", fields);
        Ok(())
    }

    fn window_slide(&mut self) -> Option<SlideId> {
        let asked = self.editor_slide;
        self.session(|session| {
            let mut slides = session.edit.deck().slides().map(|s| s.id);
            Ok(match asked {
                Some(wanted) => slides.find(|&id| id == wanted),
                None => slides.next(),
            })
        })
        .ok()
        .flatten()
    }

    fn keep_changes(&mut self, error: &VbaError) -> bool {
        let answer = self.ask(json!({ "type": "keep", "error": failure(error) }));
        // Kept where not said: the user can still undo the one step.
        answer["keep"].as_bool().unwrap_or(true)
    }
}

/// A run's failure as the app shows it.
fn failure(error: &VbaError) -> Value {
    let (kind, module, line) = match error {
        VbaError::Project { .. } => ("project", None, None),
        VbaError::Syntax { module, line, .. } => ("syntax", Some(module), Some(*line)),
        VbaError::Runtime { module, line, .. } => ("runtime", Some(module), Some(*line)),
        VbaError::Refused { module, line, .. } => ("refused", Some(module), Some(*line)),
        VbaError::Start { .. } => ("start", None, None),
        VbaError::Stopped => ("stopped", None, None),
        VbaError::NoSuchMacro { .. } => ("noSuchMacro", None, None),
    };
    let number = match error {
        VbaError::Runtime { number, .. } => Some(*number),
        _ => None,
    };
    let name = match error {
        VbaError::Refused { name, .. } | VbaError::NoSuchMacro { name } => Some(name),
        _ => None,
    };
    json!({
        "kind": kind,
        "module": module,
        "line": line,
        "number": number,
        "name": name,
        "message": error.to_string(),
    })
}

impl Engine {
    fn project(&self, handle: i64) -> Result<Option<Project>, WireError> {
        let bytes = self.sessions.with(handle, |session| {
            session.edit.deck().macro_project().map_err(|e| wire(&e))
        })?;
        bytes
            .map(|bytes| Project::read(bytes, &Limits::default()))
            .transpose()
            .map_err(|e| WireError::new("MacroProject", e.to_string()))
    }

    /// The deck's macro project: its `modules` with their source, the
    /// `macros` that can be run, the `notices` to show before running one,
    /// and `problem` where the project cannot be parsed. All are empty for a
    /// deck with none. Nothing is run.
    pub fn macros(&self, request: HandleRequest) -> Result<Fields, WireError> {
        let Some(project) = self.project(request.handle)? else {
            return Ok(object(json!({
                "modules": [],
                "macros": [],
                "notices": [],
                "problem": null,
            })));
        };
        let modules: Vec<Value> = project
            .modules
            .iter()
            .map(|m| {
                let kind = match m.kind {
                    ModuleKind::Standard => "standard",
                    ModuleKind::Class => "class",
                    ModuleKind::Document => "document",
                };
                json!({ "name": m.name, "kind": kind, "source": m.source })
            })
            .collect();
        let notices: Vec<Value> = inspect(&project)
            .into_iter()
            .map(|n| {
                let kind = match n.kind {
                    NoticeKind::Automatic => "automatic",
                    NoticeKind::Refused => "refused",
                    NoticeKind::HiddenText => "hiddenText",
                    NoticeKind::Unreadable => "unreadable",
                };
                json!({ "kind": kind, "module": n.module, "line": n.line, "name": n.name })
            })
            .collect();
        let (list, problem) = match macros(&project) {
            Ok(list) => (list, None),
            Err(error) => (Vec::new(), Some(failure(&error))),
        };
        let list: Vec<Value> = list
            .into_iter()
            .map(|m| json!({ "name": m.name, "takesShape": m.takes_shape }))
            .collect();
        Ok(object(json!({
            "modules": modules,
            "macros": list,
            "notices": notices,
            "problem": problem,
        })))
    }

    /// Runs a macro the user chose, and returns when it ends: `error` where it
    /// failed (as the `keep` event gives it), `kept` whether what it changed
    /// stays, then `modified`, `undo` and `redo` as `slides_edit` answers;
    /// what to draw again has come in `changed` events. While it runs, the
    /// deck takes no other edit, undo or redo.
    pub fn run_macro(
        &self,
        request: RunMacroRequest,
        screen: &mut dyn MacroScreen,
    ) -> Result<Fields, WireError> {
        let handle = request.handle;
        let project = self
            .project(handle)?
            .ok_or_else(|| WireError::new("NoMacros", "the deck has no macros"))?;
        let control = Arc::new(Control::new());
        {
            let mut running = self.running();
            if running.contains_key(&handle) {
                return Err(busy());
            }
            running.insert(handle, control.clone());
        }
        // A macro that prints faster than the screen takes waits for it: what
        // is queued is outside its memory limit.
        let (sender, events) = sync_channel::<Sent>(QUEUED_EVENTS);
        let desk = EngineDesk {
            engine: self,
            handle,
            screen: sender,
            control: control.clone(),
            editor_slide: request.slide.map(SlideId),
            pending: Changed::default(),
        };
        let clicked = request.shape.map(|s| (SlideId(s.slide), s.shape));
        let ran = std::thread::scope(|scope| {
            let worker = scope.spawn(move || {
                let mut desk = desk;
                let outcome = run_on_deck(&project, &request.name, clicked, &mut desk, &control);
                desk.flush();
                outcome
            });
            // Ends when the run drops its end.
            for (event, reply) in events {
                let answer = screen.exchange(event);
                if let Some(reply) = reply {
                    // The macro's thread waits for this answer.
                    let _ = reply.send(answer);
                }
            }
            worker.join()
        });
        // Freed before a panic goes on, or the deck would stay busy.
        self.running().remove(&handle);
        let ran = ran.unwrap_or_else(|panic| std::panic::resume_unwind(panic));
        let outcome = ran.map_err(|e| WireError::new("Macro", format!("{e:?}")))?;
        let mut fields = self
            .sessions
            .with(handle, |session| changed(session, &Changed::default()))?;
        fields.insert(
            "error".to_owned(),
            json!(outcome.result.as_ref().err().map(failure)),
        );
        fields.insert("kept".to_owned(), json!(outcome.kept));
        Ok(fields)
    }

    /// Stops the macro running on the deck, at its next statement. A box it is
    /// waiting on still has to be answered.
    pub fn stop_macro(&self, request: HandleRequest) -> Fields {
        let running = self.running();
        let control = running.get(&request.handle);
        if let Some(control) = control {
            control.stop();
        }
        object(json!({ "stopping": control.is_some() }))
    }

    /// Refused while a macro runs on the deck, whose one step of undo another
    /// change would become part of.
    pub(crate) fn idle(&self, handle: i64) -> Result<(), WireError> {
        if self.running().contains_key(&handle) {
            Err(busy())
        } else {
            Ok(())
        }
    }
}

fn busy() -> WireError {
    WireError::new("MacroRunning", "a macro is running on the deck")
}
