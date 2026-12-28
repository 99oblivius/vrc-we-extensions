//! OSC messages.

use crate::*;

use serde::{Deserialize, Serialize};

/// An OSC message.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct OscMessage {
    pub addr: String,
    pub args: Vec<OscArg>,
}

/// The longest OSC address, in bytes.
pub const OSC_ADDR_MAX: usize = 256;

/// The largest OSC message an extension can send, encoded, in bytes.
pub const OSC_MESSAGE_MAX: usize = 4096;

/// The most addresses in `osc_read`, and in `osc_write`.
pub const OSC_PREFIXES_MAX: usize = 16;

/// What the address of every avatar parameter starts with.
pub const OSC_PARAMETERS: &str = "/avatar/parameters/";

impl OscMessage {
    /// A message with one argument. [`arg`](Self::arg) adds more.
    pub fn new(addr: impl Into<String>, arg: impl Into<OscArg>) -> Self {
        Self {
            addr: addr.into(),
            args: vec![arg.into()],
        }
    }

    pub fn arg(mut self, arg: impl Into<OscArg>) -> Self {
        self.args.push(arg.into());
        self
    }

    /// The avatar parameter it is about, if its address is one's.
    pub fn parameter(&self) -> Option<&str> {
        self.addr.strip_prefix(OSC_PARAMETERS)
    }

    /// Its size when encoded, in bytes.
    pub fn encoded_len(&self) -> usize {
        let string = |len: usize| (len + 4) & !3;
        string(self.addr.len())
            + string(1 + self.args.len())
            + self
                .args
                .iter()
                .map(|a| match a {
                    OscArg::Bool(_) => 0,
                    OscArg::Int(_) | OscArg::Float(_) => 4,
                    OscArg::Text(t) => string(t.len()),
                })
                .sum::<usize>()
    }

    /// Whether the client sends it: a valid address without patterns, finite
    /// numbers, no NUL in texts, and at most [`OSC_MESSAGE_MAX`] bytes.
    pub fn fits(&self) -> bool {
        is_osc_address(&self.addr)
            && self.args.iter().all(|a| match a {
                OscArg::Float(f) => f.is_finite(),
                OscArg::Text(t) => !t.contains('\0'),
                OscArg::Bool(_) | OscArg::Int(_) => true,
            })
            && self.encoded_len() <= OSC_MESSAGE_MAX
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum OscArg {
    Bool(bool),
    Int(i32),
    Float(f32),
    Text(String),
}

impl OscArg {
    /// The number, whether it was sent as an int or a float.
    pub fn as_f32(&self) -> Option<f32> {
        match self {
            Self::Int(n) => Some(*n as f32),
            Self::Float(n) => Some(*n),
            Self::Bool(_) | Self::Text(_) => None,
        }
    }

    pub fn as_bool(&self) -> Option<bool> {
        match self {
            Self::Bool(on) => Some(*on),
            _ => None,
        }
    }

    pub fn as_str(&self) -> Option<&str> {
        match self {
            Self::Text(text) => Some(text),
            _ => None,
        }
    }
}

impl From<bool> for OscArg {
    fn from(on: bool) -> Self {
        Self::Bool(on)
    }
}

impl From<i32> for OscArg {
    fn from(n: i32) -> Self {
        Self::Int(n)
    }
}

impl From<f32> for OscArg {
    fn from(n: f32) -> Self {
        Self::Float(n)
    }
}

impl From<&str> for OscArg {
    fn from(text: &str) -> Self {
        Self::Text(text.to_owned())
    }
}

impl From<String> for OscArg {
    fn from(text: String) -> Self {
        Self::Text(text)
    }
}
