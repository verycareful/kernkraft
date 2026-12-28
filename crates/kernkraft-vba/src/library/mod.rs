// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! The VBA standard library (MS-VBAL section 6.1): its text, maths, date,
//! conversion and dialog procedures. Those that would reach outside the open
//! document are refused.

mod constants;
mod dates;
mod numbers;
mod text;

use crate::ast::Argument;
use crate::coerce;
use crate::fault::{self, Fault, Result};
use crate::interp::{Base, Frame, Interpreter};
use crate::value::{Array, Bound, Object, Type, Value};

/// Procedures of the library that open files, run programs, read the
/// environment or the registry, or otherwise leave the document.
pub(crate) const REFUSED: [&str; 40] = [
    "appactivate",
    "chdir",
    "chdrive",
    "command",
    "createobject",
    "curdir",
    "deletesetting",
    "dir",
    "environ",
    "eof",
    "fileattr",
    "filecopy",
    "filedatetime",
    "filelen",
    "freefile",
    "getallsettings",
    "getattr",
    "getobject",
    "getsetting",
    "input",
    "inputb",
    "kill",
    "load",
    "loadpicture",
    "loc",
    "lof",
    "macid",
    "macscript",
    "mkdir",
    "reset",
    "rmdir",
    "savepicture",
    "savesetting",
    "seek",
    "sendkeys",
    "setattr",
    "shell",
    "unload",
    "callbyname",
    "objptr",
];

/// The names of a procedure's parameters, for `:=`. `None` when the library
/// has no such procedure; `Some(None)` when it takes any number.
fn parameters(key: &str) -> Option<Option<&'static [&'static str]>> {
    text::parameters(key)
        .or_else(|| numbers::parameters(key))
        .or_else(|| dates::parameters(key))
        .or_else(|| interaction_parameters(key))
}

fn interaction_parameters(key: &str) -> Option<Option<&'static [&'static str]>> {
    Some(match key {
        "msgbox" => Some(&["prompt", "buttons", "title", "helpfile", "context"]),
        "inputbox" => Some(&[
            "prompt", "title", "default", "xpos", "ypos", "helpfile", "context",
        ]),
        "doevents" | "beep" => Some(&[]),
        "error" => Some(&["errornumber"]),
        "isdate" | "isempty" | "iserror" | "isnull" | "isnumeric" | "isobject" => {
            Some(&["expression"])
        }
        "rgb" => Some(&["red", "green", "blue"]),
        "qbcolor" => Some(&["color"]),
        "iif" => Some(&["expression", "truepart", "falsepart"]),
        "choose" | "switch" | "array" => None,
        _ => return None,
    })
}

pub(crate) fn collection_parameters(member: &str) -> Option<&'static [&'static str]> {
    match member {
        "add" => Some(&["item", "key", "before", "after"]),
        _ => Some(&["index"]),
    }
}

/// The arguments of one library call.
pub(crate) struct Args(Vec<Value>);

impl Args {
    pub fn optional(&self, at: usize) -> Option<&Value> {
        self.0.get(at).filter(|v| !matches!(v, Value::Missing))
    }

    pub fn required(&self, at: usize) -> Result<&Value> {
        self.optional(at)
            .ok_or_else(|| Fault::new(fault::NOT_OPTIONAL))
    }

    pub fn len(&self) -> usize {
        self.0.len()
    }
}

/// Conversions of arguments, with objects taken at their default values.
impl Interpreter<'_, '_> {
    pub(crate) fn arg(&mut self, args: &Args, at: usize) -> Result<Value> {
        let value = args.required(at)?.clone();
        self.let_value(value)
    }

    pub(crate) fn arg_or(&mut self, args: &Args, at: usize, default: Value) -> Result<Value> {
        match args.optional(at) {
            Some(v) => {
                let v = v.clone();
                self.let_value(v)
            }
            None => Ok(default),
        }
    }

    pub(crate) fn number(&mut self, args: &Args, at: usize) -> Result<f64> {
        let value = self.arg(args, at)?;
        coerce::to_f64(&value, &self.env)
    }

    pub(crate) fn long(&mut self, args: &Args, at: usize) -> Result<i64> {
        let value = self.arg(args, at)?;
        Ok(i64::from(coerce::to_i32(&value, &self.env)?))
    }

    pub(crate) fn long_or(&mut self, args: &Args, at: usize, default: i64) -> Result<i64> {
        match args.optional(at) {
            Some(_) => self.long(args, at),
            None => Ok(default),
        }
    }

    pub(crate) fn units_arg(&mut self, args: &Args, at: usize) -> Result<Vec<u16>> {
        let value = self.arg(args, at)?;
        coerce::to_units(&value, &self.env)
    }

    pub(crate) fn string_arg(&mut self, args: &Args, at: usize) -> Result<String> {
        let value = self.arg(args, at)?;
        coerce::to_string(&value, &self.env)
    }

    pub(crate) fn string_or(&mut self, args: &Args, at: usize, default: &str) -> Result<String> {
        match args.optional(at) {
            Some(_) => self.string_arg(args, at),
            None => Ok(default.to_owned()),
        }
    }

    /// A copy of an array argument.
    pub(crate) fn array_arg(&mut self, args: &Args, at: usize) -> Result<Array> {
        match args.required(at)? {
            Value::Array(a) => Ok((**a).clone()),
            _ => Err(Fault::new(fault::TYPE_MISMATCH)),
        }
    }

    pub(crate) fn text_value(&mut self, units: Vec<u16>) -> Result<Value> {
        self.reserve(units.len() * 2)?;
        Ok(self.env.units(units))
    }

    fn type_name(&self, value: &Value) -> String {
        match value {
            Value::Empty => "Empty",
            Value::Null => "Null",
            Value::Boolean(_) => "Boolean",
            Value::Byte(_) => "Byte",
            Value::Integer(_) => "Integer",
            Value::Long(_) => "Long",
            Value::LongLong(_) => "LongLong",
            Value::Single(_) => "Single",
            Value::Double(_) => "Double",
            Value::Currency(_) => "Currency",
            Value::Date(_) => "Date",
            Value::Decimal(_) => "Decimal",
            Value::String(_) => "String",
            Value::Error(_) | Value::Missing => "Error",
            Value::Object(None) => "Nothing",
            Value::Object(Some(Object::Collection(_))) => "Collection",
            Value::Object(Some(Object::Err)) => "ErrObject",
            Value::Object(Some(Object::Host(o))) => o.class,
            Value::Object(Some(Object::Instance(i))) => {
                return self.program.modules[i.module].name.clone()
            }
            Value::Record(r) => return self.program.records[r.def].key.clone(),
            Value::Array(a) => {
                let element = match &a.elem {
                    Type::Variant => "Variant",
                    Type::Boolean => "Boolean",
                    Type::Byte => "Byte",
                    Type::Integer => "Integer",
                    Type::Long => "Long",
                    Type::LongLong => "LongLong",
                    Type::Single => "Single",
                    Type::Double => "Double",
                    Type::Currency => "Currency",
                    Type::Date => "Date",
                    Type::String | Type::Fixed(_) => "String",
                    _ => "Object",
                };
                return format!("{element}()");
            }
        }
        .to_owned()
    }

    /// The bounds of the array an argument names, without copying it.
    fn argument_bounds(
        &mut self,
        frame: &mut Frame,
        argument: Option<&Argument>,
    ) -> Result<Option<Vec<Bound>>> {
        let Some(Argument::Value(expr) | Argument::ByVal(expr)) = argument else {
            return Err(Fault::new(fault::NOT_OPTIONAL));
        };
        let held = |v: &Value| match v {
            Value::Array(a) => Some(a.bounds.clone()),
            _ => None,
        };
        match self.base(frame, expr)? {
            Base::Place(place) => self.look(&place, held),
            Base::Value(value) => Ok(held(&value)),
            _ => Err(Fault::new(fault::TYPE_MISMATCH)),
        }
    }

    /// A call of a library procedure or a use of a library constant; `None`
    /// when the library has no such name.
    pub(crate) fn builtin(
        &mut self,
        frame: &mut Frame,
        key: &str,
        arguments: &[Argument],
    ) -> Result<Option<Value>> {
        if let Some(value) = constants::value(key, &self.env) {
            if !arguments.is_empty() {
                return Err(Fault::new(fault::TYPE_MISMATCH));
            }
            return Ok(Some(value));
        }
        if REFUSED.contains(&key) {
            return Err(Fault::refused(key));
        }
        match key {
            "err" if arguments.is_empty() => return Ok(Some(Value::Object(Some(Object::Err)))),
            "isarray" => {
                let held = self.argument_bounds(frame, arguments.first())?;
                return Ok(Some(Value::Boolean(held.is_some())));
            }
            "lbound" | "ubound" => {
                let bounds = self
                    .argument_bounds(frame, arguments.first())?
                    .ok_or_else(|| Fault::new(fault::TYPE_MISMATCH))?;
                let dimension = match arguments.get(1) {
                    Some(Argument::Value(e)) => self.integer(frame, e)?,
                    _ => 1,
                };
                let bound = usize::try_from(dimension - 1)
                    .ok()
                    .and_then(|i| bounds.get(i))
                    .ok_or_else(|| Fault::new(fault::SUBSCRIPT))?;
                let n = if key == "lbound" {
                    bound.lower
                } else {
                    bound.upper()
                };
                return Ok(Some(Value::Long(
                    i32::try_from(n).map_err(|_| Fault::new(fault::OVERFLOW))?,
                )));
            }
            // These look at the value itself, not an object's default.
            "ismissing" | "typename" | "vartype" => {
                let [Argument::Value(expr) | Argument::ByVal(expr)] = arguments else {
                    return Err(Fault::new(fault::WRONG_ARGUMENTS));
                };
                let value = self.eval(frame, expr)?;
                return Ok(Some(match key {
                    "ismissing" => Value::Boolean(matches!(value, Value::Missing)),
                    "typename" => {
                        let name = self.type_name(&value);
                        self.env.text(&name)
                    }
                    _ => Value::Integer(value.var_type()),
                }));
            }
            _ => {}
        }
        let Some(names) = parameters(key) else {
            return Ok(None);
        };
        let values = self.named_values(frame, arguments, names)?;
        if names.is_some_and(|n| values.len() > n.len()) {
            return Err(Fault::new(fault::WRONG_ARGUMENTS));
        }
        self.library(key, Args(values)).map(Some)
    }

    fn library(&mut self, key: &str, args: Args) -> Result<Value> {
        if let Some(value) = self.text_function(key, &args)? {
            return Ok(value);
        }
        if let Some(value) = self.number_function(key, &args)? {
            return Ok(value);
        }
        if let Some(value) = self.date_function(key, &args)? {
            return Ok(value);
        }
        self.interaction(key, &args)
    }

    fn interaction(&mut self, key: &str, args: &Args) -> Result<Value> {
        Ok(match key {
            "msgbox" => {
                let prompt = self.string_arg(args, 0)?;
                let buttons = self.long_or(args, 1, 0)?;
                let title = self.string_or(args, 2, "")?;
                let buttons = i32::try_from(buttons).map_err(|_| Fault::new(fault::OVERFLOW))?;
                Value::Long(self.host.message_box(&prompt, buttons, &title)?)
            }
            "inputbox" => {
                let prompt = self.string_arg(args, 0)?;
                let title = self.string_or(args, 1, "")?;
                let default = self.string_or(args, 2, "")?;
                let answer = self.host.input_box(&prompt, &title, &default)?;
                self.reserve(answer.len() * 2)?;
                self.env.text(&answer)
            }
            "doevents" => {
                self.host.do_events();
                Value::Integer(0)
            }
            "beep" => Value::Empty,
            "error" => {
                let number = match args.optional(0) {
                    Some(_) => self.long(args, 0)?,
                    None => i64::from(self.err.number),
                };
                let number = i32::try_from(number).map_err(|_| Fault::new(fault::OVERFLOW))?;
                let text = if number == 0 {
                    ""
                } else {
                    fault::description(number)
                };
                self.env.text(text)
            }
            "isempty" => Value::Boolean(matches!(args.required(0)?, Value::Empty)),
            "isnull" => Value::Boolean(matches!(args.required(0)?, Value::Null)),
            "iserror" => Value::Boolean(matches!(args.required(0)?, Value::Error(_))),
            "isobject" => Value::Boolean(matches!(args.required(0)?, Value::Object(_))),
            "isnumeric" => Value::Boolean(match args.required(0)? {
                Value::Empty => true,
                Value::String(s) => coerce::parse_number(&s.to_text()).is_some_and(f64::is_finite),
                Value::Date(_) => false,
                v => v.is_numeric_kind(),
            }),
            "isdate" => Value::Boolean(match args.required(0)? {
                Value::Date(_) => true,
                Value::String(s) => {
                    crate::date::parse(&s.to_text(), crate::date::day_first(&self.env.short_date))
                        .is_some()
                }
                _ => false,
            }),
            "rgb" => {
                let mut channel = |at| -> Result<i64> {
                    let n = self.long(args, at)?;
                    if n < 0 {
                        return Err(Fault::new(fault::BAD_CALL));
                    }
                    Ok(n.min(255))
                };
                let (red, green, blue) = (channel(0)?, channel(1)?, channel(2)?);
                Value::Long((red | green << 8 | blue << 16) as i32)
            }
            "qbcolor" => {
                let n = self.long(args, 0)?;
                let colour = usize::try_from(n)
                    .ok()
                    .and_then(|i| constants::QUICKBASIC_COLOURS.get(i))
                    .ok_or_else(|| Fault::new(fault::BAD_CALL))?;
                Value::Long(*colour)
            }
            "iif" => {
                let holds = match self.arg(args, 0)? {
                    Value::Null => false,
                    v => coerce::to_bool(&v, &self.env)?,
                };
                args.required(if holds { 1 } else { 2 })?.clone()
            }
            "choose" => {
                let n = self.long(args, 0)?;
                usize::try_from(n)
                    .ok()
                    .filter(|&n| n >= 1 && n < args.len())
                    .and_then(|n| args.optional(n).cloned())
                    .unwrap_or(Value::Null)
            }
            "switch" => {
                if !args.len().is_multiple_of(2) {
                    return Err(Fault::new(fault::BAD_CALL));
                }
                let mut answer = Value::Null;
                for pair in 0..args.len() / 2 {
                    let holds = match self.arg(args, pair * 2)? {
                        Value::Null => false,
                        v => coerce::to_bool(&v, &self.env)?,
                    };
                    if holds {
                        answer = args.required(pair * 2 + 1)?.clone();
                        break;
                    }
                }
                answer
            }
            "array" => self.array_of(args.0.clone(), Type::Variant)?,
            _ => return Err(Fault::new(fault::NOT_DEFINED)),
        })
    }
}
