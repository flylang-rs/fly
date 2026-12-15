use std::ops::Deref;

use dumpster::{TraceWith, Visitor};

use crate::{Interpreter, error::InterpreterResult, value::Value};

pub mod print;

pub type RustInteropFnInner = fn(&mut Interpreter, args: &[Value]) -> InterpreterResult<Value>;

/// A native (Rust) function callable from Fly code.
#[derive(Clone, Copy)]
pub struct RustInteropFn {
    inner: RustInteropFnInner,
}

// SAFETY: a plain function pointer holds no garbage-collected references.
unsafe impl<V: Visitor> TraceWith<V> for RustInteropFn {
    fn accept(&self, _visitor: &mut V) -> Result<(), ()> {
        Ok(())
    }
}

impl Deref for RustInteropFn {
    type Target = RustInteropFnInner;

    fn deref(&self) -> &Self::Target {
        &self.inner
    }
}

impl RustInteropFn {
    pub fn new(inner: RustInteropFnInner) -> Self {
        Self { inner }
    }
}

impl core::fmt::Debug for RustInteropFn {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str("RustInteropFn(...)")
    }
}
