// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Procedure calls (MS-VBAL section 5.3), instances of class modules, and the
//! built-in `Collection` and `Err` objects.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use super::place::Place;
use super::{stack_position, ErrState, Frame, Interpreter};
use crate::ast::{Argument, Expr, ProcedureKind};
use crate::coerce;
use crate::fault::{self, Fault, Result};
use crate::host::HostValue;
use crate::program::{CompiledParameter, Wanted};
use crate::value::{
    slot, too_deep, Array, Bound, Charge, Collection, Instance, Object, Type, Value,
    MAX_DEPTH_OF_VALUES,
};

/// What a collection item is charged beside its own value.
const ITEM_BYTES: usize = std::mem::size_of::<(Option<String>, Value)>();
/// What an instance is charged beside its variables' values.
const INSTANCE_BYTES: usize = 128;

/// One argument as the call gives it.
enum Given<'a> {
    Missing,
    Expr(&'a Expr),
    /// Passes by value: `ByVal x`, or a value already worked out.
    ByValue(&'a Expr),
    Value(Value),
}

impl Interpreter<'_, '_> {
    pub fn deeper(&mut self) -> Result<()> {
        let used = self.stack_base.abs_diff(stack_position());
        if self.depth >= self.control.max_depth || used >= self.max_stack {
            return Err(Fault::new(fault::OUT_OF_STACK));
        }
        self.depth += 1;
        Ok(())
    }

    pub fn shallower(&mut self) {
        self.depth -= 1;
    }

    /// Calls a procedure with the arguments written at a call in `caller`.
    pub fn call(
        &mut self,
        caller: &mut Frame,
        module: usize,
        procedure: usize,
        me: Option<Rc<Instance>>,
        arguments: &[Argument],
    ) -> Result<Value> {
        let program = self.program;
        let parameters = &program.modules[module].procedures[procedure].parameters;
        let mut positional = Vec::new();
        let mut named = Vec::new();
        for argument in arguments {
            match argument {
                Argument::Missing => positional.push(Given::Missing),
                Argument::Value(e) => positional.push(Given::Expr(e)),
                Argument::ByVal(e) => positional.push(Given::ByValue(e)),
                Argument::Named(name, e) => named.push((name.key.as_str(), e)),
            }
        }
        let spread = parameters.last().is_some_and(|p| p.param_array);
        let fixed = parameters.len() - usize::from(spread);
        if positional.len() > fixed && !spread {
            return Err(Fault::new(fault::WRONG_ARGUMENTS));
        }
        let rest: Vec<Given> = if positional.len() > fixed {
            positional.split_off(fixed)
        } else {
            Vec::new()
        };
        let mut given = positional;
        given.resize_with(fixed, || Given::Missing);
        for (name, expr) in named {
            let at = parameters[..fixed]
                .iter()
                .position(|p| p.key == name)
                .ok_or_else(|| Fault::described(448, "Named argument not found"))?;
            if !matches!(given[at], Given::Missing) {
                return Err(Fault::new(fault::WRONG_ARGUMENTS));
            }
            given[at] = Given::Expr(expr);
        }
        let mut bound = HashMap::new();
        for (parameter, argument) in parameters.iter().zip(given) {
            let place = self.bind(caller, module, parameter, argument)?;
            bound.insert(parameter.key.clone(), place);
        }
        if spread {
            let parameter = &parameters[fixed];
            let mut values = Vec::with_capacity(rest.len());
            for argument in rest {
                values.push(match argument {
                    Given::Missing => Value::Missing,
                    Given::Expr(e) | Given::ByValue(e) => self.eval(caller, e)?,
                    Given::Value(v) => v,
                });
            }
            let array = self.array_of(values, Type::Variant)?;
            bound.insert(
                parameter.key.clone(),
                Place::whole(slot(array, parameter.ty.clone())),
            );
        }
        self.invoke(module, procedure, me, bound)
    }

    /// Calls the procedure a run starts at, giving it what of `arguments` it
    /// takes.
    pub fn call_entry(
        &mut self,
        module: usize,
        procedure: usize,
        arguments: &[HostValue],
    ) -> Result<Value> {
        let program = self.program;
        let parameters = &program.modules[module].procedures[procedure].parameters;
        let given: Vec<Value> = arguments
            .iter()
            .take(parameters.iter().filter(|p| !p.param_array).count())
            .map(|value| self.value_of_host(value.clone()))
            .collect();
        let mut given = given.into_iter();
        let mut caller = Frame::new(module, None, None);
        let mut bound = HashMap::new();
        for parameter in parameters {
            let place = if parameter.param_array {
                let array = self.array_of(Vec::new(), Type::Variant)?;
                Place::whole(slot(array, parameter.ty.clone()))
            } else {
                let value = given.next().map_or(Given::Missing, Given::Value);
                self.bind(&mut caller, module, parameter, value)?
            };
            bound.insert(parameter.key.clone(), place);
        }
        self.invoke(module, procedure, None, bound)
    }

    /// Calls a procedure with values already worked out.
    pub fn call_with_values(
        &mut self,
        module: usize,
        procedure: usize,
        me: Option<Rc<Instance>>,
        values: Vec<Value>,
    ) -> Result<Value> {
        let program = self.program;
        let parameters = &program.modules[module].procedures[procedure].parameters;
        if values.len() != parameters.len() {
            return Err(Fault::new(fault::WRONG_ARGUMENTS));
        }
        let mut caller = Frame::new(module, None, None);
        let mut bound = HashMap::new();
        for (parameter, value) in parameters.iter().zip(values) {
            let place = self.bind(&mut caller, module, parameter, Given::Value(value))?;
            bound.insert(parameter.key.clone(), place);
        }
        self.invoke(module, procedure, me, bound)
    }

    pub fn array_of(&mut self, values: Vec<Value>, elem: Type) -> Result<Value> {
        if values.iter().any(|v| too_deep(v, MAX_DEPTH_OF_VALUES - 1)) {
            return Err(Fault::new(fault::OUT_OF_STACK));
        }
        let mut array = Array::unallocated(elem, &self.env.meter);
        array.bounds = vec![Bound {
            lower: 0,
            len: values.len(),
        }];
        array
            .charge
            .resize(values.len() * std::mem::size_of::<Value>());
        array.data = values;
        Ok(Value::Array(Box::new(array)))
    }

    /// The variable a parameter names: the caller's own for `ByRef`, else a
    /// new one holding the value.
    fn bind(
        &mut self,
        caller: &mut Frame,
        module: usize,
        parameter: &CompiledParameter,
        given: Given<'_>,
    ) -> Result<Place> {
        let ty = &parameter.ty;
        let value = match given {
            Given::Missing => {
                if !parameter.optional {
                    return Err(Fault::new(fault::NOT_OPTIONAL));
                }
                match &parameter.default {
                    Some(e) => {
                        let mut frame = Frame::new(module, None, None);
                        self.value(&mut frame, e)?
                    }
                    None if *ty == Type::Variant => Value::Missing,
                    None => self.default_value(ty)?,
                }
            }
            Given::Expr(expr) if !parameter.by_value => {
                let by_reference = matches!(
                    expr,
                    Expr::Name(_) | Expr::Apply(..) | Expr::Member(..) | Expr::With(_)
                );
                if !by_reference {
                    self.eval(caller, expr)?
                } else {
                    match self.base(caller, expr)? {
                        super::eval::Base::Place(place) => {
                            let held = self.place_type(&place)?;
                            let object = held.is_object() && ty.is_object();
                            if *ty == Type::Variant || *ty == held || object {
                                return Ok(place);
                            }
                            // VBA refuses to compile this.
                            return Err(Fault::described(
                                fault::TYPE_MISMATCH,
                                "ByRef argument type mismatch",
                            ));
                        }
                        super::eval::Base::Value(value) => value,
                        _ => return Err(Fault::new(fault::TYPE_MISMATCH)),
                    }
                }
            }
            Given::Expr(expr) | Given::ByValue(expr) => self.eval(caller, expr)?,
            Given::Value(value) => value,
        };
        // A `Variant` takes an object as it is, and `Missing` too.
        let value = if *ty == Type::Variant {
            value
        } else {
            self.convert(value, ty)?
        };
        Ok(Place::whole(slot(value, ty.clone())))
    }

    fn invoke(
        &mut self,
        module: usize,
        procedure: usize,
        me: Option<Rc<Instance>>,
        bound: HashMap<String, Place>,
    ) -> Result<Value> {
        self.deeper()?;
        let result = self.run_body(module, procedure, me, bound);
        self.shallower();
        result
    }

    fn run_body(
        &mut self,
        module: usize,
        procedure: usize,
        me: Option<Rc<Instance>>,
        bound: HashMap<String, Place>,
    ) -> Result<Value> {
        let program = self.program;
        let body = &program.modules[module].procedures[procedure];
        let mut frame = Frame::new(module, Some(procedure), me);
        frame.vars = bound;
        // A variable that cannot be made is reported at the procedure.
        let name = &program.modules[module].name;
        for local in &body.locals {
            let slot = self
                .new_variable(&frame, local)
                .map_err(|f| f.locate(name, body.line))?;
            frame.vars.insert(local.key.clone(), Place::whole(slot));
        }
        for local in &body.statics {
            let held = match &frame.me {
                Some(me) => me.statics.borrow().get(&procedure).cloned(),
                None => self.statics.get(&(module, procedure)).cloned(),
            }
            .and_then(|s| s.get(&local.key).cloned());
            let slot = match held {
                Some(slot) => slot,
                None => {
                    let slot = self
                        .new_variable(&frame, local)
                        .map_err(|f| f.locate(name, body.line))?;
                    let made = (local.key.clone(), slot.clone());
                    match &frame.me {
                        Some(me) => me
                            .statics
                            .borrow_mut()
                            .entry(procedure)
                            .or_default()
                            .extend([made]),
                        None => self
                            .statics
                            .entry((module, procedure))
                            .or_default()
                            .extend([made]),
                    }
                    slot
                }
            };
            frame.vars.insert(local.key.clone(), Place::whole(slot));
        }
        let returns = matches!(
            body.kind,
            ProcedureKind::Function | ProcedureKind::PropertyGet
        );
        let answer = if returns {
            let value = self.default_value(&body.returns)?;
            let answer = slot(value, body.returns.clone());
            frame
                .vars
                .insert(body.key.clone(), Place::whole(answer.clone()));
            Some(answer)
        } else {
            None
        };
        self.execute(&mut frame, &body.ops, body.blocks)?;
        Ok(match answer {
            Some(answer) => {
                drop(frame);
                let var = answer.borrow();
                var.value.clone()
            }
            None => Value::Empty,
        })
    }

    /// A new object of `ty`.
    pub fn create(&mut self, ty: &Type) -> Result<Value> {
        match ty {
            Type::Class(module) => Ok(Value::Object(Some(Object::Instance(
                self.instance(*module)?,
            )))),
            Type::Collection => Ok(Value::Object(Some(Object::Collection(Rc::new(
                RefCell::new(Collection {
                    items: Vec::new(),
                    charge: Charge::new(&self.env.meter, INSTANCE_BYTES),
                }),
            ))))),
            Type::Host(name) => Err(Fault::refused(format!("New {name}"))),
            _ => Err(Fault::new(fault::CANNOT_CREATE)),
        }
    }

    fn instance(&mut self, module: usize) -> Result<Rc<Instance>> {
        self.reserve(INSTANCE_BYTES)?;
        let program = self.program;
        let class = &program.modules[module];
        let frame = Frame::new(module, None, None);
        let mut fields = Vec::with_capacity(class.variables.len());
        for declared in &class.variables {
            let slot = self.new_variable(&frame, declared)?;
            fields.push((declared.key.clone(), slot));
        }
        let terminates = class.procedure("class_terminate", Wanted::Call).is_some();
        let instance = Rc::new(Instance {
            statics: Default::default(),
            module,
            fields: RefCell::new(fields),
            released: terminates.then(|| self.released.clone()),
            _charge: Charge::new(&self.env.meter, INSTANCE_BYTES),
        });
        self.instances.push(Rc::downgrade(&instance));
        if let Some(initialize) = class.procedure("class_initialize", Wanted::Call) {
            self.invoke(module, initialize, Some(instance.clone()), HashMap::new())?;
        }
        Ok(instance)
    }

    /// Runs `Class_Terminate` for each instance that was let go.
    pub fn terminate(&mut self) -> Result<()> {
        // One released by a `Class_Terminate` waits for it to end, so a chain
        // of objects does not nest as deep as it is long.
        if self.terminating {
            return Ok(());
        }
        self.terminating = true;
        let result = self.terminate_waiting();
        self.terminating = false;
        result
    }

    fn terminate_waiting(&mut self) -> Result<()> {
        loop {
            let Some((module, fields)) = self.released.borrow_mut().pop() else {
                return Ok(());
            };
            let class = &self.program.modules[module];
            let Some(terminate) = class.procedure("class_terminate", Wanted::Call) else {
                continue;
            };
            let instance = Rc::new(Instance {
                statics: Default::default(),
                module,
                fields: RefCell::new(fields),
                released: None,
                _charge: Charge::new(&self.env.meter, INSTANCE_BYTES),
            });
            self.invoke(module, terminate, Some(instance), HashMap::new())?;
        }
    }

    /// Where the item an index or key names stands in a collection.
    fn item_at(&mut self, collection: &Rc<RefCell<Collection>>, index: &Value) -> Result<usize> {
        let index = self.let_value(index.clone())?;
        let held = collection.borrow();
        if let Value::String(key) = &index {
            let key = key.to_text().to_lowercase();
            held.items
                .iter()
                .position(|(k, _)| k.as_deref() == Some(key.as_str()))
                .ok_or_else(|| Fault::new(fault::BAD_CALL))
        } else {
            let n = coerce::to_i64(&index, &self.env)?;
            n.checked_sub(1)
                .and_then(|i| usize::try_from(i).ok())
                .filter(|&i| i < held.items.len())
                .ok_or_else(|| Fault::new(fault::SUBSCRIPT))
        }
    }

    /// `Add`, `Count`, `Item` (the default member) and `Remove` (MS-VBAL
    /// section 6.1.3.1). `values` are placed by `collection_parameters`.
    pub fn collection_member(
        &mut self,
        collection: &Rc<RefCell<Collection>>,
        member: &str,
        values: &[Value],
    ) -> Result<Value> {
        let given = |at: usize| values.get(at).filter(|v| !matches!(v, Value::Missing));
        match member {
            "count" => {
                let count = collection.borrow().items.len();
                i32::try_from(count)
                    .map(Value::Long)
                    .map_err(|_| Fault::new(fault::OVERFLOW))
            }
            "" | "item" => {
                let index = given(0).ok_or_else(|| Fault::new(fault::NOT_OPTIONAL))?;
                let at = self.item_at(collection, index)?;
                Ok(collection.borrow().items[at].1.clone())
            }
            "remove" => {
                let index = given(0).ok_or_else(|| Fault::new(fault::NOT_OPTIONAL))?;
                let at = self.item_at(collection, index)?;
                let removed = {
                    let mut held = collection.borrow_mut();
                    let removed = held.items.remove(at);
                    let bytes = INSTANCE_BYTES + held.items.len() * ITEM_BYTES;
                    held.charge.resize(bytes);
                    removed
                };
                drop(removed);
                Ok(Value::Empty)
            }
            "add" => {
                let item = values
                    .first()
                    .cloned()
                    .ok_or_else(|| Fault::new(fault::NOT_OPTIONAL))?;
                if too_deep(&item, MAX_DEPTH_OF_VALUES) {
                    return Err(Fault::new(fault::OUT_OF_STACK));
                }
                let key = match given(1) {
                    Some(key) => {
                        let key = self.let_value(key.clone())?;
                        match key {
                            Value::String(k) => Some(k.to_text().to_lowercase()),
                            _ => return Err(Fault::new(fault::TYPE_MISMATCH)),
                        }
                    }
                    None => None,
                };
                if key.is_some() && collection.borrow().items.iter().any(|(k, _)| *k == key) {
                    return Err(Fault::new(fault::DUPLICATE_KEY));
                }
                let end = collection.borrow().items.len();
                let at = match (given(2), given(3)) {
                    (Some(_), Some(_)) => return Err(Fault::new(fault::BAD_CALL)),
                    (Some(before), None) => self.item_at(collection, before)?,
                    (None, Some(after)) => self.item_at(collection, after)? + 1,
                    (None, None) => end,
                };
                self.reserve(ITEM_BYTES)?;
                let mut held = collection.borrow_mut();
                held.items.insert(at, (key, item));
                let bytes = INSTANCE_BYTES + held.items.len() * ITEM_BYTES;
                held.charge.resize(bytes);
                Ok(Value::Empty)
            }
            _ => Err(Fault::new(fault::NO_MEMBER)),
        }
    }

    /// A member of the `Err` object (MS-VBAL section 6.1.3.2).
    pub fn err_member(
        &mut self,
        frame: &mut Frame,
        member: &str,
        arguments: &[Argument],
    ) -> Result<Value> {
        Ok(match member {
            "" | "number" => Value::Long(self.err.number),
            "description" => self.env.text(&self.err.description),
            "source" => self.env.text(&self.err.source),
            "helpfile" => self.env.text(""),
            "helpcontext" | "lastdllerror" => Value::Long(0),
            "clear" => {
                self.err = ErrState::default();
                Value::Empty
            }
            "raise" => {
                let values = self.named_values(
                    frame,
                    arguments,
                    Some(&["number", "source", "description", "helpfile", "helpcontext"]),
                )?;
                let number = match values.first() {
                    Some(v) if !matches!(v, Value::Missing) => coerce::to_i32(v, &self.env)?,
                    _ => return Err(Fault::new(fault::NOT_OPTIONAL)),
                };
                if number == 0 {
                    return Err(Fault::new(fault::BAD_CALL));
                }
                let text = |at: usize| -> Result<Option<String>> {
                    match values.get(at) {
                        Some(v) if !matches!(v, Value::Missing) => {
                            coerce::to_string(v, &self.env).map(Some)
                        }
                        _ => Ok(None),
                    }
                };
                let source = text(1)?.unwrap_or_default();
                let description = text(2)?.unwrap_or_else(|| fault::description(number).to_owned());
                return Err(Fault::Raise {
                    number,
                    description,
                    source,
                    at: None,
                });
            }
            _ => return Err(Fault::new(fault::NO_MEMBER)),
        })
    }

    pub fn call_statement(
        &mut self,
        frame: &mut Frame,
        target: &Expr,
        arguments: &[Argument],
    ) -> Result<()> {
        self.apply(frame, target, arguments).map(drop)
    }
}
