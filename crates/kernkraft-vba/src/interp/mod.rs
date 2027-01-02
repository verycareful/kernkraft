// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Running a compiled project (MS-VBAL section 4.2 and section 5).

mod call;
mod eval;
mod place;

use std::cell::RefCell;
use std::cmp::Ordering;
use std::collections::HashMap;
use std::rc::{Rc, Weak};

use crate::ast::{Argument, AssignKind, BinaryOp, CaseClause, Expr, PrintItem};
use crate::coerce::{self, Env};
use crate::control::Control;
use crate::error::VbaError;
use crate::fault::{self, Fault, Result};
use crate::host::{Host, HostValue};
use crate::ops;
use crate::program::{Op, OpKind, Program};
use crate::value::{Collection, Instance, Meter, Object, Released, Slot, Type, Value};

pub(crate) use eval::Base;
pub(crate) use place::Place;

/// The width of a `Debug.Print` zone.
const PRINT_ZONE: usize = 14;
/// The most `On n GoTo` takes.
const MAX_BRANCH: i64 = 255;
/// `Err.Raise` and `Error` take numbers up to this.
const MAX_ERROR: i64 = 65_535;

/// The `Err` object.
#[derive(Debug, Clone, Default)]
pub(crate) struct ErrState {
    pub number: i32,
    pub description: String,
    pub source: String,
}

#[derive(Debug, Clone, Copy)]
enum Handler {
    None,
    ResumeNext,
    GoTo(usize),
}

#[derive(Debug)]
enum With {
    /// A record variable, changed in place.
    Place(Place),
    Value(Value),
}

#[derive(Debug)]
enum Items {
    Values(Vec<Value>),
    /// Read as it stands at each step.
    Collection(Rc<RefCell<Collection>>),
}

#[derive(Debug)]
enum Block {
    Idle,
    For { limit: Value, step: Value },
    Each { items: Items, at: usize },
    Select(Value),
    With(With),
}

/// One procedure call.
#[derive(Debug)]
pub(crate) struct Frame {
    pub module: usize,
    pub procedure: Option<usize>,
    /// The instance whose method this is.
    pub me: Option<Rc<Instance>>,
    pub vars: HashMap<String, Place>,
    blocks: Vec<Block>,
    gosubs: Vec<usize>,
    handler: Handler,
    /// The op whose error is being handled.
    handling: Option<usize>,
}

impl Frame {
    pub fn new(module: usize, procedure: Option<usize>, me: Option<Rc<Instance>>) -> Self {
        Self {
            module,
            procedure,
            me,
            vars: HashMap::new(),
            blocks: Vec::new(),
            gosubs: Vec::new(),
            handler: Handler::None,
            handling: None,
        }
    }
}

enum Flow {
    Next,
    Jump(usize),
    Leave,
}

pub(crate) struct Interpreter<'p, 'h> {
    pub program: &'p Program,
    pub host: &'h mut dyn Host,
    control: &'p Control,
    pub env: Env,
    /// The variables of each module that is not a class.
    globals: Vec<HashMap<String, Slot>>,
    /// `Static` variables of each procedure that has run.
    statics: HashMap<(usize, usize), HashMap<String, Slot>>,
    /// Constants worked out so far; `None` while one is being worked out.
    constants: HashMap<(usize, Option<usize>, String), Option<Value>>,
    pub err: ErrState,
    depth: usize,
    /// Where the stack stood when the run began, and how much of it the run
    /// may use.
    stack_base: usize,
    max_stack: usize,
    /// The state of `Rnd`.
    pub random: u32,
    released: Released,
    /// `Class_Terminate` is being run.
    pub terminating: bool,
    /// Every instance made, so that cycles are broken at the end.
    instances: Vec<Weak<Instance>>,
}

/// Where this function's frame lies, as a measure of the stack in use.
#[inline(never)]
fn stack_position() -> usize {
    let mark = 0u8;
    std::hint::black_box(&mark) as *const u8 as usize
}

impl<'p, 'h> Interpreter<'p, 'h> {
    pub fn new(
        program: &'p Program,
        host: &'h mut dyn Host,
        control: &'p Control,
        max_stack: usize,
    ) -> Self {
        let env = Env {
            meter: Meter::default(),
            short_date: host.short_date(),
        };
        Self {
            program,
            host,
            control,
            env,
            globals: program.modules.iter().map(|_| HashMap::new()).collect(),
            statics: HashMap::new(),
            constants: HashMap::new(),
            err: ErrState::default(),
            depth: 0,
            stack_base: stack_position(),
            max_stack,
            // VBA's generator starts here.
            random: 0x50000,
            released: Released::default(),
            terminating: false,
            instances: Vec::new(),
        }
    }

    /// How many bytes the macro may still take.
    pub fn room(&self) -> usize {
        self.control.max_memory.saturating_sub(self.env.meter.get())
    }

    /// Refuses a value of about `bytes` before it is built.
    pub fn reserve(&self, bytes: usize) -> Result<()> {
        if bytes > self.room() {
            return Err(Fault::new(fault::OUT_OF_MEMORY));
        }
        Ok(())
    }

    pub(crate) fn check(&self) -> Result<()> {
        if self.control.is_stopped() {
            return Err(Fault::Stopped);
        }
        if self.env.meter.get() > self.control.max_memory {
            return Err(Fault::new(fault::OUT_OF_MEMORY));
        }
        Ok(())
    }

    /// Makes every module's variables.
    fn prepare(&mut self) -> Result<()> {
        let program = self.program;
        for (at, module) in program.modules.iter().enumerate() {
            if module.is_class {
                continue;
            }
            let frame = Frame::new(at, None, None);
            for declared in &module.variables {
                let slot = self.new_variable(&frame, declared)?;
                self.globals[at].insert(declared.key.clone(), slot);
            }
        }
        Ok(())
    }

    /// Runs the public `Sub` named by `entry`, given as many of `arguments`
    /// as it takes.
    pub fn run(
        &mut self,
        entry: &str,
        arguments: &[HostValue],
    ) -> std::result::Result<(), VbaError> {
        let wanted = entry.to_lowercase();
        let (module, name) = match wanted.rsplit_once('.') {
            Some((module, name)) => (Some(module), name),
            None => (None, wanted.as_str()),
        };
        let found = self
            .program
            .modules
            .iter()
            .enumerate()
            .filter(|(_, m)| !m.is_class && module.is_none_or(|wanted| m.key == wanted))
            .find_map(|(at, m)| {
                m.procedures
                    .iter()
                    .position(|p| {
                        p.key == name
                            // A control's event handler is private, and is
                            // run by naming its module.
                            && (p.public || module.is_some() && m.is_document)
                            && p.kind == crate::ast::ProcedureKind::Sub
                            && p.parameters
                                .iter()
                                .skip(arguments.len())
                                .all(|q| q.optional || q.param_array)
                    })
                    .map(|p| (at, p))
            });
        let Some((module, procedure)) = found else {
            return Err(VbaError::NoSuchMacro {
                name: entry.to_owned(),
            });
        };
        let result = self
            .prepare()
            .and_then(|()| self.call_entry(module, procedure, arguments))
            .and_then(|_| self.terminate());
        self.clear();
        match result {
            Ok(()) | Err(Fault::End) => Ok(()),
            Err(Fault::Stopped) => Err(VbaError::Stopped),
            Err(Fault::Refused { name, at }) => {
                let (module, line) = at.unwrap_or_default();
                Err(VbaError::Refused { name, module, line })
            }
            Err(Fault::Raise {
                number,
                description,
                at,
                ..
            }) => {
                let (module, line) = at.unwrap_or_default();
                Err(VbaError::Runtime {
                    number,
                    description,
                    module,
                    line,
                })
            }
        }
    }

    /// Lets go of every value, breaking the cycles instances may form.
    fn clear(&mut self) {
        // All are held until every field is empty, so none is let go while
        // another still refers to it.
        let held: Vec<Rc<Instance>> = self
            .instances
            .drain(..)
            .filter_map(|w| w.upgrade())
            .collect();
        for instance in &held {
            for (_, slot) in instance.fields.borrow().iter() {
                let old = std::mem::replace(&mut slot.borrow_mut().value, Value::Empty);
                drop(old);
            }
        }
        self.globals.iter_mut().for_each(HashMap::clear);
        self.statics.clear();
        self.constants.clear();
        self.released.borrow_mut().clear();
    }

    /// The op that follows the statement of the op at `at`.
    fn next_statement(ops: &[Op], at: usize) -> usize {
        let statement = ops[at].statement;
        ops[at..]
            .iter()
            .position(|op| op.statement != statement)
            .map_or(ops.len(), |p| at + p)
    }

    /// The first op of the statement of the op at `at`.
    fn statement_start(ops: &[Op], at: usize) -> usize {
        let statement = ops[at].statement;
        ops[..at]
            .iter()
            .rposition(|op| op.statement != statement)
            .map_or(0, |p| p + 1)
    }

    /// Takes a fault to the procedure's handler, if it has one.
    fn handle(&mut self, frame: &mut Frame, ops: &[Op], at: usize, fault: Fault) -> Result<usize> {
        let module = &self.program.modules[frame.module].name;
        let fault = fault.locate(module, ops[at].line);
        let Fault::Raise {
            number,
            ref description,
            ref source,
            ..
        } = fault
        else {
            return Err(fault);
        };
        // An error inside a handler goes to the caller.
        if frame.handling.is_some() {
            return Err(fault);
        }
        let to = match frame.handler {
            Handler::None => return Err(fault),
            Handler::ResumeNext => Self::next_statement(ops, at),
            Handler::GoTo(to) => {
                frame.handling = Some(at);
                to
            }
        };
        self.err = ErrState {
            number,
            description: description.clone(),
            source: source.clone(),
        };
        Ok(to)
    }

    pub(crate) fn execute(
        &mut self,
        frame: &mut Frame,
        ops: &'p [Op],
        blocks: usize,
    ) -> Result<()> {
        frame.blocks = std::iter::repeat_with(|| Block::Idle)
            .take(blocks)
            .collect();
        let mut at = 0;
        while at < ops.len() {
            let step = self
                .check()
                .and_then(|()| self.step(frame, ops, at))
                .and_then(|flow| self.terminate().map(|()| flow));
            at = match step {
                Ok(Flow::Next) => at + 1,
                Ok(Flow::Jump(to)) => to,
                Ok(Flow::Leave) => break,
                Err(fault) => self.handle(frame, ops, at, fault)?,
            };
        }
        // Leaving a handler by the end of the procedure clears the error.
        if frame.handling.is_some() {
            self.err = ErrState::default();
        }
        Ok(())
    }

    /// Whether `value` passes a `Case` clause against the subject.
    fn case_holds(
        &mut self,
        frame: &mut Frame,
        subject: &Value,
        clause: &CaseClause,
    ) -> Result<bool> {
        let compare = |me: &mut Self, frame: &mut Frame, op: BinaryOp, e: &Expr| -> Result<bool> {
            let value = me.value(frame, e)?;
            let ignore = me.program.modules[frame.module].compare_text;
            let ordering = ops::order(subject, &value, &me.env, (&|| false, &|| false), ignore)?;
            Ok(ordering.is_some_and(|o: Ordering| ops::satisfies(op, o)))
        };
        Ok(match clause {
            CaseClause::Value(e) => compare(self, frame, BinaryOp::Equal, e)?,
            CaseClause::Range(low, high) => {
                compare(self, frame, BinaryOp::GreaterOrEqual, low)?
                    && compare(self, frame, BinaryOp::LessOrEqual, high)?
            }
            CaseClause::Is(op, e) => compare(self, frame, *op, e)?,
        })
    }

    /// Adds `For`'s step and says whether the loop goes on.
    fn for_goes_on(&mut self, value: &Value, limit: &Value, step: &Value) -> Result<bool> {
        let typed: &dyn Fn() -> bool = &|| false;
        let backwards = ops::order(step, &Value::Integer(0), &self.env, (typed, typed), false)?
            == Some(Ordering::Less);
        let ordering = ops::order(value, limit, &self.env, (typed, typed), false)?;
        Ok(ordering.is_some_and(|o| {
            o != if backwards {
                Ordering::Less
            } else {
                Ordering::Greater
            }
        }))
    }

    fn print(&mut self, frame: &mut Frame, items: &[PrintItem]) -> Result<()> {
        let mut line = String::new();
        // The characters of `line`, counted up to the byte `counted`: counting
        // the whole line at every comma takes the square of their number.
        let (mut width, mut counted) = (0, 0);
        for item in items {
            match item {
                PrintItem::Value(expr) => {
                    let value = self.value(frame, expr)?;
                    // Numbers print with a place for the sign and a space.
                    match value {
                        Value::Null => line.push_str("Null"),
                        Value::String(s) => line.push_str(&s.to_text()),
                        v if v.is_numeric_kind()
                            && !matches!(v, Value::Boolean(_) | Value::Date(_)) =>
                        {
                            let text = coerce::to_string(&v, &self.env)?;
                            if !text.starts_with('-') {
                                line.push(' ');
                            }
                            line.push_str(&text);
                            line.push(' ');
                        }
                        v => line.push_str(&coerce::to_string(&v, &self.env)?),
                    }
                    self.reserve(line.len())?;
                }
                PrintItem::Zone => {
                    width += line[counted..].chars().count();
                    let blanks = PRINT_ZONE - width % PRINT_ZONE;
                    line.extend(std::iter::repeat_n(' ', blanks));
                    width += blanks;
                    counted = line.len();
                    self.reserve(line.len())?;
                }
                PrintItem::Join => {}
            }
        }
        self.host.debug_print(&line);
        Ok(())
    }

    fn step(&mut self, frame: &mut Frame, ops: &'p [Op], at: usize) -> Result<Flow> {
        match &ops[at].kind {
            OpKind::Assign {
                kind,
                target,
                value,
            } => self.assignment(frame, *kind, target, value)?,
            OpKind::Call { target, arguments } => self.call_statement(frame, target, arguments)?,
            OpKind::DebugPrint(items) => self.print(frame, items)?,
            // A failed assertion stops as `Stop` does.
            OpKind::DebugAssert(condition) => {
                if !self.truth(frame, condition)? {
                    return Err(Fault::End);
                }
            }
            OpKind::ReDim { preserve, targets } => {
                for (target, dimensions, ty) in targets {
                    self.redim(frame, target, dimensions, ty.as_ref(), *preserve)?;
                }
            }
            OpKind::Erase(targets) => {
                for target in targets {
                    self.erase(frame, target)?;
                }
            }
            OpKind::Mid {
                target,
                start,
                length,
                value,
            } => self.mid(frame, target, start, length.as_ref(), value)?,
            OpKind::Test {
                condition,
                negated,
                otherwise,
            } => {
                if self.truth(frame, condition)? == *negated {
                    return Ok(Flow::Jump(*otherwise));
                }
            }
            OpKind::Jump(to) => return Ok(Flow::Jump(*to)),
            OpKind::ForStart {
                number,
                variable,
                from,
                to,
                step,
                exit,
            } => {
                let from = self.value(frame, from)?;
                let limit = self.value(frame, to)?;
                let step = match step {
                    Some(e) => self.value(frame, e)?,
                    None => Value::Integer(1),
                };
                let number_of = |me: &mut Self, v: Value| -> Result<Value> {
                    match v {
                        Value::String(_) => Ok(Value::Double(coerce::to_f64(&v, &me.env)?)),
                        v => Ok(v),
                    }
                };
                let limit = number_of(self, limit)?;
                let step = number_of(self, step)?;
                self.assign(frame, AssignKind::Let, variable, from)?;
                let value = self.value(frame, variable)?;
                let goes_on = self.for_goes_on(&value, &limit, &step)?;
                frame.blocks[*number] = Block::For { limit, step };
                if !goes_on {
                    return Ok(Flow::Jump(*exit));
                }
            }
            OpKind::ForNext {
                number,
                variable,
                top,
            } => {
                let Block::For { limit, step } = &frame.blocks[*number] else {
                    return Err(Fault::new(fault::FOR_NOT_STARTED));
                };
                let (limit, step) = (limit.clone(), step.clone());
                let value = self.value(frame, variable)?;
                let typed = self.is_variant(frame, variable);
                let room = self.room();
                let value = ops::binary(BinaryOp::Add, &value, &step, &self.env, room, &|| typed)?;
                self.assign(frame, AssignKind::Let, variable, value.clone())?;
                if self.for_goes_on(&value, &limit, &step)? {
                    return Ok(Flow::Jump(*top));
                }
            }
            OpKind::EachStart {
                number,
                variable,
                collection,
                exit,
            } => {
                let items = match self.eval(frame, collection)? {
                    Value::Array(array) => Items::Values(array.data.clone()),
                    Value::Object(Some(Object::Collection(c))) => Items::Collection(c),
                    Value::Object(Some(Object::Host(o))) => {
                        let items = self.host.items(o)?;
                        Items::Values(items.into_iter().map(|v| self.value_of_host(v)).collect())
                    }
                    Value::Object(None) => return Err(Fault::new(fault::NOT_SET)),
                    Value::Object(Some(_)) => return Err(Fault::new(fault::NO_MEMBER)),
                    _ => return Err(Fault::new(fault::NOT_A_COLLECTION)),
                };
                frame.blocks[*number] = Block::Each { items, at: 0 };
                if !self.each(frame, *number, variable)? {
                    return Ok(Flow::Jump(*exit));
                }
            }
            OpKind::EachNext {
                number,
                variable,
                top,
            } => {
                let Block::Each { at, .. } = &mut frame.blocks[*number] else {
                    return Err(Fault::new(fault::FOR_NOT_STARTED));
                };
                *at += 1;
                if self.each(frame, *number, variable)? {
                    return Ok(Flow::Jump(*top));
                }
            }
            OpKind::SelectStart { number, subject } => {
                let value = self.value(frame, subject)?;
                frame.blocks[*number] = Block::Select(value);
            }
            OpKind::Case {
                number,
                clauses,
                otherwise,
            } => {
                let Block::Select(subject) = &frame.blocks[*number] else {
                    return Err(Fault::new(fault::BAD_CALL));
                };
                let subject = subject.clone();
                let mut holds = false;
                for clause in clauses {
                    if self.case_holds(frame, &subject, clause)? {
                        holds = true;
                        break;
                    }
                }
                if !holds {
                    return Ok(Flow::Jump(*otherwise));
                }
            }
            OpKind::WithStart { number, object } => {
                let base = self.base(frame, object)?;
                let with = match base {
                    Base::Place(place)
                        if self.look(&place, |v| matches!(v, Value::Record(_)))? =>
                    {
                        With::Place(place)
                    }
                    Base::Place(place) => {
                        let value = self.read(&place)?;
                        self.with_value(Some(value))?
                    }
                    Base::Value(value) => self.with_value(Some(value))?,
                    _ => self.with_value(None)?,
                };
                frame.blocks[*number] = Block::With(with);
            }
            OpKind::WithEnd(number) => frame.blocks[*number] = Block::Idle,
            OpKind::GoSub(to) => {
                if frame.gosubs.len() >= self.control.max_depth {
                    return Err(Fault::new(fault::OUT_OF_STACK));
                }
                frame.gosubs.push(at + 1);
                return Ok(Flow::Jump(*to));
            }
            OpKind::Return => {
                let Some(back) = frame.gosubs.pop() else {
                    return Err(Fault::new(fault::RETURN_WITHOUT_GOSUB));
                };
                return Ok(Flow::Jump(back));
            }
            OpKind::OnBranch {
                selector,
                targets,
                gosub,
            } => {
                let value = self.value(frame, selector)?;
                let n = coerce::to_i64(&value, &self.env)?;
                if !(0..=MAX_BRANCH).contains(&n) {
                    return Err(Fault::new(fault::BAD_CALL));
                }
                let target = usize::try_from(n - 1).ok().and_then(|i| targets.get(i));
                if let Some(&to) = target {
                    if *gosub {
                        if frame.gosubs.len() >= self.control.max_depth {
                            return Err(Fault::new(fault::OUT_OF_STACK));
                        }
                        frame.gosubs.push(at + 1);
                    }
                    return Ok(Flow::Jump(to));
                }
            }
            // Each `On Error` also clears `Err`.
            OpKind::OnErrorGoTo(to) => {
                frame.handler = Handler::GoTo(*to);
                self.err = ErrState::default();
            }
            OpKind::OnErrorResumeNext => {
                frame.handler = Handler::ResumeNext;
                self.err = ErrState::default();
            }
            OpKind::OnErrorOff => {
                frame.handler = Handler::None;
                self.err = ErrState::default();
            }
            OpKind::OnErrorClear => {
                frame.handling = None;
                self.err = ErrState::default();
            }
            OpKind::ResumeRetry | OpKind::ResumeNext | OpKind::ResumeAt(_) => {
                let Some(failed) = frame.handling.take() else {
                    return Err(Fault::new(fault::RESUME_WITHOUT_ERROR));
                };
                self.err = ErrState::default();
                return Ok(Flow::Jump(match &ops[at].kind {
                    OpKind::ResumeAt(to) => *to,
                    OpKind::ResumeNext => Self::next_statement(ops, failed),
                    _ => Self::statement_start(ops, failed),
                }));
            }
            OpKind::ExitProcedure => {
                self.err = ErrState::default();
                return Ok(Flow::Leave);
            }
            OpKind::End | OpKind::Stop => return Err(Fault::End),
            OpKind::Raise(number) => {
                let value = self.value(frame, number)?;
                let n = coerce::to_i64(&value, &self.env)?;
                if !(1..=MAX_ERROR).contains(&n) {
                    return Err(Fault::new(fault::BAD_CALL));
                }
                return Err(Fault::new(n as i32));
            }
            OpKind::RaiseEvent(name, arguments) => self.raise_event(frame, name, arguments)?,
            OpKind::Refused(name) => return Err(Fault::refused(*name)),
        }
        Ok(Flow::Next)
    }

    /// What a `With` holds when its object is not a record variable.
    fn with_value(&self, value: Option<Value>) -> Result<With> {
        match value {
            Some(v @ (Value::Object(Some(_)) | Value::Record(_))) => Ok(With::Value(v)),
            Some(Value::Object(None)) => Err(Fault::new(fault::NOT_SET)),
            _ => Err(Fault::new(fault::OBJECT_REQUIRED)),
        }
    }

    /// Puts the item the `For Each` block is at into its variable; `false`
    /// past the last.
    fn each(&mut self, frame: &mut Frame, number: usize, variable: &Expr) -> Result<bool> {
        let Block::Each { items, at } = &frame.blocks[number] else {
            return Err(Fault::new(fault::FOR_NOT_STARTED));
        };
        let item = match items {
            Items::Values(values) => values.get(*at).cloned(),
            Items::Collection(c) => c.borrow().items.get(*at).map(|(_, v)| v.clone()),
        };
        let Some(item) = item else {
            frame.blocks[number] = Block::Idle;
            return Ok(false);
        };
        let kind = if matches!(item, Value::Object(_)) {
            AssignKind::Set
        } else {
            AssignKind::Let
        };
        self.assign(frame, kind, variable, item)?;
        Ok(true)
    }

    /// Events are not carried to `WithEvents` variables.
    fn raise_event(
        &mut self,
        _frame: &mut Frame,
        _name: &crate::ast::Name,
        _arguments: &[Argument],
    ) -> Result<()> {
        Err(Fault::described(
            fault::NO_MEMBER,
            "Events of class modules are not supported",
        ))
    }

    /// `None` where the record has no such field: a `Variant` may hold a
    /// record of another `Type` than the one a place was made in.
    pub(crate) fn declared_type_of_record(&self, def: usize, field: usize) -> Option<Type> {
        let field = self.program.records.get(def)?.fields.get(field)?;
        Some(match field.dimensions {
            Some(_) => Type::Array(Box::new(field.ty.clone())),
            None => field.ty.clone(),
        })
    }
}
