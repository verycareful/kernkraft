// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Expressions (MS-VBAL section 5.6): what a name stands for, members, calls
//! and operators.

use std::rc::Rc;

use super::place::{Place, Step};
use super::{Block, Frame, Interpreter, With};
use crate::ast::{Argument, BinaryOp, Expr, Literal, Name, UnaryOp};
use crate::coerce;
use crate::fault::{self, Fault, Result};
use crate::host::{HostArg, HostValue};
use crate::ops;
use crate::program::Wanted;
use crate::value::{Instance, Object, Slot, Text, Type, Value};

/// What a name in the project stands for.
pub(crate) enum Found {
    Variable(Place),
    Constant(Value),
    Procedure {
        module: usize,
        me: Option<Rc<Instance>>,
    },
    /// A property with no `Get`.
    Property {
        module: usize,
        me: Option<Rc<Instance>>,
    },
    Module(usize),
    Enumeration(usize),
}

/// The left side of a `.` or of brackets, worked out once.
pub(crate) enum Base {
    /// A variable or a part of one, not yet copied.
    Place(Place),
    Value(Value),
    Module(usize),
    Enumeration(usize, String),
    /// `VBA`, or one of its modules such as `VBA.Strings`.
    Library,
}

/// The modules of the VBA library.
const LIBRARY_MODULES: [&str; 6] = [
    "strings",
    "math",
    "conversion",
    "datetime",
    "interaction",
    "information",
];

impl Interpreter<'_, '_> {
    pub fn global(&self, module: usize, key: &str) -> Option<Slot> {
        self.globals[module].get(key).cloned()
    }

    /// An instance's variable as code of the module `from` may see it.
    pub fn field_of(&self, instance: &Instance, from: usize, key: &str) -> Option<Slot> {
        let declared = self.program.modules[instance.module]
            .variables
            .iter()
            .find(|v| v.key == key)?;
        if instance.module != from && !declared.public {
            return None;
        }
        instance.field(key)
    }

    /// `place.key`, when the place holds a record or an instance with that
    /// field.
    pub fn field_place(&mut self, place: &Place, from: usize, key: &str) -> Result<Option<Place>> {
        enum Held {
            Record(usize),
            Instance(Rc<Instance>),
            Other,
        }
        let held = self.look(place, |v| match v {
            Value::Record(r) => Held::Record(r.def),
            Value::Object(Some(Object::Instance(i))) => Held::Instance(i.clone()),
            _ => Held::Other,
        })?;
        Ok(match held {
            Held::Record(def) => {
                let at = self.program.records[def]
                    .fields
                    .iter()
                    .position(|f| f.key == key)
                    .ok_or_else(|| Fault::new(fault::NO_MEMBER))?;
                Some(place.clone().then(Step::Field(at)))
            }
            Held::Instance(instance) => self.field_of(&instance, from, key).map(Place::whole),
            Held::Other => None,
        })
    }

    /// The value of a constant, worked out when first used.
    fn constant(&mut self, module: usize, procedure: Option<usize>, key: &str) -> Result<Value> {
        let cached = (module, procedure, key.to_owned());
        match self.constants.get(&cached) {
            Some(Some(value)) => return Ok(value.clone()),
            Some(None) => {
                return Err(Fault::described(
                    fault::OUT_OF_STACK,
                    format!("the constant {key} is defined by itself"),
                ))
            }
            None => {}
        }
        let program = self.program;
        let held = &program.modules[module];
        let def = match procedure {
            Some(p) => &held.procedures[p].constants[key],
            None => &held.constants[key],
        };
        self.constants.insert(cached.clone(), None);
        let mut frame = Frame::new(module, procedure, None);
        let value = self
            .enter_expression(&mut frame, &def.value)
            .and_then(|value| match &def.ty {
                Some(ty) => self.convert(value, ty),
                None => Ok(value),
            });
        // A failure is not a cycle: the next use reports it again.
        if value.is_err() {
            self.constants.remove(&cached);
        }
        let value = value?;
        self.constants.insert(cached, Some(value.clone()));
        Ok(value)
    }

    /// Evaluates one level deeper, so that constants naming constants cannot
    /// run past the stack.
    fn enter_expression(&mut self, frame: &mut Frame, expr: &Expr) -> Result<Value> {
        self.deeper()?;
        let value = self.value(frame, expr);
        self.shallower();
        value
    }

    /// Looks a name up as VBA scopes it: the procedure, its module, then the
    /// public names of the others.
    pub fn find(&mut self, frame: &Frame, key: &str) -> Result<Option<Found>> {
        let program = self.program;
        if let Some(place) = frame.vars.get(key) {
            return Ok(Some(Found::Variable(place.clone())));
        }
        let own = &program.modules[frame.module];
        if let Some(p) = frame.procedure {
            if own.procedures[p].constants.contains_key(key) {
                return Ok(Some(Found::Constant(self.constant(
                    frame.module,
                    Some(p),
                    key,
                )?)));
            }
        }
        if let Some(slot) = frame.me.as_ref().and_then(|me| me.field(key)) {
            return Ok(Some(Found::Variable(Place::whole(slot))));
        }
        if let Some(slot) = self.global(frame.module, key) {
            return Ok(Some(Found::Variable(Place::whole(slot))));
        }
        if own.constants.contains_key(key) {
            return Ok(Some(Found::Constant(self.constant(
                frame.module,
                None,
                key,
            )?)));
        }
        let me = || frame.me.clone().filter(|_| own.is_class);
        if own.procedure(key, Wanted::Call).is_some() {
            return Ok(Some(Found::Procedure {
                module: frame.module,
                me: me(),
            }));
        }
        if own.has_property(key) {
            return Ok(Some(Found::Property {
                module: frame.module,
                me: me(),
            }));
        }
        for (at, module) in program.modules.iter().enumerate() {
            if at == frame.module {
                continue;
            }
            if module.constants.get(key).is_some_and(|c| c.public) {
                return Ok(Some(Found::Constant(self.constant(at, None, key)?)));
            }
            if module.is_class {
                continue;
            }
            if module.variables.iter().any(|v| v.key == key && v.public) {
                if let Some(slot) = self.global(at, key) {
                    return Ok(Some(Found::Variable(Place::whole(slot))));
                }
            }
            if let Some(p) = module.procedure(key, Wanted::Call) {
                if module.procedures[p].public {
                    return Ok(Some(Found::Procedure {
                        module: at,
                        me: None,
                    }));
                }
            }
            if module.has_property(key) {
                return Ok(Some(Found::Property {
                    module: at,
                    me: None,
                }));
            }
        }
        if let Some(at) = program.modules.iter().position(|m| m.key == key) {
            return Ok(Some(Found::Module(at)));
        }
        Ok(program
            .modules
            .iter()
            .enumerate()
            .find(|(at, m)| {
                m.enumerations
                    .get(key)
                    .is_some_and(|(public, _)| *public || *at == frame.module)
            })
            .map(|(at, _)| Found::Enumeration(at)))
    }

    /// A name no part of the project declares.
    fn outside(&mut self, frame: &mut Frame, name: &Name) -> Result<Base> {
        if name.key == "vba" {
            return Ok(Base::Library);
        }
        if let Some(value) = self.builtin(frame, &name.key, &[])? {
            return Ok(Base::Value(value));
        }
        self.declared_call(&name.key)?;
        if let Some(value) = self.document_member(frame.module, &name.text) {
            return Ok(Base::Value(value));
        }
        if let Some(value) = self.host.global(&name.text) {
            return Ok(Base::Value(self.value_of_host(value)));
        }
        Ok(Base::Place(self.implicit(frame, name)?))
    }

    /// What `name` stands for in the object `module` is the code of, where
    /// it is a document module.
    pub fn document_member(&mut self, module: usize, name: &str) -> Option<Value> {
        let held = &self.program.modules[module];
        if !held.is_document {
            return None;
        }
        let found = self.host.document_member(&held.name, name)?;
        Some(self.value_of_host(found))
    }

    /// A function of another library, named by `Declare`, is never run.
    fn declared_call(&self, key: &str) -> Result<()> {
        if self
            .program
            .modules
            .iter()
            .any(|m| m.declared.iter().any(|d| d == key))
        {
            return Err(Fault::refused(key));
        }
        Ok(())
    }

    fn call_property(
        &mut self,
        module: usize,
        me: Option<Rc<Instance>>,
        key: &str,
        frame: &mut Frame,
        arguments: &[Argument],
    ) -> Result<Value> {
        let procedure = self.program.modules[module]
            .procedure(key, Wanted::Call)
            .ok_or_else(|| Fault::new(fault::NO_MEMBER))?;
        self.call(frame, module, procedure, me, arguments)
    }

    pub fn base(&mut self, frame: &mut Frame, expr: &Expr) -> Result<Base> {
        Ok(match expr {
            Expr::Name(name) => match self.find(frame, &name.key)? {
                Some(Found::Variable(place)) => Base::Place(place),
                Some(Found::Constant(value)) => Base::Value(value),
                Some(Found::Procedure { module, me }) => {
                    Base::Value(self.call_property(module, me, &name.key, frame, &[])?)
                }
                Some(Found::Property { .. }) => return Err(Fault::new(fault::NO_MEMBER)),
                Some(Found::Module(at)) => Base::Module(at),
                Some(Found::Enumeration(at)) => Base::Enumeration(at, name.key.clone()),
                None => self.outside(frame, name)?,
            },
            Expr::With(number) => match frame.blocks.get(*number) {
                Some(Block::With(With::Place(place))) => Base::Place(place.clone()),
                Some(Block::With(With::Value(value))) => Base::Value(value.clone()),
                // A jump into the middle of a `With` leaves its object unset.
                _ => return Err(Fault::new(fault::NOT_SET)),
            },
            Expr::Apply(inner, arguments) => self.apply(frame, inner, arguments)?,
            Expr::Member(inner, name) => self.member(frame, inner, name, &[])?,
            _ => Base::Value(self.eval(frame, expr)?),
        })
    }

    fn read_base(&mut self, base: Base) -> Result<Value> {
        match base {
            Base::Place(place) => self.read(&place),
            Base::Value(value) => Ok(value),
            Base::Module(_) | Base::Enumeration(..) | Base::Library => {
                Err(Fault::new(fault::OBJECT_REQUIRED))
            }
        }
    }

    /// `inner(arguments)`: a call, an element or a default member.
    pub fn apply(
        &mut self,
        frame: &mut Frame,
        inner: &Expr,
        arguments: &[Argument],
    ) -> Result<Base> {
        match inner {
            Expr::Name(name) => match self.find(frame, &name.key)? {
                Some(Found::Variable(place)) => {
                    // Inside a function its own name with arguments calls it,
                    // unless it holds the array the function answers.
                    let own = frame.procedure.is_some_and(|p| {
                        self.program.modules[frame.module].procedures[p].key == name.key
                    });
                    let array = self.look(&place, |v| matches!(v, Value::Array(_)))?;
                    if own && !array {
                        let me = frame.me.clone();
                        let value =
                            self.call_property(frame.module, me, &name.key, frame, arguments)?;
                        return Ok(Base::Value(value));
                    }
                    self.apply_base(frame, Base::Place(place), arguments)
                }
                Some(Found::Procedure { module, me }) => Ok(Base::Value(
                    self.call_property(module, me, &name.key, frame, arguments)?,
                )),
                Some(Found::Property { .. }) => Err(Fault::new(fault::NO_MEMBER)),
                Some(Found::Constant(value)) => {
                    self.apply_base(frame, Base::Value(value), arguments)
                }
                Some(Found::Module(_) | Found::Enumeration(_)) => {
                    Err(Fault::new(fault::TYPE_MISMATCH))
                }
                None => {
                    self.declared_call(&name.key)?;
                    if let Some(value) = self.builtin(frame, &name.key, arguments)? {
                        return Ok(Base::Value(value));
                    }
                    match self.host.global(&name.text) {
                        Some(value) => {
                            let value = self.value_of_host(value);
                            self.apply_base(frame, Base::Value(value), arguments)
                        }
                        None => Err(Fault::described(
                            fault::NOT_DEFINED,
                            format!("Sub or Function not defined: {}", name.text),
                        )),
                    }
                }
            },
            Expr::Member(base, name) => self.member(frame, base, name, arguments),
            other => {
                let base = self.base(frame, other)?;
                self.apply_base(frame, base, arguments)
            }
        }
    }

    fn apply_base(
        &mut self,
        frame: &mut Frame,
        base: Base,
        arguments: &[Argument],
    ) -> Result<Base> {
        if arguments.is_empty() {
            return Ok(base);
        }
        let value = match base {
            Base::Place(place) => {
                if self.look(&place, |v| matches!(v, Value::Array(_)))? {
                    let at = self.subscripts(frame, arguments)?;
                    // Checked now, so that the error names this statement.
                    let place = place.then(Step::Index(at));
                    self.look(&place, |_| ())?;
                    return Ok(Base::Place(place));
                }
                self.read(&place)?
            }
            Base::Value(Value::Array(array)) => {
                let at = self.subscripts(frame, arguments)?;
                let element = array
                    .offset(&at)
                    .ok_or_else(|| Fault::new(fault::SUBSCRIPT))?;
                return Ok(Base::Value(array.data[element].clone()));
            }
            Base::Value(value) => value,
            Base::Module(_) | Base::Enumeration(..) | Base::Library => {
                return Err(Fault::new(fault::TYPE_MISMATCH))
            }
        };
        match value {
            Value::Object(Some(object)) => Ok(Base::Value(
                self.object_member(frame, object, None, arguments)?,
            )),
            Value::Object(None) => Err(Fault::new(fault::NOT_SET)),
            _ => Err(Fault::new(fault::TYPE_MISMATCH)),
        }
    }

    /// `inner.name(arguments)`.
    pub fn member(
        &mut self,
        frame: &mut Frame,
        inner: &Expr,
        name: &Name,
        arguments: &[Argument],
    ) -> Result<Base> {
        let base = self.base(frame, inner)?;
        match base {
            Base::Module(module) => self.module_member(frame, module, name, arguments),
            Base::Enumeration(module, enumeration) => {
                let members = &self.program.modules[module].enumerations[&enumeration].1;
                if !members.contains(&name.key) {
                    return Err(Fault::new(fault::NO_MEMBER));
                }
                Ok(Base::Value(self.constant(module, None, &name.key)?))
            }
            Base::Library => {
                if arguments.is_empty() && LIBRARY_MODULES.contains(&name.key.as_str()) {
                    return Ok(Base::Library);
                }
                self.builtin(frame, &name.key, arguments)?
                    .map(Base::Value)
                    .ok_or_else(|| Fault::new(fault::NOT_DEFINED))
            }
            Base::Place(place) => {
                if let Some(field) = self.field_place(&place, frame.module, &name.key)? {
                    return self.apply_base(frame, Base::Place(field), arguments);
                }
                match self.read(&place)? {
                    Value::Object(Some(object)) => Ok(Base::Value(self.object_member(
                        frame,
                        object,
                        Some(name),
                        arguments,
                    )?)),
                    Value::Object(None) => Err(Fault::new(fault::NOT_SET)),
                    Value::Record(_) => Err(Fault::new(fault::NO_MEMBER)),
                    _ => Err(Fault::new(fault::OBJECT_REQUIRED)),
                }
            }
            Base::Value(Value::Record(record)) => {
                let at = self.program.records[record.def]
                    .fields
                    .iter()
                    .position(|f| f.key == name.key)
                    .ok_or_else(|| Fault::new(fault::NO_MEMBER))?;
                let field = record.fields[at].clone();
                self.apply_base(frame, Base::Value(field), arguments)
            }
            Base::Value(Value::Object(Some(object))) => {
                if let Object::Instance(instance) = &object {
                    if let Some(slot) = self.field_of(instance, frame.module, &name.key) {
                        return self.apply_base(frame, Base::Place(Place::whole(slot)), arguments);
                    }
                }
                Ok(Base::Value(self.object_member(
                    frame,
                    object,
                    Some(name),
                    arguments,
                )?))
            }
            Base::Value(Value::Object(None)) => Err(Fault::new(fault::NOT_SET)),
            Base::Value(_) => Err(Fault::new(fault::OBJECT_REQUIRED)),
        }
    }

    fn module_member(
        &mut self,
        frame: &mut Frame,
        module: usize,
        name: &Name,
        arguments: &[Argument],
    ) -> Result<Base> {
        let program = self.program;
        let held = &program.modules[module];
        let visible = |public: bool| public || module == frame.module;
        if held
            .variables
            .iter()
            .any(|v| v.key == name.key && visible(v.public))
        {
            if let Some(slot) = self.global(module, &name.key) {
                return self.apply_base(frame, Base::Place(Place::whole(slot)), arguments);
            }
        }
        if held
            .constants
            .get(&name.key)
            .is_some_and(|c| visible(c.public))
        {
            return Ok(Base::Value(self.constant(module, None, &name.key)?));
        }
        match held.procedure(&name.key, Wanted::Call) {
            Some(p) if visible(held.procedures[p].public) => {
                Ok(Base::Value(self.call(frame, module, p, None, arguments)?))
            }
            _ => match self.document_member(module, &name.text) {
                Some(value) => self.apply_base(frame, Base::Value(value), arguments),
                None => Err(Fault::new(fault::NOT_DEFINED)),
            },
        }
    }

    /// A member of an object; `None` asks for its default member.
    fn object_member(
        &mut self,
        frame: &mut Frame,
        object: Object,
        name: Option<&Name>,
        arguments: &[Argument],
    ) -> Result<Value> {
        let key = name.map_or("", |n| n.key.as_str());
        match object {
            Object::Instance(instance) => {
                let program = self.program;
                let module = &program.modules[instance.module];
                let own = instance.module == frame.module;
                let found = module
                    .procedure(key, Wanted::Call)
                    .filter(|&p| own || module.procedures[p].public)
                    .or_else(|| {
                        // A member of an interface the class implements.
                        module.implements.iter().find_map(|interface| {
                            module.procedure(&format!("{interface}_{key}"), Wanted::Call)
                        })
                    });
                let procedure = found.ok_or_else(|| Fault::new(fault::NO_MEMBER))?;
                let at = instance.module;
                self.call(frame, at, procedure, Some(instance), arguments)
            }
            Object::Collection(collection) => {
                let values = self.named_values(
                    frame,
                    arguments,
                    crate::library::collection_parameters(key),
                )?;
                self.collection_member(&collection, key, &values)
            }
            Object::Err => self.err_member(frame, key, arguments),
            Object::Host(object) => {
                let arguments = self.host_arguments(frame, arguments)?;
                let member = name.map_or("", |n| n.text.as_str());
                let value = self.host.get(object, member, &arguments)?;
                Ok(self.value_of_host(value))
            }
        }
    }

    /// Positional argument values; one left out is `Missing`.
    pub fn values(&mut self, frame: &mut Frame, arguments: &[Argument]) -> Result<Vec<Value>> {
        arguments
            .iter()
            .map(|a| match a {
                Argument::Missing => Ok(Value::Missing),
                Argument::Value(e) | Argument::ByVal(e) => self.eval(frame, e),
                Argument::Named(..) => Err(Fault::new(fault::WRONG_ARGUMENTS)),
            })
            .collect()
    }

    /// Argument values placed by position or by the names in `parameters`;
    /// `None` takes any number and no names.
    pub fn named_values(
        &mut self,
        frame: &mut Frame,
        arguments: &[Argument],
        parameters: Option<&[&str]>,
    ) -> Result<Vec<Value>> {
        let Some(parameters) = parameters else {
            return self.values(frame, arguments);
        };
        let mut values = Vec::new();
        for (at, argument) in arguments.iter().enumerate() {
            let (slot, expr) = match argument {
                Argument::Missing => (at, None),
                Argument::Value(e) | Argument::ByVal(e) => (at, Some(e)),
                Argument::Named(name, e) => {
                    let slot = parameters
                        .iter()
                        .position(|p| *p == name.key)
                        .ok_or_else(|| Fault::new(fault::WRONG_ARGUMENTS))?;
                    (slot, Some(e))
                }
            };
            if slot >= parameters.len() {
                return Err(Fault::new(fault::WRONG_ARGUMENTS));
            }
            if values.len() <= slot {
                values.resize(slot + 1, Value::Missing);
            }
            if let Some(e) = expr {
                values[slot] = self.eval(frame, e)?;
            }
        }
        Ok(values)
    }

    pub fn host_arguments(
        &mut self,
        frame: &mut Frame,
        arguments: &[Argument],
    ) -> Result<Vec<HostArg>> {
        arguments
            .iter()
            .map(|a| {
                let (name, value) = match a {
                    Argument::Missing => (None, Value::Missing),
                    Argument::Value(e) | Argument::ByVal(e) => (None, self.eval(frame, e)?),
                    Argument::Named(n, e) => (Some(n.text.clone()), self.eval(frame, e)?),
                };
                Ok(HostArg {
                    name,
                    value: self.host_value(&value)?,
                })
            })
            .collect()
    }

    pub fn subscripts(&mut self, frame: &mut Frame, arguments: &[Argument]) -> Result<Vec<i64>> {
        arguments
            .iter()
            .map(|a| match a {
                Argument::Value(e) | Argument::ByVal(e) => self.integer(frame, e),
                _ => Err(Fault::new(fault::SUBSCRIPT)),
            })
            .collect()
    }

    pub fn host_value(&mut self, value: &Value) -> Result<HostValue> {
        Ok(match value {
            Value::Empty => HostValue::Empty,
            Value::Null => HostValue::Null,
            Value::Missing => HostValue::Missing,
            Value::Boolean(b) => HostValue::Boolean(*b),
            Value::Byte(n) => HostValue::Integer(i16::from(*n)),
            Value::Integer(n) => HostValue::Integer(*n),
            Value::Long(n) => HostValue::Long(*n),
            Value::Error(n) => HostValue::Long(*n),
            Value::Single(n) => HostValue::Single(*n),
            Value::LongLong(_) | Value::Double(_) | Value::Currency(_) | Value::Decimal(_) => {
                HostValue::Double(coerce::to_f64(value, &self.env)?)
            }
            Value::Date(d) => HostValue::Date(*d),
            Value::String(s) => HostValue::String(s.to_text()),
            Value::Object(None) => HostValue::Nothing,
            Value::Object(Some(Object::Host(o))) => HostValue::Object(*o),
            _ => return Err(Fault::new(fault::TYPE_MISMATCH)),
        })
    }

    pub fn value_of_host(&mut self, value: HostValue) -> Value {
        match value {
            HostValue::Empty => Value::Empty,
            HostValue::Null => Value::Null,
            HostValue::Missing => Value::Missing,
            HostValue::Boolean(b) => Value::Boolean(b),
            HostValue::Integer(n) => Value::Integer(n),
            HostValue::Long(n) => Value::Long(n),
            HostValue::Single(n) => Value::Single(n),
            HostValue::Double(n) => Value::Double(n),
            HostValue::Date(d) => Value::Date(d),
            HostValue::String(s) => {
                Value::String(Text::new(s.encode_utf16().collect(), &self.env.meter))
            }
            HostValue::Object(o) => Value::Object(Some(Object::Host(o))),
            HostValue::Nothing => Value::Object(None),
        }
    }

    /// An object's default value, where a value is wanted.
    pub fn let_value(&mut self, value: Value) -> Result<Value> {
        Ok(match value {
            Value::Object(Some(Object::Host(object))) => {
                let value = self.host.get(object, "", &[])?;
                match value {
                    HostValue::Object(_) => return Err(Fault::new(fault::NO_MEMBER)),
                    value => self.value_of_host(value),
                }
            }
            Value::Object(Some(Object::Err)) => Value::Long(self.err.number),
            Value::Object(Some(Object::Collection(_))) => {
                return Err(Fault::new(fault::WRONG_ARGUMENTS))
            }
            Value::Object(Some(Object::Instance(_))) => return Err(Fault::new(fault::NO_MEMBER)),
            Value::Object(None) => return Err(Fault::new(fault::NOT_SET)),
            value => value,
        })
    }

    pub fn value(&mut self, frame: &mut Frame, expr: &Expr) -> Result<Value> {
        let value = self.eval(frame, expr)?;
        self.let_value(value)
    }

    pub fn truth(&mut self, frame: &mut Frame, expr: &Expr) -> Result<bool> {
        match self.value(frame, expr)? {
            Value::Null => Ok(false),
            value => coerce::to_bool(&value, &self.env),
        }
    }

    pub fn integer(&mut self, frame: &mut Frame, expr: &Expr) -> Result<i64> {
        let value = self.value(frame, expr)?;
        coerce::to_i64(&value, &self.env)
    }

    /// Whether an expression's declared type is `Variant`, which lets a result
    /// too large for its type widen instead of failing.
    pub fn is_variant(&self, frame: &Frame, expr: &Expr) -> bool {
        let program = self.program;
        let typed = |key: &str| -> Option<Type> {
            if let Some(place) = frame.vars.get(key) {
                return self.place_type(place).ok();
            }
            if let Some(slot) = self.global(frame.module, key) {
                return Some(slot.borrow().ty.clone());
            }
            program.modules.iter().find_map(|m| {
                m.procedure(key, Wanted::Call)
                    .map(|p| m.procedures[p].returns.clone())
            })
        };
        match expr {
            Expr::Name(name) => typed(&name.key) == Some(Type::Variant),
            Expr::Apply(inner, _) => match &**inner {
                Expr::Name(name) => match typed(&name.key) {
                    Some(Type::Array(element)) => *element == Type::Variant,
                    ty => ty == Some(Type::Variant),
                },
                _ => false,
            },
            Expr::Paren(inner) | Expr::Unary(_, inner) => self.is_variant(frame, inner),
            Expr::Binary(first, rest) => {
                self.is_variant(frame, first) || rest.iter().any(|(_, e)| self.is_variant(frame, e))
            }
            _ => false,
        }
    }

    fn literal(&mut self, literal: &Literal) -> Value {
        match literal {
            Literal::Integer(n) => Value::Integer(*n),
            Literal::Long(n) => Value::Long(*n),
            Literal::LongLong(n) => Value::LongLong(*n),
            Literal::Single(n) => Value::Single(*n),
            Literal::Double(n) => Value::Double(*n),
            Literal::Currency(n) => Value::Currency(*n),
            Literal::Date(n) => Value::Date(*n),
            Literal::String(s) => Value::String(Text::new(s.to_vec(), &self.env.meter)),
            Literal::Boolean(b) => Value::Boolean(*b),
            Literal::Empty => Value::Empty,
            Literal::Null => Value::Null,
            Literal::Nothing => Value::Object(None),
        }
    }

    fn binary(
        &mut self,
        frame: &mut Frame,
        op: BinaryOp,
        left: Value,
        left_expr: &Expr,
        right_expr: &Expr,
    ) -> Result<Value> {
        use BinaryOp::*;
        if op == Is {
            let right = self.eval(frame, right_expr)?;
            return match (left, right) {
                (Value::Object(a), Value::Object(b)) => Ok(Value::Boolean(match (a, b) {
                    (Some(a), Some(b)) => a.same(&b),
                    (None, None) => true,
                    _ => false,
                })),
                _ => Err(Fault::new(fault::OBJECT_REQUIRED)),
            };
        }
        let a = self.let_value(left)?;
        let b = self.value(frame, right_expr)?;
        let ignore = self.program.modules[frame.module].compare_text;
        Ok(match op {
            Equal | NotEqual | Less | Greater | LessOrEqual | GreaterOrEqual => {
                let ordering = ops::order(
                    &a,
                    &b,
                    &self.env,
                    (&|| self.is_variant(frame, left_expr), &|| {
                        self.is_variant(frame, right_expr)
                    }),
                    ignore,
                )?;
                ordering.map_or(Value::Null, |o| Value::Boolean(ops::satisfies(op, o)))
            }
            Like => {
                if matches!(a, Value::Null) || matches!(b, Value::Null) {
                    Value::Null
                } else {
                    let text = coerce::to_units(&a, &self.env)?;
                    let mask = coerce::to_units(&b, &self.env)?;
                    Value::Boolean(ops::like(&text, &mask, ignore, || self.check())?)
                }
            }
            Concatenate => ops::concatenate(&a, &b, &self.env, self.room())?,
            And | Or | Xor | Eqv | Imp => ops::logical(op, &a, &b, &self.env)?,
            _ => ops::binary(op, &a, &b, &self.env, self.room(), &|| {
                self.is_variant(frame, left_expr) || self.is_variant(frame, right_expr)
            })?,
        })
    }

    pub fn eval(&mut self, frame: &mut Frame, expr: &Expr) -> Result<Value> {
        Ok(match expr {
            Expr::Literal(literal) => self.literal(literal),
            Expr::Name(_) | Expr::With(_) | Expr::Apply(..) | Expr::Member(..) => {
                let base = self.base(frame, expr)?;
                self.read_base(base)?
            }
            Expr::Me => match &frame.me {
                Some(me) => Value::Object(Some(Object::Instance(me.clone()))),
                None => {
                    // A document module stands for the host's object of its name.
                    let name = &self.program.modules[frame.module].name;
                    match self.host.global(name) {
                        Some(value) => self.value_of_host(value),
                        None => return Err(Fault::new(fault::OBJECT_REQUIRED)),
                    }
                }
            },
            Expr::Bang(base, name) => {
                let key = Argument::Value(Expr::Literal(Literal::String(
                    name.text.encode_utf16().collect::<Vec<_>>().into(),
                )));
                let base = self.base(frame, base)?;
                let base = self.apply_base(frame, base, std::slice::from_ref(&key))?;
                self.read_base(base)?
            }
            Expr::Unary(op, inner) => {
                let value = self.value(frame, inner)?;
                match op {
                    UnaryOp::Negate => {
                        ops::negate(&value, &self.env, &|| self.is_variant(frame, inner))?
                    }
                    UnaryOp::Not => ops::not(&value, &self.env)?,
                }
            }
            Expr::Binary(first, rest) => {
                let mut value = self.eval(frame, first)?;
                let mut left: &Expr = first;
                for (op, right) in rest {
                    value = self.binary(frame, *op, value, left, right)?;
                    // A result is `Variant` when either side was.
                    if self.is_variant(frame, right) {
                        left = right;
                    }
                }
                value
            }
            Expr::TypeOf(object, ty) => {
                let value = self.eval(frame, object)?;
                Value::Boolean(self.type_of(&value, &ty.parts)?)
            }
            Expr::New(ty) => {
                let ty = self.named_class(&ty.parts)?;
                self.create(&ty)?
            }
            Expr::AddressOf(_) => return Err(Fault::refused("AddressOf")),
            Expr::Paren(inner) => self.value(frame, inner)?,
        })
    }

    /// The class `New` names. One of another library cannot be made.
    fn named_class(&self, parts: &[String]) -> Result<Type> {
        let key = parts.last().map(|p| p.to_lowercase()).unwrap_or_default();
        if key == "collection" {
            return Ok(Type::Collection);
        }
        self.program
            .modules
            .iter()
            .position(|m| m.is_class && m.key == key)
            .map(Type::Class)
            .ok_or_else(|| Fault::refused(format!("New {}", parts.join("."))))
    }

    /// `TypeOf value Is name`.
    fn type_of(&mut self, value: &Value, parts: &[String]) -> Result<bool> {
        let key = parts.last().map(|p| p.to_lowercase()).unwrap_or_default();
        Ok(match value {
            Value::Object(Some(Object::Instance(i))) => {
                let module = &self.program.modules[i.module];
                key == "object" || module.key == key || module.implements.contains(&key)
            }
            Value::Object(Some(Object::Collection(_))) => key == "object" || key == "collection",
            Value::Object(Some(Object::Host(o))) => {
                key == "object" || o.class.to_lowercase() == key
            }
            Value::Object(Some(Object::Err)) => key == "object" || key == "errobject",
            Value::Object(None) => return Err(Fault::new(fault::NOT_SET)),
            _ => return Err(Fault::new(fault::OBJECT_REQUIRED)),
        })
    }
}
