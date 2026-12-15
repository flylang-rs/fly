use core::fmt;

use flylang_common::address::Address;
use flylang_diagnostics::{Diagnostics, additions::Note};

pub type InterpreterResult<T> = Result<T, InterpreterError>;

#[derive(Debug, Clone)]
pub enum InterpreterError {
    StackUnderflow {
        operation: &'static str,
        address: Address,
    },
    UnknownVariable {
        name: String,
        address: Address,
    },
    NotCallable {
        found: &'static str,
        address: Address,
    },
    WrongArgumentCount {
        expected: usize,
        got: usize,
        address: Address,
    },
    TypeMismatch {
        operation: &'static str,
        lhs: &'static str,
        rhs: &'static str,
        address: Address,
    },
    ExpectedBoolean {
        operation: &'static str,
        found: &'static str,
        address: Address,
    },
    InvalidNumber {
        value: String,
        address: Address,
    },
    InvalidJumpTarget {
        address: Address,
    },
}

impl flylang_diagnostics::error::DiagnosticsReport for InterpreterError {
    fn render(&self) -> String {
        let mut report = String::new();

        match self {
            InterpreterError::StackUnderflow { operation, address } => {
                Diagnostics {}.error_ext(
                    &mut report,
                    &format!("stack underflow while executing `{operation}`",),
                    address,
                    &[Note::new(address.clone(), "here")],
                    &[],
                );
            }
            InterpreterError::UnknownVariable { name, address } => {
                Diagnostics {}.error_ext(
                    &mut report,
                    &format!("unknown variable `{name}`",),
                    address,
                    &[Note::new(address.clone(), "here")],
                    &[],
                );
            }
            InterpreterError::NotCallable { found, address } => {
                Diagnostics {}.error_ext(
                    &mut report,
                    &format!("value of type `{found}` is not callable",),
                    address,
                    &[Note::new(address.clone(), "here")],
                    &[],
                );
            }
            InterpreterError::WrongArgumentCount {
                expected,
                got,
                address,
            } => {
                Diagnostics {}.error_ext(
                    &mut report,
                    &format!("wrong argument count: expected {expected}, got {got}",),
                    address,
                    &[Note::new(address.clone(), "here")],
                    &[],
                );
            }
            InterpreterError::TypeMismatch {
                operation,
                lhs,
                rhs,
                address,
            } => {
                Diagnostics {}.error_ext(
                    &mut report,
                    &format!("incompatible types for `{operation}`: `{lhs}` and `{rhs}`",),
                    address,
                    &[Note::new(address.clone(), "here")],
                    &[],
                );
            }
            InterpreterError::ExpectedBoolean {
                operation,
                found,
                address,
            } => {
                Diagnostics {}.error_ext(
                    &mut report,
                    &format!("`{operation}` expected a boolean, got `{found}`",),
                    address,
                    &[Note::new(address.clone(), "here")],
                    &[],
                );
            }
            InterpreterError::InvalidNumber { value, address } => {
                Diagnostics {}.error_ext(
                    &mut report,
                    &format!("invalid number literal `{value}`",),
                    address,
                    &[Note::new(address.clone(), "here")],
                    &[],
                );
            }
            InterpreterError::InvalidJumpTarget { address } => {
                Diagnostics {}.error_ext(
                    &mut report,
                    "unresolved jump target",
                    address,
                    &[Note::new(address.clone(), "here")],
                    &[],
                );
            }
        }

        report
    }
}
