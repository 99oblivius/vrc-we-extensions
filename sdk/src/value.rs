//! Values, and the shapes that describe them.

use crate::*;

use serde::{Deserialize, Serialize};

/// A value in a script.
///
/// It converts from `bool`, numbers, text, a `Vec` of any of these, and an
/// `Option`, whose `None` becomes [`Value::None`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum Value {
    /// An optional argument that was left out, a field that was never set, or
    /// nothing found.
    None,
    Bool(bool),
    Number(f64),
    Text(String),
    List(Vec<Value>),
    /// In insertion order. Entries that hold none are dropped.
    Map(Vec<(String, Value)>),
}

impl From<bool> for Value {
    fn from(value: bool) -> Self {
        Self::Bool(value)
    }
}

impl From<f64> for Value {
    fn from(value: f64) -> Self {
        Self::Number(value)
    }
}

impl From<f32> for Value {
    fn from(value: f32) -> Self {
        Self::Number(value.into())
    }
}

impl From<i32> for Value {
    fn from(value: i32) -> Self {
        Self::Number(value.into())
    }
}

impl From<u32> for Value {
    fn from(value: u32) -> Self {
        Self::Number(value.into())
    }
}

/// Exact up to 2⁵³.
impl From<usize> for Value {
    fn from(value: usize) -> Self {
        Self::Number(value as f64)
    }
}

impl<T: Into<Value>> From<Vec<T>> for Value {
    fn from(items: Vec<T>) -> Self {
        Self::List(items.into_iter().map(Into::into).collect())
    }
}

impl<T: Into<Value>> From<Option<T>> for Value {
    fn from(value: Option<T>) -> Self {
        value.map_or(Self::None, Into::into)
    }
}

impl From<&str> for Value {
    fn from(value: &str) -> Self {
        Self::Text(value.to_owned())
    }
}

impl From<String> for Value {
    fn from(value: String) -> Self {
        Self::Text(value)
    }
}

/// The type of a [`Value`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Type {
    None,
    Bool,
    Number,
    Text,
    List,
    Map,
}

impl Value {
    pub fn as_bool(&self) -> Option<bool> {
        match self {
            Value::Bool(on) => Some(*on),
            _ => None,
        }
    }

    pub fn as_f64(&self) -> Option<f64> {
        match self {
            Value::Number(n) => Some(*n),
            _ => None,
        }
    }

    pub fn as_str(&self) -> Option<&str> {
        match self {
            Value::Text(text) => Some(text),
            _ => None,
        }
    }

    pub fn as_list(&self) -> Option<&[Value]> {
        match self {
            Value::List(items) => Some(items),
            _ => None,
        }
    }

    /// The value under `key` in a map.
    pub fn get(&self, key: &str) -> Option<&Value> {
        match self {
            Value::Map(entries) => entries.iter().find(|(k, _)| k == key).map(|(_, v)| v),
            _ => None,
        }
    }

    pub fn ty(&self) -> Type {
        match self {
            Value::None => Type::None,
            Value::Bool(_) => Type::Bool,
            Value::Number(_) => Type::Number,
            Value::Text(_) => Type::Text,
            Value::List(_) => Type::List,
            Value::Map(_) => Type::Map,
        }
    }
}

/// What a field, a parameter or a result can hold. The client checks every
/// value against it, and clamps numbers to their range.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub enum Shape {
    /// No value, for a method that returns nothing or a signal that carries
    /// nothing. Fields and parameters can't use it.
    #[default]
    None,
    Bool,
    Number(Option<Range>),
    /// Up to `max` bytes of UTF-8.
    Text {
        max: usize,
    },
    /// Up to `max` items of the same shape.
    List {
        item: Box<Shape>,
        max: usize,
    },
    /// A list with exactly these items.
    Tuple(Vec<Shape>),
    /// Up to `max` keys, with values of the same shape.
    Map {
        value: Box<Shape>,
        max: usize,
    },
    /// A map with these keys only, each with its own shape. A key can be left
    /// out.
    Record(Vec<(String, Shape)>),
}

/// The longest text, in bytes. Also the longest key of a map.
pub const TEXT_MAX: usize = 4096;

/// The most items in a list or a map.
pub const LIST_MAX: usize = 1024;

/// How deep lists and maps can nest: a list of lists is 2.
pub const DEPTH_MAX: usize = 2;

/// The most numbers, booleans and texts in one value, or in all arguments of
/// one call.
pub const VALUES_MAX: usize = 16384;

impl Shape {
    /// Any number.
    pub fn number() -> Self {
        Self::Number(None)
    }

    /// A number from `min` to `max`, both included.
    pub fn between(min: f64, max: f64) -> Self {
        Self::Number(Some(Range::new(min, max)))
    }

    /// Text of up to `max` bytes.
    pub fn text(max: usize) -> Self {
        Self::Text { max }
    }

    /// A list of up to `max` items.
    pub fn list(item: Shape, max: usize) -> Self {
        Self::List {
            item: Box::new(item),
            max,
        }
    }

    pub fn ty(&self) -> Type {
        match self {
            Shape::None => Type::None,
            Shape::Bool => Type::Bool,
            Shape::Number(_) => Type::Number,
            Shape::Text { .. } => Type::Text,
            Shape::List { .. } | Shape::Tuple(_) => Type::List,
            Shape::Map { .. } | Shape::Record(_) => Type::Map,
        }
    }

    /// Whether its values can contain text.
    pub fn holds_text(&self) -> bool {
        match self {
            Shape::Text { .. } => true,
            Shape::List { item, .. } => item.holds_text(),
            Shape::Tuple(items) => items.iter().any(Shape::holds_text),
            // Its keys are text.
            Shape::Map { .. } => true,
            Shape::Record(fields) => fields.iter().any(|(_, s)| s.holds_text()),
            Shape::None | Shape::Bool | Shape::Number(_) => false,
        }
    }

    /// The most numbers, booleans and texts it can hold, with a map's keys.
    pub(crate) fn leaves(&self) -> usize {
        match self {
            Shape::None => 0,
            Shape::Bool | Shape::Number(_) | Shape::Text { .. } => 1,
            Shape::List { item, max } => item.leaves().saturating_mul(*max),
            Shape::Tuple(items) => items.iter().map(Shape::leaves).sum(),
            Shape::Map { value, max } => (1 + value.leaves()).saturating_mul(*max),
            Shape::Record(fields) => fields.iter().map(|(_, s)| s.leaves()).sum(),
        }
    }

    /// How deep its lists and maps nest.
    pub(crate) fn depth(&self) -> usize {
        match self {
            Shape::List { item, .. } => 1 + item.depth(),
            Shape::Tuple(items) => 1 + items.iter().map(Shape::depth).max().unwrap_or(0),
            Shape::Map { value, .. } => 1 + value.depth(),
            Shape::Record(fields) => 1 + fields.iter().map(|(_, s)| s.depth()).max().unwrap_or(0),
            _ => 0,
        }
    }

    /// Whether it is valid: within the limits, with ordered ranges and unique
    /// keys, and no empty tuple or record.
    pub(crate) fn sound(&self) -> bool {
        match self {
            Shape::None | Shape::Bool | Shape::Number(None) => true,
            Shape::Number(Some(r)) => r.min.is_finite() && r.max.is_finite() && r.min <= r.max,
            Shape::Text { max } => *max <= TEXT_MAX,
            Shape::List { item, max } => {
                *max <= LIST_MAX && !matches!(**item, Shape::None) && item.sound()
            }
            Shape::Tuple(items) => {
                !items.is_empty()
                    && items.len() <= LIST_MAX
                    && items.iter().all(|i| !matches!(i, Shape::None) && i.sound())
            }
            Shape::Map { value, max } => {
                *max <= LIST_MAX && !matches!(**value, Shape::None) && value.sound()
            }
            Shape::Record(fields) => {
                !fields.is_empty()
                    && fields.len() <= LIST_MAX
                    && fields.iter().enumerate().all(|(i, (key, shape))| {
                        key.len() <= TEXT_MAX
                            && fields[..i].iter().all(|(k, _)| k != key)
                            && !matches!(shape, Shape::None)
                            && shape.sound()
                    })
            }
        }
    }

    /// Checks a value the extension sent, and clamps its numbers. None is
    /// always allowed. `name` is used in the error.
    pub fn check_result(&self, name: &str, value: Value) -> Result<Value, CheckError> {
        match value {
            Value::None => Ok(Value::None),
            value => self.check(name, value),
        }
    }

    /// Checks a value and clamps its numbers. `name` is used in the error.
    pub fn check(&self, name: &str, value: Value) -> Result<Value, CheckError> {
        let ty = self.ty();
        if value.ty() != ty {
            return Err(CheckError::Type {
                name: name.to_owned(),
                expected: ty,
                got: value.ty(),
            });
        }
        match (self, value) {
            (Shape::Number(_), Value::Number(n)) if !n.is_finite() => {
                Err(CheckError::NotFinite(name.to_owned()))
            }
            (Shape::Number(range), Value::Number(n)) => {
                Ok(Value::Number(range.map_or(n, |r| n.clamp(r.min, r.max))))
            }
            (Shape::Text { max }, Value::Text(t)) if t.len() > *max => Err(CheckError::TooLong {
                name: name.to_owned(),
                max: *max,
            }),
            (Shape::List { max, .. }, Value::List(items)) if items.len() > *max => {
                Err(CheckError::TooMany {
                    name: name.to_owned(),
                    max: *max,
                })
            }
            (Shape::List { item, .. }, Value::List(items)) => items
                .into_iter()
                .map(|v| item.check(name, v))
                .collect::<Result<_, _>>()
                .map(Value::List),
            (Shape::Tuple(shapes), Value::List(items)) if items.len() != shapes.len() => {
                Err(CheckError::Length {
                    name: name.to_owned(),
                    expected: shapes.len(),
                    got: items.len(),
                })
            }
            (Shape::Tuple(shapes), Value::List(items)) => shapes
                .iter()
                .zip(items)
                .map(|(s, v)| s.check(name, v))
                .collect::<Result<_, _>>()
                .map(Value::List),
            (Shape::Map { max, .. }, Value::Map(entries)) if entries.len() > *max => {
                Err(CheckError::TooMany {
                    name: name.to_owned(),
                    max: *max,
                })
            }
            (Shape::Map { value, .. }, Value::Map(entries)) => {
                Self::check_entries(name, entries, |key| {
                    if key.len() > TEXT_MAX {
                        return Err(CheckError::TooLong {
                            name: name.to_owned(),
                            max: TEXT_MAX,
                        });
                    }
                    Ok(&**value)
                })
            }
            (Shape::Record(fields), Value::Map(entries)) => {
                Self::check_entries(name, entries, |key| {
                    fields
                        .iter()
                        .find(|(k, _)| k == key)
                        .map(|(_, shape)| shape)
                        .ok_or_else(|| CheckError::Key {
                            name: name.to_owned(),
                            key: key.to_owned(),
                        })
                })
            }
            (_, value) => Ok(value),
        }
    }
}

impl Shape {
    /// Checks each entry of a map against the shape `shape_of` gives for its
    /// key.
    fn check_entries<'a>(
        name: &str,
        entries: Vec<(String, Value)>,
        shape_of: impl Fn(&str) -> Result<&'a Shape, CheckError>,
    ) -> Result<Value, CheckError> {
        let mut checked = Vec::with_capacity(entries.len());
        for (key, value) in entries {
            let shape = shape_of(&key)?;
            if value != Value::None {
                checked.push((key, shape.check(name, value)?));
            }
        }
        Ok(Value::Map(checked))
    }
}

impl Value {
    /// Whether it contains text, including the keys of a map.
    pub fn holds_text(&self) -> bool {
        match self {
            Value::Text(_) => true,
            Value::List(items) => items.iter().any(Value::holds_text),
            Value::Map(entries) => !entries.is_empty(),
            Value::None | Value::Bool(_) | Value::Number(_) => false,
        }
    }
}

/// A range of numbers, both ends included.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Range {
    pub min: f64,
    pub max: f64,
}

impl Range {
    pub const fn new(min: f64, max: f64) -> Self {
        Self { min, max }
    }
}
