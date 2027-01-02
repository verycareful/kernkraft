// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Variables, and everything that writes to one: assignment, `ReDim`,
//! `Erase` and `Mid`.

use super::eval::{Base, Found};
use super::{Frame, Interpreter};
use crate::ast::{Argument, AssignKind, Dimension, Expr, Literal, Name};
use crate::coerce;
use crate::fault::{self, Fault, Result};
use crate::program::{Declared, Wanted};
use crate::value::{
    too_deep, Array, Bound, Charge, Object, Record, Slot, Type, Value, Var, MAX_DEPTH_OF_VALUES,
};

/// How deeply `Type`s may hold one another, against a declaration that holds
/// itself.
const MAX_RECORD_DEPTH: usize = 16;

#[derive(Debug, Clone)]
pub(crate) enum Step {
    Index(Vec<i64>),
    Field(usize),
}

/// A variable, or an element or field inside one.
#[derive(Debug, Clone)]
pub(crate) struct Place {
    pub slot: Slot,
    pub path: Vec<Step>,
}

impl Place {
    pub fn whole(slot: Slot) -> Self {
        Self {
            slot,
            path: Vec::new(),
        }
    }

    pub fn then(mut self, step: Step) -> Self {
        self.path.push(step);
        self
    }
}

/// What an assignment writes to.
enum Target {
    Variable(Place),
    /// A `Property Let` or `Set`.
    Property {
        module: usize,
        me: Option<std::rc::Rc<crate::value::Instance>>,
        name: String,
        arguments: Vec<Value>,
    },
    /// A property of a host object; the empty name is its default member.
    Host {
        object: crate::host::HostObject,
        member: String,
        arguments: Vec<Argument>,
    },
    Err(String),
}

fn walk<'v>(value: &'v Value, path: &[Step]) -> Result<&'v Value> {
    path.iter()
        .try_fold(value, |value, step| match (step, value) {
            (Step::Index(at), Value::Array(array)) => array
                .offset(at)
                .map(|i| &array.data[i])
                .ok_or_else(|| Fault::new(fault::SUBSCRIPT)),
            (Step::Field(at), Value::Record(record)) => record
                .fields
                .get(*at)
                .ok_or_else(|| Fault::new(fault::SUBSCRIPT)),
            _ => Err(Fault::new(fault::SUBSCRIPT)),
        })
}

fn walk_mut<'v>(value: &'v mut Value, path: &[Step]) -> Result<&'v mut Value> {
    path.iter()
        .try_fold(value, |value, step| match (step, value) {
            (Step::Index(at), Value::Array(array)) => match array.offset(at) {
                Some(i) => Ok(&mut array.data[i]),
                None => Err(Fault::new(fault::SUBSCRIPT)),
            },
            (Step::Field(at), Value::Record(record)) => record
                .fields
                .get_mut(*at)
                .ok_or_else(|| Fault::new(fault::SUBSCRIPT)),
            _ => Err(Fault::new(fault::SUBSCRIPT)),
        })
}

impl Interpreter<'_, '_> {
    /// Looks at the value at a place without copying it.
    pub fn look<R>(&self, place: &Place, f: impl FnOnce(&Value) -> R) -> Result<R> {
        let var = place.slot.borrow();
        walk(&var.value, &place.path).map(f)
    }

    /// The declared type of what lies at a place.
    pub fn place_type(&self, place: &Place) -> Result<Type> {
        let var = place.slot.borrow();
        let mut value = &var.value;
        let mut ty = var.ty.clone();
        for step in &place.path {
            ty = match (step, value) {
                (Step::Index(_), Value::Array(array)) => array.elem.clone(),
                (Step::Field(at), Value::Record(record)) => self
                    .declared_type_of_record(record.def, *at)
                    .ok_or_else(|| Fault::new(fault::SUBSCRIPT))?,
                _ => return Err(Fault::new(fault::SUBSCRIPT)),
            };
            value = walk(value, std::slice::from_ref(step))?;
        }
        Ok(ty)
    }

    /// The value of a variable; `As New` makes its object first.
    pub fn read(&mut self, place: &Place) -> Result<Value> {
        let value = self.look(place, Value::clone)?;
        if !matches!(value, Value::Object(None)) || !place.path.is_empty() {
            return Ok(value);
        }
        let (auto_new, ty) = {
            let var = place.slot.borrow();
            (var.auto_new, var.ty.clone())
        };
        if !auto_new {
            return Ok(value);
        }
        let object = self.create(&ty)?;
        place.slot.borrow_mut().value = object.clone();
        Ok(object)
    }

    /// Writes a value already of the place's type.
    pub fn write(&mut self, place: &Place, value: Value) -> Result<()> {
        // Putting one inside another is the only way they grow deeper.
        let room = MAX_DEPTH_OF_VALUES.saturating_sub(place.path.len());
        if !place.path.is_empty() && too_deep(&value, room) {
            return Err(Fault::new(fault::OUT_OF_STACK));
        }
        let old = {
            let mut var = place.slot.borrow_mut();
            let there = walk_mut(&mut var.value, &place.path)?;
            std::mem::replace(there, value)
        };
        // Dropped after the borrow ends: it may release an instance.
        drop(old);
        Ok(())
    }

    /// Whether an object may be held where `ty` is declared.
    fn check_class(&self, value: &Value, ty: &Type) -> Result<()> {
        let fits = match (ty, value) {
            (Type::Class(wanted), Value::Object(Some(object))) => match object {
                Object::Instance(i) => {
                    let interface = &self.program.modules[*wanted].key;
                    i.module == *wanted
                        || self.program.modules[i.module]
                            .implements
                            .contains(interface)
                }
                _ => false,
            },
            (Type::Collection, Value::Object(Some(object))) => {
                matches!(object, Object::Collection(_))
            }
            _ => true,
        };
        if fits {
            Ok(())
        } else {
            Err(Fault::new(fault::TYPE_MISMATCH))
        }
    }

    /// The value as `Let` stores it in a variable of type `ty`.
    pub fn convert(&mut self, value: Value, ty: &Type) -> Result<Value> {
        let value = if !ty.is_object() && matches!(value, Value::Object(_)) {
            self.let_value(value)?
        } else {
            value
        };
        self.check_class(&value, ty)?;
        if let Type::Fixed(length) = ty {
            self.reserve(length * 2)?;
        }
        coerce::coerce(value, ty, &self.env)
    }

    /// `Let` into a variable.
    pub fn store(&mut self, place: &Place, value: Value) -> Result<()> {
        let ty = self.place_type(place)?;
        if ty.is_object() {
            // Writing to an object variable writes its default member.
            return match self.look(place, Value::clone)? {
                Value::Object(Some(Object::Host(object))) => {
                    let value = self.let_value(value)?;
                    let value = self.host_value(&value)?;
                    self.host.set(object, "", &[], value, false)?;
                    Ok(())
                }
                Value::Object(None) => Err(Fault::new(fault::NOT_SET)),
                _ => Err(Fault::new(fault::NO_MEMBER)),
            };
        }
        let value = self.convert(value, &ty)?;
        self.write(place, value)
    }

    /// `Set` into a variable.
    fn set(&mut self, place: &Place, value: Value) -> Result<()> {
        let ty = self.place_type(place)?;
        if !ty.is_object() && ty != Type::Variant {
            return Err(Fault::new(fault::OBJECT_REQUIRED));
        }
        self.check_class(&value, &ty)?;
        self.write(place, value)
    }

    pub fn default_value(&mut self, ty: &Type) -> Result<Value> {
        self.default_at(ty, 0)
    }

    fn default_at(&mut self, ty: &Type, depth: usize) -> Result<Value> {
        Ok(match ty {
            Type::Variant => Value::Empty,
            Type::Boolean => Value::Boolean(false),
            Type::Byte => Value::Byte(0),
            Type::Integer => Value::Integer(0),
            Type::Long => Value::Long(0),
            Type::LongLong => Value::LongLong(0),
            Type::Single => Value::Single(0.0),
            Type::Double => Value::Double(0.0),
            Type::Currency => Value::Currency(0),
            Type::Date => Value::Date(0.0),
            Type::String => self.env.units(Vec::new()),
            Type::Fixed(length) => {
                self.reserve(length * 2)?;
                self.env.units(vec![0; *length])
            }
            Type::Object | Type::Class(_) | Type::Collection | Type::Host(_) => Value::Object(None),
            Type::Record(def) => {
                if depth == MAX_RECORD_DEPTH {
                    return Err(Fault::new(fault::OUT_OF_STACK));
                }
                // One `Dim` may make millions of records: a stop and the
                // memory limit are looked at for each.
                self.check()?;
                let record = &self.program.records[*def];
                let mut frame = Frame::new(record.module, None, None);
                let mut fields = Vec::with_capacity(record.fields.len());
                for field in &record.fields {
                    fields.push(match &field.dimensions {
                        Some(dimensions) => {
                            let bounds = self.bounds(&mut frame, dimensions)?;
                            let fixed = !bounds.is_empty();
                            let mut array = self.array_at(&field.ty, bounds, depth + 1)?;
                            array.fixed = fixed;
                            Value::Array(Box::new(array))
                        }
                        None => self.default_at(&field.ty, depth + 1)?,
                    });
                }
                let charge =
                    Charge::new(&self.env.meter, fields.len() * std::mem::size_of::<Value>());
                Value::Record(Box::new(Record {
                    def: *def,
                    fields,
                    _charge: charge,
                }))
            }
            Type::Array(elem) => Value::Array(Box::new(Array::unallocated(
                (**elem).clone(),
                &self.env.meter,
            ))),
        })
    }

    /// An array of default values with these bounds.
    pub fn array(&mut self, elem: &Type, bounds: Vec<Bound>) -> Result<Array> {
        self.array_at(elem, bounds, 0)
    }

    fn array_at(&mut self, elem: &Type, bounds: Vec<Bound>, depth: usize) -> Result<Array> {
        let mut array = Array::unallocated(elem.clone(), &self.env.meter);
        if bounds.is_empty() {
            return Ok(array);
        }
        let count = bounds
            .iter()
            .try_fold(1usize, |n, b| n.checked_mul(b.len))
            .ok_or_else(|| Fault::new(fault::OUT_OF_MEMORY))?;
        let bytes = count.saturating_mul(std::mem::size_of::<Value>());
        self.reserve(bytes)?;
        array.charge.resize(bytes);
        array.data.reserve_exact(count);
        if matches!(elem, Type::Record(_)) {
            for _ in 0..count {
                // Each record charges its own strings and arrays.
                self.reserve(0)?;
                let value = self.default_at(elem, depth)?;
                array.data.push(value);
            }
        } else {
            let value = self.default_at(elem, depth)?;
            array.data.resize(count, value);
        }
        array.bounds = bounds;
        Ok(array)
    }

    /// The bounds written in a declaration.
    pub fn bounds(&mut self, frame: &mut Frame, dimensions: &[Dimension]) -> Result<Vec<Bound>> {
        let base = self.program.modules[frame.module].base;
        dimensions
            .iter()
            .map(|d| {
                let lower = match &d.lower {
                    Some(e) => self.integer(frame, e)?,
                    None => base,
                };
                let upper = self.integer(frame, &d.upper)?;
                // An upper bound one below the lower is an empty dimension.
                let len = upper
                    .checked_sub(lower)
                    .and_then(|n| n.checked_add(1))
                    .and_then(|n| usize::try_from(n).ok())
                    .ok_or_else(|| Fault::new(fault::SUBSCRIPT))?;
                Ok(Bound { lower, len })
            })
            .collect()
    }

    pub fn new_variable(&mut self, frame: &Frame, declared: &Declared) -> Result<Slot> {
        let (value, ty) = match &declared.dimensions {
            Some(dimensions) => {
                let mut frame = Frame::new(frame.module, frame.procedure, frame.me.clone());
                let bounds = self.bounds(&mut frame, dimensions)?;
                let fixed = !bounds.is_empty();
                let mut array = self.array(&declared.ty, bounds)?;
                array.fixed = fixed;
                (
                    Value::Array(Box::new(array)),
                    Type::Array(Box::new(declared.ty.clone())),
                )
            }
            None => (self.default_value(&declared.ty)?, declared.ty.clone()),
        };
        Ok(std::rc::Rc::new(std::cell::RefCell::new(Var {
            value,
            ty,
            auto_new: declared.auto_new,
        })))
    }

    /// An undeclared name's variable, where the module allows one.
    pub fn implicit(&mut self, frame: &mut Frame, name: &Name) -> Result<Place> {
        let module = &self.program.modules[frame.module];
        if module.explicit {
            return Err(Fault::described(
                fault::NOT_DEFINED,
                format!("Variable not defined: {}", name.text),
            ));
        }
        let ty = module.default_type(&name.key);
        let value = self.default_value(&ty)?;
        let place = Place::whole(crate::value::slot(value, ty));
        frame.vars.insert(name.key.clone(), place.clone());
        Ok(place)
    }

    fn name_target(&mut self, frame: &mut Frame, name: &Name) -> Result<Target> {
        Ok(match self.find(frame, &name.key)? {
            Some(Found::Variable(place)) => Target::Variable(place),
            Some(Found::Property { module, me }) => Target::Property {
                module,
                me,
                name: name.key.clone(),
                arguments: Vec::new(),
            },
            Some(Found::Procedure { module, me })
                if self.program.modules[module].has_property(&name.key) =>
            {
                Target::Property {
                    module,
                    me,
                    name: name.key.clone(),
                    arguments: Vec::new(),
                }
            }
            Some(_) => {
                return Err(Fault::described(
                    fault::TYPE_MISMATCH,
                    format!("{} cannot be assigned to", name.text),
                ))
            }
            None => {
                // A control of the module's slide, then an object of the
                // host's, is assigned to through its default member.
                if let Some(value) = self.document_member(frame.module, &name.text) {
                    return self.default_target(value, &[]);
                }
                match self.host.global(&name.text) {
                    Some(crate::host::HostValue::Object(object)) => Target::Host {
                        object,
                        member: String::new(),
                        arguments: Vec::new(),
                    },
                    _ => Target::Variable(self.implicit(frame, name)?),
                }
            }
        })
    }

    /// The default member of an object, to be written.
    fn default_target(&mut self, value: Value, arguments: &[Argument]) -> Result<Target> {
        match value {
            Value::Object(Some(Object::Host(object))) => Ok(Target::Host {
                object,
                member: String::new(),
                arguments: arguments.to_vec(),
            }),
            Value::Object(None) => Err(Fault::new(fault::NOT_SET)),
            Value::Object(Some(_)) => Err(Fault::new(fault::NO_MEMBER)),
            _ => Err(Fault::new(fault::TYPE_MISMATCH)),
        }
    }

    /// `base.name(arguments)` as something to write to.
    fn member_target(
        &mut self,
        frame: &mut Frame,
        base: &Expr,
        name: &Name,
        arguments: &[Argument],
    ) -> Result<Target> {
        let value = match self.base(frame, base)? {
            Base::Module(module) => {
                if let Some(slot) = self.global(module, &name.key) {
                    return self.indexed(frame, Place::whole(slot), arguments);
                }
                if !self.program.modules[module].has_property(&name.key) {
                    return match self.document_member(module, &name.text) {
                        Some(value) => self.default_target(value, arguments),
                        None => Err(Fault::new(fault::NO_MEMBER)),
                    };
                }
                return Ok(Target::Property {
                    module,
                    me: None,
                    name: name.key.clone(),
                    arguments: self.values(frame, arguments)?,
                });
            }
            Base::Place(place) => {
                if let Some(field) = self.field_place(&place, frame.module, &name.key)? {
                    return self.indexed(frame, field, arguments);
                }
                self.read(&place)?
            }
            Base::Value(value) => value,
            Base::Enumeration(..) | Base::Library => return Err(Fault::new(fault::TYPE_MISMATCH)),
        };
        Ok(match value {
            Value::Object(Some(Object::Host(object))) => Target::Host {
                object,
                member: name.text.clone(),
                arguments: arguments.to_vec(),
            },
            Value::Object(Some(Object::Err)) => Target::Err(name.key.clone()),
            Value::Object(Some(Object::Instance(instance))) => {
                let module = instance.module;
                if self.program.modules[module].has_property(&name.key) {
                    let arguments = self.values(frame, arguments)?;
                    Target::Property {
                        module,
                        me: Some(instance),
                        name: name.key.clone(),
                        arguments,
                    }
                } else {
                    match self.field_of(&instance, frame.module, &name.key) {
                        Some(slot) => return self.indexed(frame, Place::whole(slot), arguments),
                        None => return Err(Fault::new(fault::NO_MEMBER)),
                    }
                }
            }
            Value::Object(None) => return Err(Fault::new(fault::NOT_SET)),
            Value::Object(Some(Object::Collection(_))) => return Err(Fault::new(fault::NO_MEMBER)),
            _ => return Err(Fault::new(fault::OBJECT_REQUIRED)),
        })
    }

    /// A variable, or with arguments an element of it.
    fn indexed(
        &mut self,
        frame: &mut Frame,
        place: Place,
        arguments: &[Argument],
    ) -> Result<Target> {
        if arguments.is_empty() {
            return Ok(Target::Variable(place));
        }
        if self.look(&place, |v| matches!(v, Value::Array(_)))? {
            let at = self.subscripts(frame, arguments)?;
            return Ok(Target::Variable(place.then(Step::Index(at))));
        }
        let value = self.read(&place)?;
        self.default_target(value, arguments)
    }

    fn target(&mut self, frame: &mut Frame, expr: &Expr) -> Result<Target> {
        match expr {
            Expr::Name(name) => self.name_target(frame, name),
            Expr::Member(base, name) => self.member_target(frame, base, name, &[]),
            Expr::Bang(base, name) => {
                let value = self.eval(frame, base)?;
                let key = Argument::Value(Expr::Literal(Literal::String(
                    name.text.encode_utf16().collect::<Vec<_>>().into(),
                )));
                self.default_target(value, std::slice::from_ref(&key))
            }
            Expr::Apply(inner, arguments) => match &**inner {
                Expr::Name(name) => match self.find(frame, &name.key)? {
                    Some(Found::Variable(place)) => self.indexed(frame, place, arguments),
                    Some(Found::Property { module, me } | Found::Procedure { module, me })
                        if self.program.modules[module].has_property(&name.key) =>
                    {
                        let arguments = self.values(frame, arguments)?;
                        Ok(Target::Property {
                            module,
                            me,
                            name: name.key.clone(),
                            arguments,
                        })
                    }
                    Some(_) => Err(Fault::new(fault::TYPE_MISMATCH)),
                    None => match self.host.global(&name.text) {
                        Some(value) => {
                            let value = self.value_of_host(value);
                            self.default_target(value, arguments)
                        }
                        None => Err(Fault::described(
                            fault::NOT_DEFINED,
                            format!("Sub or Function not defined: {}", name.text),
                        )),
                    },
                },
                Expr::Member(base, name) => self.member_target(frame, base, name, arguments),
                other => match self.base(frame, other)? {
                    Base::Place(place) => self.indexed(frame, place, arguments),
                    Base::Value(value) => self.default_target(value, arguments),
                    _ => Err(Fault::new(fault::TYPE_MISMATCH)),
                },
            },
            Expr::With(_) => match self.base(frame, expr)? {
                Base::Place(place) => Ok(Target::Variable(place)),
                _ => Err(Fault::new(fault::TYPE_MISMATCH)),
            },
            _ => Err(Fault::new(fault::OBJECT_REQUIRED)),
        }
    }

    pub fn assignment(
        &mut self,
        frame: &mut Frame,
        kind: AssignKind,
        target: &Expr,
        value: &Expr,
    ) -> Result<()> {
        let value = self.eval(frame, value)?;
        self.assign(frame, kind, target, value)
    }

    pub fn assign(
        &mut self,
        frame: &mut Frame,
        kind: AssignKind,
        target: &Expr,
        value: Value,
    ) -> Result<()> {
        if kind == AssignKind::Set && !matches!(value, Value::Object(_)) {
            return Err(Fault::new(fault::OBJECT_REQUIRED));
        }
        let by_reference = kind == AssignKind::Set;
        match self.target(frame, target)? {
            Target::Variable(place) => match kind {
                AssignKind::Set => self.set(&place, value),
                AssignKind::Let => self.store(&place, value),
                AssignKind::LSet | AssignKind::RSet => {
                    self.align(&place, value, kind == AssignKind::RSet)
                }
            },
            Target::Property {
                module,
                me,
                name,
                mut arguments,
            } => {
                let wanted = if by_reference {
                    Wanted::Set
                } else {
                    Wanted::Let
                };
                let Some(procedure) = self.program.modules[module].procedure(&name, wanted) else {
                    return Err(Fault::new(fault::NO_MEMBER));
                };
                arguments.push(value);
                self.call_with_values(module, procedure, me, arguments)?;
                Ok(())
            }
            Target::Host {
                object,
                member,
                arguments,
            } => {
                let arguments = self.host_arguments(frame, &arguments)?;
                let value = if by_reference {
                    value
                } else {
                    self.let_value(value)?
                };
                let value = self.host_value(&value)?;
                self.host
                    .set(object, &member, &arguments, value, by_reference)?;
                Ok(())
            }
            Target::Err(member) => {
                let value = self.let_value(value)?;
                match member.as_str() {
                    "number" => self.err.number = coerce::to_i32(&value, &self.env)?,
                    "description" => self.err.description = coerce::to_string(&value, &self.env)?,
                    "source" => self.err.source = coerce::to_string(&value, &self.env)?,
                    _ => return Err(Fault::new(fault::NO_MEMBER)),
                }
                Ok(())
            }
        }
    }

    /// `LSet` and `RSet`: the string keeps its length.
    fn align(&mut self, place: &Place, value: Value, right: bool) -> Result<()> {
        let value = self.let_value(value)?;
        let source = coerce::to_units(&value, &self.env)?;
        let length = self.look(place, |v| match v {
            Value::String(s) => Ok(s.len()),
            _ => Err(Fault::new(fault::TYPE_MISMATCH)),
        })??;
        self.reserve(length * 2)?;
        let taken = &source[..source.len().min(length)];
        let mut units = vec![u16::from(b' '); length];
        let at = if right { length - taken.len() } else { 0 };
        units[at..at + taken.len()].copy_from_slice(taken);
        let value = self.env.units(units);
        self.write(place, value)
    }

    pub fn mid(
        &mut self,
        frame: &mut Frame,
        target: &Expr,
        start: &Expr,
        length: Option<&Expr>,
        value: &Expr,
    ) -> Result<()> {
        let Target::Variable(place) = self.target(frame, target)? else {
            return Err(Fault::new(fault::TYPE_MISMATCH));
        };
        let start = self.integer(frame, start)?;
        let length = match length {
            Some(e) => Some(self.integer(frame, e)?),
            None => None,
        };
        let value = self.value(frame, value)?;
        let source = coerce::to_units(&value, &self.env)?;
        let held = self.read(&place)?;
        let mut units = coerce::to_units(&held, &self.env)?;
        let from = start
            .checked_sub(1)
            .and_then(|f| usize::try_from(f).ok())
            .filter(|&f| f < units.len())
            .ok_or_else(|| Fault::new(fault::BAD_CALL))?;
        let most = match length {
            Some(n) => usize::try_from(n).map_err(|_| Fault::new(fault::BAD_CALL))?,
            None => usize::MAX,
        };
        let count = most.min(source.len()).min(units.len() - from);
        units[from..from + count].copy_from_slice(&source[..count]);
        let value = self.env.units(units);
        self.store(&place, value)
    }

    pub fn redim(
        &mut self,
        frame: &mut Frame,
        target: &Expr,
        dimensions: &[Dimension],
        ty: Option<&Type>,
        preserve: bool,
    ) -> Result<()> {
        let place = match target {
            Expr::Name(name) => match self.find(frame, &name.key)? {
                Some(Found::Variable(place)) => place,
                Some(_) => return Err(Fault::new(fault::TYPE_MISMATCH)),
                None => {
                    let elem = ty.cloned().unwrap_or(Type::Variant);
                    let array =
                        Value::Array(Box::new(Array::unallocated(elem.clone(), &self.env.meter)));
                    let place =
                        Place::whole(crate::value::slot(array, Type::Array(Box::new(elem))));
                    frame.vars.insert(name.key.clone(), place.clone());
                    place
                }
            },
            other => match self.target(frame, other)? {
                Target::Variable(place) => place,
                _ => return Err(Fault::new(fault::TYPE_MISMATCH)),
            },
        };
        let bounds = self.bounds(frame, dimensions)?;
        let declared = self.place_type(&place)?;
        let (elem, fixed, old_bounds) = self.look(&place, |v| match v {
            Value::Array(a) => (Some(a.elem.clone()), a.fixed, a.bounds.clone()),
            _ => (None, false, Vec::new()),
        })?;
        if fixed {
            return Err(Fault::new(fault::ARRAY_LOCKED));
        }
        let elem = match (&declared, elem, ty) {
            (Type::Array(e), _, written) => {
                if written.is_some_and(|w| w != &**e) {
                    return Err(Fault::new(fault::TYPE_MISMATCH));
                }
                (**e).clone()
            }
            // A `Variant` holding an array, or about to.
            (Type::Variant, held, written) => written.cloned().or(held).unwrap_or(Type::Variant),
            _ => return Err(Fault::new(fault::TYPE_MISMATCH)),
        };
        if preserve && !old_bounds.is_empty() {
            // Only the last upper bound may change.
            let same = old_bounds.len() == bounds.len()
                && old_bounds[..old_bounds.len() - 1] == bounds[..bounds.len() - 1]
                && old_bounds.last().map(|b| b.lower) == bounds.last().map(|b| b.lower);
            if !same {
                return Err(Fault::new(fault::SUBSCRIPT));
            }
        }
        let mut array = self.array(&elem, bounds)?;
        if preserve {
            let mut var = place.slot.borrow_mut();
            if let Value::Array(old) = walk_mut(&mut var.value, &place.path)? {
                for (new, old) in array.data.iter_mut().zip(old.data.iter_mut()) {
                    std::mem::swap(new, old);
                }
            }
        }
        self.write(&place, Value::Array(Box::new(array)))
    }

    pub fn erase(&mut self, frame: &mut Frame, target: &Expr) -> Result<()> {
        let Target::Variable(place) = self.target(frame, target)? else {
            return Err(Fault::new(fault::TYPE_MISMATCH));
        };
        let (elem, fixed, bounds) = self.look(&place, |v| match v {
            Value::Array(a) => Ok((a.elem.clone(), a.fixed, a.bounds.clone())),
            _ => Err(Fault::new(fault::TYPE_MISMATCH)),
        })??;
        let array = if fixed {
            let mut array = self.array(&elem, bounds)?;
            array.fixed = true;
            array
        } else {
            Array::unallocated(elem, &self.env.meter)
        };
        self.write(&place, Value::Array(Box::new(array)))
    }
}
