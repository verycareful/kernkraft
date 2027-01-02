// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! The values a running macro holds (MS-VBAL section 2.1) and the memory they
//! are charged to.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

use crate::decimal::Decimal;
use crate::host::HostObject;

/// Bytes held by the values of one run. Each value that owns memory holds a
/// [`Charge`] against it, so the count falls again when the value is dropped.
pub(crate) type Meter = Rc<Cell<usize>>;

#[derive(Debug)]
pub(crate) struct Charge {
    meter: Meter,
    bytes: usize,
}

impl Charge {
    pub fn new(meter: &Meter, bytes: usize) -> Self {
        meter.set(meter.get().saturating_add(bytes));
        Self {
            meter: meter.clone(),
            bytes,
        }
    }

    /// Changes what is held, as a container grows or shrinks.
    pub fn resize(&mut self, bytes: usize) {
        self.meter.set(
            self.meter
                .get()
                .saturating_sub(self.bytes)
                .saturating_add(bytes),
        );
        self.bytes = bytes;
    }
}

impl Clone for Charge {
    fn clone(&self) -> Self {
        Self::new(&self.meter, self.bytes)
    }
}

impl Drop for Charge {
    fn drop(&mut self) {
        self.meter.set(self.meter.get().saturating_sub(self.bytes));
    }
}

/// A string of UTF-16 units, as VBA holds it. Copies share the units.
#[derive(Debug, Clone)]
pub(crate) struct Text(Rc<TextData>);

#[derive(Debug)]
struct TextData {
    units: Vec<u16>,
    _charge: Charge,
}

impl Text {
    pub fn new(units: Vec<u16>, meter: &Meter) -> Self {
        let charge = Charge::new(meter, units.len() * 2);
        Self(Rc::new(TextData {
            units,
            _charge: charge,
        }))
    }

    pub fn units(&self) -> &[u16] {
        &self.0.units
    }

    pub fn len(&self) -> usize {
        self.0.units.len()
    }

    pub fn to_text(&self) -> String {
        String::from_utf16_lossy(&self.0.units)
    }
}

/// A declared type (MS-VBAL section 2.2).
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Type {
    Variant,
    Boolean,
    Byte,
    Integer,
    Long,
    LongLong,
    Single,
    Double,
    Currency,
    Date,
    String,
    /// `String * n`.
    Fixed(usize),
    /// `As Object`.
    Object,
    /// An instance of the class module with this index.
    Class(usize),
    Collection,
    /// A type this language does not define, such as `Slide`: an object of
    /// the host.
    Host(Rc<str>),
    /// The `Type` declaration with this index.
    Record(usize),
    /// An array with this element type.
    Array(Box<Type>),
}

impl Type {
    pub fn is_object(&self) -> bool {
        matches!(
            self,
            Self::Object | Self::Class(_) | Self::Collection | Self::Host(_)
        )
    }
}

#[derive(Debug, Clone)]
pub(crate) enum Value {
    Empty,
    Null,
    Boolean(bool),
    Byte(u8),
    Integer(i16),
    Long(i32),
    LongLong(i64),
    Single(f32),
    Double(f64),
    /// Scaled by 10 000.
    Currency(i64),
    /// Days since 1899-12-30.
    Date(f64),
    Decimal(Decimal),
    String(Text),
    /// `None` is `Nothing`.
    Object(Option<Object>),
    /// A `CVErr` value.
    Error(i32),
    Array(Box<Array>),
    Record(Box<Record>),
    /// An `Optional` argument that was left out.
    Missing,
}

/// The `VarType` numbers (MS-VBAL section 6.1.2.7.1.19).
pub(crate) const VT_ARRAY: i16 = 8192;

impl Value {
    pub fn var_type(&self) -> i16 {
        match self {
            Self::Empty => 0,
            Self::Null => 1,
            Self::Integer(_) => 2,
            Self::Long(_) => 3,
            Self::Single(_) => 4,
            Self::Double(_) => 5,
            Self::Currency(_) => 6,
            Self::Date(_) => 7,
            Self::String(_) => 8,
            Self::Object(_) => 9,
            Self::Error(_) | Self::Missing => 10,
            Self::Boolean(_) => 11,
            Self::Decimal(_) => 14,
            Self::Byte(_) => 17,
            Self::LongLong(_) => 20,
            Self::Record(_) => 36,
            Self::Array(array) => VT_ARRAY + type_code(&array.elem),
        }
    }

    pub fn is_numeric_kind(&self) -> bool {
        matches!(
            self,
            Self::Boolean(_)
                | Self::Byte(_)
                | Self::Integer(_)
                | Self::Long(_)
                | Self::LongLong(_)
                | Self::Single(_)
                | Self::Double(_)
                | Self::Currency(_)
                | Self::Date(_)
                | Self::Decimal(_)
        )
    }
}

pub(crate) fn type_code(ty: &Type) -> i16 {
    match ty {
        Type::Variant | Type::Array(_) => 12,
        Type::Boolean => 11,
        Type::Byte => 17,
        Type::Integer => 2,
        Type::Long => 3,
        Type::LongLong => 20,
        Type::Single => 4,
        Type::Double => 5,
        Type::Currency => 6,
        Type::Date => 7,
        Type::String | Type::Fixed(_) => 8,
        Type::Object | Type::Class(_) | Type::Collection | Type::Host(_) => 9,
        Type::Record(_) => 36,
    }
}

/// One dimension of an array.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Bound {
    pub lower: i64,
    pub len: usize,
}

impl Bound {
    pub fn upper(self) -> i64 {
        self.lower + self.len as i64 - 1
    }
}

/// An array, stored with the first subscript changing fastest, as VBA stores
/// it, so `ReDim Preserve` of the last dimension only cuts or extends.
#[derive(Debug, Clone)]
pub(crate) struct Array {
    /// Empty while the array has no dimensions.
    pub bounds: Vec<Bound>,
    pub data: Vec<Value>,
    pub elem: Type,
    /// Declared with dimensions, so `ReDim` may not change it.
    pub fixed: bool,
    pub charge: Charge,
}

impl Array {
    pub fn unallocated(elem: Type, meter: &Meter) -> Self {
        Self {
            bounds: Vec::new(),
            data: Vec::new(),
            elem,
            fixed: false,
            charge: Charge::new(meter, 0),
        }
    }

    /// Where the element with these subscripts lies.
    pub fn offset(&self, subscripts: &[i64]) -> Option<usize> {
        if subscripts.len() != self.bounds.len() || self.bounds.is_empty() {
            return None;
        }
        let mut offset = 0;
        let mut stride = 1;
        for (&index, bound) in subscripts.iter().zip(&self.bounds) {
            let at = usize::try_from(index.checked_sub(bound.lower)?).ok()?;
            if at >= bound.len {
                return None;
            }
            offset += at * stride;
            stride *= bound.len;
        }
        Some(offset)
    }
}

/// A value of a `Type` declaration.
#[derive(Debug, Clone)]
pub(crate) struct Record {
    pub def: usize,
    pub fields: Vec<Value>,
    /// What the fields take, counted against the macro's memory limit.
    pub _charge: Charge,
}

/// How deeply arrays and records may hold one another. Copying and dropping
/// them recurses, so this keeps that within the stack.
pub(crate) const MAX_DEPTH_OF_VALUES: usize = 64;

/// Whether arrays and records nest in `value` more than `room` deep.
pub(crate) fn too_deep(value: &Value, room: usize) -> bool {
    let inner = match value {
        Value::Array(array) => &array.data,
        Value::Record(record) => &record.fields,
        _ => return false,
    };
    room == 0 || inner.iter().any(|v| too_deep(v, room - 1))
}

/// A variable.
#[derive(Debug)]
pub(crate) struct Var {
    pub value: Value,
    pub ty: Type,
    /// `As New`: an object is made when the variable is read as `Nothing`.
    pub auto_new: bool,
}

pub(crate) type Slot = Rc<RefCell<Var>>;

pub(crate) fn slot(value: Value, ty: Type) -> Slot {
    Rc::new(RefCell::new(Var {
        value,
        ty,
        auto_new: false,
    }))
}

/// The fields of an instance that was released and waits for its
/// `Class_Terminate`.
pub(crate) type Released = Rc<RefCell<Vec<(usize, Vec<(String, Slot)>)>>>;

/// An instance of a class module.
#[derive(Debug)]
pub(crate) struct Instance {
    pub module: usize,
    /// The module's variables, by lowercase name.
    pub fields: RefCell<Vec<(String, Slot)>>,
    /// Where the fields go when the last reference is dropped; `None` for a
    /// class without `Class_Terminate`.
    pub released: Option<Released>,
    /// The `Static` variables of its methods, by procedure: each instance
    /// has its own.
    pub statics: RefCell<HashMap<usize, HashMap<String, Slot>>>,
    pub _charge: Charge,
}

impl Instance {
    pub fn field(&self, name: &str) -> Option<Slot> {
        self.fields
            .borrow()
            .iter()
            .find(|(field, _)| field == name)
            .map(|(_, slot)| slot.clone())
    }
}

impl Drop for Instance {
    fn drop(&mut self) {
        let fields = std::mem::take(self.fields.get_mut());
        match &self.released {
            Some(released) => released.borrow_mut().push((self.module, fields)),
            None => bury(
                fields
                    .into_iter()
                    .filter_map(|(_, slot)| Rc::into_inner(slot))
                    .map(|var| var.into_inner().value),
            ),
        }
    }
}

thread_local! {
    /// Values of released objects waiting to be dropped, and whether that is
    /// going on.
    static GRAVE: (RefCell<Vec<Value>>, Cell<bool>) = const {
        (RefCell::new(Vec::new()), Cell::new(false))
    };
}

/// Drops values one after another, so that a long chain of objects does not
/// recurse as deep as it is long.
fn bury(values: impl Iterator<Item = Value>) {
    GRAVE.with(|(waiting, busy)| {
        waiting.borrow_mut().extend(values);
        if busy.replace(true) {
            return;
        }
        loop {
            // The borrow ends before the value is dropped.
            let next = waiting.borrow_mut().pop();
            match next {
                Some(value) => drop(value),
                None => break,
            }
        }
        busy.set(false);
    });
}

/// The built-in `Collection` class (MS-VBAL section 6.1.3.1).
#[derive(Debug)]
pub(crate) struct Collection {
    /// The key, lowercased, and the item.
    pub items: Vec<(Option<String>, Value)>,
    pub charge: Charge,
}

impl Drop for Collection {
    fn drop(&mut self) {
        bury(self.items.drain(..).map(|(_, value)| value));
    }
}

#[derive(Debug, Clone)]
pub(crate) enum Object {
    Instance(Rc<Instance>),
    Host(HostObject),
    Collection(Rc<RefCell<Collection>>),
    /// The `Err` object.
    Err,
}

impl Object {
    /// Whether both name the same object (`Is`).
    pub fn same(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Instance(a), Self::Instance(b)) => Rc::ptr_eq(a, b),
            (Self::Host(a), Self::Host(b)) => a.id == b.id && a.class == b.class,
            (Self::Collection(a), Self::Collection(b)) => Rc::ptr_eq(a, b),
            (Self::Err, Self::Err) => true,
            _ => false,
        }
    }
}
