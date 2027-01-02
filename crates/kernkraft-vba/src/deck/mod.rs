// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! The objects a macro in a deck sees (`ActivePresentation`, its slides and
//! their shapes), as PowerPoint names them. Every change goes through the
//! deck's edit session, so a run is one step of undo; nothing here reaches
//! past the open deck, and a member that would stops the macro.

mod args;
mod constants;
mod controls;
mod shapes;
mod show;
mod slides;
mod style;
mod table;
mod text;

use std::panic::{catch_unwind, resume_unwind, AssertUnwindSafe};

use std::collections::HashMap;

pub(crate) use controls::module_slide;

use kernkraft_pptx::{Changed, ControlKind, EditSession, Op, PptxError, SlideId, TextTarget};

use crate::control::Control;
use crate::error::VbaError;
use crate::host::{Host, HostArg, HostError, HostObject, HostValue};
use crate::project::Project;

/// The most objects one run can name. Each is kept until the run ends, so this
/// bounds the memory a macro that walks text a character at a time can take:
/// about 100 MB.
const MOST_OBJECTS: usize = 1_000_000;

/// VBA's "Out of memory".
const OUT_OF_MEMORY: i32 = 7;
/// VBA's "Type mismatch".
const TYPE_MISMATCH: i32 = 13;
/// VBA's "Wrong number of arguments or invalid property assignment".
const WRONG_ARGUMENTS: i32 = 450;
/// The errors PowerPoint raises, as the `HRESULT`s they are: an item that is
/// not there, a value out of range (`E_INVALIDARG`) and any other failure
/// (`E_FAIL`).
const NOT_FOUND: i32 = 0x8004_8240_u32 as i32;
const OUT_OF_RANGE: i32 = 0x8007_0057_u32 as i32;
const FAILED: i32 = 0x8000_4005_u32 as i32;

/// Members that would reach a file, another program or the network, whatever
/// object they are asked of.
pub(crate) const REFUSED_MEMBERS: [&str; 25] = [
    "addmediaobject",
    "addmediaobject2",
    "addoleobject",
    "addpicture",
    "addpicture2",
    "applytemplate",
    "applytemplate2",
    "applytheme",
    "close",
    "export",
    "exportasfixedformat",
    "exportasfixedformat2",
    "filedialog",
    "followhyperlink",
    "insertfromfile",
    "printout",
    "publishslides",
    "quit",
    "save",
    "saveas",
    "savecopyas",
    "savecopyas2",
    "userpicture",
    "usertextured",
    "vbproject",
];

/// Where a macro moves a running show.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Navigate {
    To(SlideId),
    Next,
    Previous,
    First,
    Last,
    Exit,
}

/// Where a running show stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ShowStand {
    /// The slide on screen, `None` on the black screen after the last.
    pub slide: Option<SlideId>,
    /// The place of that slide in the show, from 1.
    pub position: usize,
}

/// What a macro needs from whoever runs it: the open deck, the screen and the
/// user. It is called from the thread the macro runs on.
pub trait Desk: Send {
    /// Runs `body` on the deck, which is held only while `body` runs, so
    /// that it can be drawn while the macro runs or waits for an answer.
    fn with_deck<R>(&mut self, body: impl FnOnce(&mut EditSession) -> R) -> Result<R, HostError>;

    /// Told what a change made differ, so that it is drawn again.
    fn changed(&mut self, changed: &Changed);

    /// The presentation's file name.
    fn file_name(&mut self) -> String;

    /// The local date and time as a VBA date serial.
    fn now(&mut self) -> f64;

    /// Shows a message and answers the button pressed (`vbOK` and so on).
    fn message_box(&mut self, prompt: &str, buttons: i32, title: &str) -> Result<i32, HostError>;

    /// Asks for text; a cancelled box answers the empty string.
    fn input_box(&mut self, prompt: &str, title: &str, default: &str) -> Result<String, HostError>;

    /// The system's short date pattern, as [`Host::short_date`].
    fn short_date(&mut self) -> String {
        "M/d/yyyy".to_owned()
    }

    fn debug_print(&mut self, _line: &str) {}

    fn do_events(&mut self) {}

    /// The slide show on screen, `None` when there is none.
    fn show(&mut self) -> Option<ShowStand>;

    /// Moves the running show.
    fn navigate(&mut self, to: Navigate) -> Result<(), HostError>;

    /// The slide the editor shows.
    fn window_slide(&mut self) -> Option<SlideId>;

    /// Asked when a macro that changed the deck fails: whether what it did
    /// stays.
    fn keep_changes(&mut self, error: &VbaError) -> bool;
}

/// How a run on a deck ended.
#[derive(Debug, PartialEq)]
pub struct Outcome {
    pub result: Result<(), VbaError>,
    /// Whether what the macro changed stays in the deck, as one step of undo.
    pub kept: bool,
}

/// Runs the `Sub` of `project` named by `entry` against the deck `desk`
/// holds. `clicked` is the shape whose action started the run, which a `Sub`
/// taking one argument is given. All the run changes is one step of undo;
/// where it fails, the user says whether that step stays.
pub fn run_on_deck<D: Desk>(
    project: &Project,
    entry: &str,
    clicked: Option<(SlideId, u32)>,
    desk: &mut D,
    control: &Control,
) -> Result<Outcome, HostError> {
    let mark = desk.with_deck(EditSession::begin_step)?;
    let mut host = DeckHost::new(desk);
    let arguments: Result<Vec<HostValue>, HostError> = clicked
        .map(|(slide, shape)| host.object(Ref::Shape(slide, shape)))
        .into_iter()
        .collect();
    let result = match arguments {
        Ok(arguments) => {
            let run = catch_unwind(AssertUnwindSafe(|| {
                crate::run_with(project, entry, &arguments, &mut host, control)
            }));
            match run {
                Ok(result) => result,
                Err(panic) => {
                    // The step is closed, so what the run changed can be
                    // undone, before the panic goes on.
                    desk.with_deck(|deck| deck.end_step(mark, "macro"))?;
                    resume_unwind(panic)
                }
            }
        }
        Err(error) => Err(VbaError::Start {
            why: format!("{error:?}"),
        }),
    };
    let changed = host.changed;
    let kept = match &result {
        Ok(()) => true,
        Err(error) => !changed || desk.keep_changes(error),
    };
    if kept {
        desk.with_deck(|deck| deck.end_step(mark, "macro"))?;
    } else {
        let back = desk.with_deck(|deck| deck.cancel_step(mark))?;
        desk.changed(&back);
    }
    Ok(Outcome { result, kept })
}

/// A text body: a shape's, or a table cell's.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
struct Place {
    slide: SlideId,
    shape: u32,
    /// Row and column, from 0.
    cell: Option<(usize, usize)>,
}

impl Place {
    fn target(self) -> TextTarget {
        TextTarget {
            slide: self.slide,
            shape: self.shape,
            cell: self.cell,
        }
    }
}

/// A stretch of a body's text, as `TextRange` names it. Numbers are from 1;
/// characters are UTF-16 units of the whole text, a paragraph mark being one.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum Span {
    Whole,
    Paragraphs { first: usize, count: usize },
    Characters { start: usize, length: usize },
}

/// Whose colour a `ColorFormat` is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum Painted {
    Text(Place, Span),
    Fill(Place, Layer),
    Line(Place),
}

/// The colour in front, or the one behind a pattern or a gradient.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum Layer {
    Fore,
    Back,
}

/// What a host object stands for. A shape's place is its slide and id, a
/// cell's its `Place`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum Ref {
    Application,
    Presentations,
    Presentation,
    PageSetup,
    Window,
    WindowView,
    ShowWindows,
    ShowWindow,
    ShowView,
    Slides,
    Slide(SlideId),
    Transition(SlideId),
    Shapes(SlideId),
    Placeholders(SlideId),
    Shape(SlideId, u32),
    Frame(Place),
    Range(Place, Span),
    Font(Place, Span),
    Paragraph(Place, Span),
    Colour(Painted),
    Fill(Place),
    Line(Place),
    Table(SlideId, u32),
    Rows(SlideId, u32),
    Columns(SlideId, u32),
    Row(SlideId, u32, usize),
    Column(SlideId, u32, usize),
    Cell(Place),
    CellShape(Place),
    Control(SlideId, u32, ControlKind),
}

impl Ref {
    /// What `TypeName` answers, PowerPoint's own name for the object.
    fn class(self) -> &'static str {
        match self {
            Ref::Application => "Application",
            Ref::Presentations => "Presentations",
            Ref::Presentation => "Presentation",
            Ref::PageSetup => "PageSetup",
            Ref::Window => "DocumentWindow",
            Ref::WindowView => "View",
            Ref::ShowWindows => "SlideShowWindows",
            Ref::ShowWindow => "SlideShowWindow",
            Ref::ShowView => "SlideShowView",
            Ref::Slides => "Slides",
            Ref::Slide(_) => "Slide",
            Ref::Transition(_) => "SlideShowTransition",
            Ref::Shapes(_) => "Shapes",
            Ref::Placeholders(_) => "Placeholders",
            Ref::Shape(..) | Ref::CellShape(_) => "Shape",
            Ref::Frame(_) => "TextFrame",
            Ref::Range(..) => "TextRange",
            Ref::Font(..) => "Font",
            Ref::Paragraph(..) => "ParagraphFormat",
            Ref::Colour(_) => "ColorFormat",
            Ref::Fill(_) => "FillFormat",
            Ref::Line(_) => "LineFormat",
            Ref::Table(..) => "Table",
            Ref::Rows(..) => "Rows",
            Ref::Columns(..) => "Columns",
            Ref::Row(..) => "Row",
            Ref::Column(..) => "Column",
            Ref::Cell(_) => "Cell",
            Ref::Control(_, _, ControlKind::Label) => "Label",
            Ref::Control(_, _, ControlKind::TextBox) => "TextBox",
            Ref::Control(_, _, ControlKind::CommandButton) => "CommandButton",
        }
    }
}

/// The host a run on a deck sees.
struct DeckHost<'d, D: Desk> {
    desk: &'d mut D,
    /// The objects named so far; an object's id is its place here, from 1.
    objects: Vec<Ref>,
    ids: HashMap<Ref, u64>,
    /// Whether the run has changed the deck.
    changed: bool,
}

/// A failure of the deck as the run-time error PowerPoint raises.
fn fault(error: PptxError) -> HostError {
    let number = match error {
        PptxError::NoShape(_) | PptxError::NoSlide(_) => NOT_FOUND,
        PptxError::BadValue(_) | PptxError::BadPosition => OUT_OF_RANGE,
        _ => FAILED,
    };
    HostError::Runtime {
        number,
        description: error.to_string(),
    }
}

fn error(number: i32, description: impl Into<String>) -> HostError {
    HostError::Runtime {
        number,
        description: description.into(),
    }
}

fn not_found(what: impl std::fmt::Display) -> HostError {
    error(NOT_FOUND, format!("Item {what} is not in the collection"))
}

fn out_of_range(what: impl std::fmt::Display) -> HostError {
    error(OUT_OF_RANGE, format!("{what} is out of range"))
}

impl<'d, D: Desk> DeckHost<'d, D> {
    fn new(desk: &'d mut D) -> Self {
        Self {
            desk,
            objects: Vec::new(),
            ids: HashMap::new(),
            changed: false,
        }
    }

    /// The host object standing for `what`; the same one each time, so that
    /// `Is` holds between them.
    fn object(&mut self, what: Ref) -> Result<HostValue, HostError> {
        let id = match self.ids.get(&what) {
            Some(&id) => id,
            None => {
                if self.objects.len() >= MOST_OBJECTS {
                    return Err(error(OUT_OF_MEMORY, "Out of memory"));
                }
                self.objects.push(what);
                let id = self.objects.len() as u64;
                self.ids.insert(what, id);
                id
            }
        };
        Ok(HostValue::Object(HostObject {
            id,
            class: what.class(),
        }))
    }

    fn lookup(&self, object: HostObject) -> Result<Ref, HostError> {
        usize::try_from(object.id)
            .ok()
            .and_then(|id| id.checked_sub(1))
            .and_then(|at| self.objects.get(at))
            .copied()
            .ok_or_else(HostError::no_member)
    }

    /// Reads the deck.
    fn read<R>(
        &mut self,
        body: impl FnOnce(&mut EditSession) -> Result<R, PptxError>,
    ) -> Result<R, HostError> {
        self.desk.with_deck(body)?.map_err(fault)
    }

    /// Changes the deck, and tells the desk what to draw again.
    fn apply(&mut self, op: Op) -> Result<Changed, HostError> {
        let changed = self.read(|deck| deck.apply(op))?;
        if changed != Changed::default() {
            self.changed = true;
            self.desk.changed(&changed);
        }
        Ok(changed)
    }

    /// A member that gives a collection, or with arguments an item of it.
    fn collection(&mut self, what: Ref, args: &[HostArg]) -> Result<HostValue, HostError> {
        if args.is_empty() {
            return self.object(what);
        }
        self.member(what, "item", args)
    }

    fn member(
        &mut self,
        what: Ref,
        member: &str,
        args: &[HostArg],
    ) -> Result<HostValue, HostError> {
        match what {
            Ref::Application | Ref::Presentations | Ref::Presentation => {
                self.application_member(what, member, args)
            }
            Ref::PageSetup | Ref::Slides | Ref::Slide(_) | Ref::Transition(_) => {
                self.slide_member(what, member, args)
            }
            Ref::Window | Ref::WindowView | Ref::ShowWindows | Ref::ShowWindow | Ref::ShowView => {
                self.show_member(what, member, args)
            }
            Ref::Shapes(slide) => self.shapes_member(slide, member, args),
            Ref::Placeholders(slide) => self.placeholders_member(slide, member, args),
            Ref::Shape(slide, shape) => self.shape_member(slide, shape, member, args),
            Ref::Frame(place) => self.frame_member(place, member, args),
            Ref::Range(place, span) => self.range_member(place, span, member, args),
            Ref::Font(place, span) => self.font_member(place, span, member),
            Ref::Paragraph(place, span) => self.paragraph_member(place, span, member),
            Ref::Colour(painted) => self.colour_member(painted, member),
            Ref::Fill(place) => self.fill_member(place, member, args),
            Ref::Line(place) => self.line_member(place, member),
            Ref::Table(..)
            | Ref::Rows(..)
            | Ref::Columns(..)
            | Ref::Row(..)
            | Ref::Column(..)
            | Ref::Cell(_)
            | Ref::CellShape(_) => self.table_member(what, member, args),
            Ref::Control(slide, shape, _) => self.control_member(slide, shape, member),
        }
    }

    fn assign(&mut self, what: Ref, member: &str, value: HostValue) -> Result<(), HostError> {
        match what {
            Ref::Transition(slide) => self.set_transition(slide, member, value),
            Ref::Shape(slide, shape) => self.set_shape(slide, shape, member, value),
            Ref::Frame(place) => match member {
                "textrange" => self.set_range(place, Span::Whole, "", value),
                _ => Err(HostError::no_member()),
            },
            Ref::Range(place, span) => self.set_range(place, span, member, value),
            Ref::Font(place, span) => self.set_font(place, span, member, value),
            Ref::Paragraph(place, span) => self.set_paragraph(place, span, member, value),
            Ref::Colour(painted) => self.set_colour(painted, member, value),
            Ref::Fill(place) => self.set_fill(place, member, value),
            Ref::Line(place) => self.set_line(place, member, value),
            Ref::Row(..) | Ref::Column(..) => self.set_table(what, member, value),
            // `Me.Label1 = "x"` in a slide's module.
            Ref::Slide(slide) => {
                let control = self.control_named(slide, member)?;
                let Some(HostValue::Object(object)) = control else {
                    return Err(HostError::no_member());
                };
                let control = self.lookup(object)?;
                self.assign(control, "", value)
            }
            Ref::Control(slide, shape, kind) => self.set_control(slide, shape, kind, member, value),
            _ => Err(HostError::no_member()),
        }
    }
}

/// A member's name as this module matches it, refused where it reaches past
/// the deck.
fn member_name(member: &str) -> Result<String, HostError> {
    let lower = member.to_ascii_lowercase();
    if REFUSED_MEMBERS.contains(&lower.as_str()) {
        return Err(HostError::Refused(member.to_owned()));
    }
    Ok(lower)
}

impl<D: Desk> Host for DeckHost<'_, D> {
    fn now(&mut self) -> f64 {
        self.desk.now()
    }

    fn message_box(&mut self, prompt: &str, buttons: i32, title: &str) -> Result<i32, HostError> {
        self.desk.message_box(prompt, buttons, title)
    }

    fn input_box(&mut self, prompt: &str, title: &str, default: &str) -> Result<String, HostError> {
        self.desk.input_box(prompt, title, default)
    }

    fn debug_print(&mut self, line: &str) {
        self.desk.debug_print(line);
    }

    fn do_events(&mut self) {
        self.desk.do_events();
    }

    fn short_date(&mut self) -> String {
        self.desk.short_date()
    }

    fn global(&mut self, name: &str) -> Option<HostValue> {
        let name = name.to_ascii_lowercase();
        let what = match name.as_str() {
            "application" => Ref::Application,
            "presentations" => Ref::Presentations,
            "activepresentation" => Ref::Presentation,
            "activewindow" => Ref::Window,
            "slideshowwindows" => Ref::ShowWindows,
            // `Me` in a slide's own module.
            _ => match controls::module_slide(&name) {
                Some(slide) if self.slide_ids().ok()?.contains(&slide) => Ref::Slide(slide),
                _ => return constants::value(&name).map(HostValue::Long),
            },
        };
        // A run names a handful of these, far below the most there can be.
        self.object(what).ok()
    }

    fn document_member(&mut self, module: &str, name: &str) -> Option<HostValue> {
        let slide = controls::module_slide(module)?;
        // A name that cannot be looked up is left to the rest of the run.
        self.control_named(slide, name).ok().flatten()
    }

    fn get(
        &mut self,
        object: HostObject,
        member: &str,
        args: &[HostArg],
    ) -> Result<HostValue, HostError> {
        let what = self.lookup(object)?;
        let member = member_name(member)?;
        self.member(what, &member, args)
    }

    fn set(
        &mut self,
        object: HostObject,
        member: &str,
        args: &[HostArg],
        value: HostValue,
        _by_reference: bool,
    ) -> Result<(), HostError> {
        let what = self.lookup(object)?;
        let member = member_name(member)?;
        if !args.is_empty() {
            return Err(HostError::no_member());
        }
        self.assign(what, &member, value)
    }

    fn items(&mut self, object: HostObject) -> Result<Vec<HostValue>, HostError> {
        let what = self.lookup(object)?;
        let count = match what {
            Ref::Slides
            | Ref::Shapes(_)
            | Ref::Placeholders(_)
            | Ref::Rows(..)
            | Ref::Columns(..)
            | Ref::ShowWindows => self.member(what, "count", &[])?,
            _ => return Err(HostError::no_member()),
        };
        let count = args::integer(&count)?;
        (1..=count)
            .map(|at| {
                let at = HostArg {
                    name: None,
                    value: HostValue::Long(at),
                };
                self.member(what, "item", &[at])
            })
            .collect()
    }
}
