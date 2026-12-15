use dumpster::{Trace, sync::Gc};

use crate::runtime::RustInteropFn;

pub mod function;

pub use function::Function;

#[derive(Clone, Trace)]
pub enum Value {
    Nil,
    Bool(bool),
    Integer(i128),
    Real(f64),
    String(String),
    Function(Gc<Function>),
    Native(RustInteropFn),
}

impl Value {
    pub fn type_name(&self) -> &'static str {
        match self {
            Value::Nil => "nil",
            Value::Bool(_) => "bool",
            Value::Integer(_) => "integer",
            Value::Real(_) => "real",
            Value::String(_) => "string",
            Value::Function(_) => "function",
            Value::Native(_) => "native",
        }
    }

    pub fn as_integer(&self) -> Option<i128> {
        if let Value::Integer(i) = self {
            Some(*i)
        } else {
            None
        }
    }

    pub fn as_real(&self) -> Option<f64> {
        if let Value::Real(f) = self {
            Some(*f)
        } else {
            None
        }
    }

    pub fn as_bool(&self) -> Option<bool> {
        if let Value::Bool(b) = self {
            Some(*b)
        } else {
            None
        }
    }

    pub fn as_string(&self) -> Option<&str> {
        if let Value::String(s) = self {
            Some(s)
        } else {
            None
        }
    }

    pub fn as_function(&self) -> Option<&Gc<Function>> {
        if let Value::Function(f) = self {
            Some(f)
        } else {
            None
        }
    }

    pub fn as_native(&self) -> Option<&RustInteropFn> {
        if let Value::Native(n) = self {
            Some(n)
        } else {
            None
        }
    }

    /// Human-readable representation used by `print`.
    pub fn to_display_string(&self) -> String {
        match self {
            Value::Nil => "nil".to_string(),
            Value::Bool(b) => b.to_string(),
            Value::Integer(i) => i.to_string(),
            Value::Real(r) => r.to_string(),
            Value::String(s) => s.clone(),
            Value::Function(_) => "<function>".to_string(),
            Value::Native(_) => "<native>".to_string(),
        }
    }
}

impl core::fmt::Debug for Value {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Value::Nil => write!(f, "Nil"),
            Value::Bool(b) => write!(f, "Bool({b})"),
            Value::Integer(i) => write!(f, "Integer({i})"),
            Value::Real(r) => write!(f, "Real({r})"),
            Value::String(s) => write!(f, "String({s:?})"),
            Value::Function(func) => write!(f, "Function({func:?})"),
            Value::Native(_) => write!(f, "Native(...)"),
        }
    }
}
