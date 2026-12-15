use std::{cmp::Ordering, collections::VecDeque, sync::RwLock};

use dumpster::sync::Gc;
use feathervm_definitions::block::{BlockValue, JumpTarget, Op};
use flylang_common::address::Address;

mod error;
mod realm;
mod runtime;
mod value;

pub use error::{InterpreterError, InterpreterResult};
use log::debug;
pub use value::Value;

use crate::{
    realm::{Realm, SharedRealm},
    value::Function,
};

pub struct Interpreter {
    code: Vec<BlockValue>,

    world: SharedRealm,
}

impl Interpreter {
    pub fn new(code: Vec<BlockValue>) -> Self {
        let builtins = Gc::new(RwLock::new(Realm::new()));

        runtime::print::init(&builtins);

        let world = Gc::new(RwLock::new(Realm::dive(Gc::clone(&builtins))));

        Self { code, world }
    }

    pub fn world(&self) -> &SharedRealm {
        &self.world
    }

    pub fn run(&mut self) -> InterpreterResult<Value> {
        // `execute_code` borrows the instruction stream while `self` is mutated
        // (calls, native functions). Move the top-level program out for the
        // duration of the run instead of borrowing `self.code` directly.
        let code = std::mem::take(&mut self.code);
        let world = Gc::clone(&self.world);

        let result = self.execute_code(&code, world);

        self.code = code;

        result
    }

    fn execute_code(
        &mut self,
        code: &[BlockValue],
        realm: SharedRealm,
    ) -> InterpreterResult<Value> {
        let mut stack: VecDeque<Value> = VecDeque::new();
        let mut pc = 0usize;

        while pc < code.len() {
            let instruction = &code[pc];
            let address = &instruction.address;

            match &instruction.value {
                Op::PushNumber(nr) => {
                    let value = if nr.contains(['.', 'e', 'E']) {
                        Value::Real(nr.parse::<f64>().map_err(|_| {
                            InterpreterError::InvalidNumber {
                                value: nr.clone(),
                                address: address.clone(),
                            }
                        })?)
                    } else {
                        Value::Integer(nr.parse::<i128>().map_err(|_| {
                            InterpreterError::InvalidNumber {
                                value: nr.clone(),
                                address: address.clone(),
                            }
                        })?)
                    };

                    stack.push_back(value);
                }
                Op::PushString(st) => stack.push_back(Value::String(st.clone())),
                Op::PushNil => stack.push_back(Value::Nil),
                Op::PushBool(b) => stack.push_back(Value::Bool(*b)),
                Op::Pop => {
                    // TODO: Naming: operation is currently `&'static str` for error reporting,
                    // I should consider making a method for Op that returns operation name rather than specifying it manually.
                    pop(&mut stack, "Pop", address)?;
                }

                Op::Define(name) => {
                    let value = pop(&mut stack, "Define", address)?;
                    realm.write().unwrap().define(name, value);
                }
                Op::LoadName(name) => {
                    let value = realm.read().unwrap().lookup(name).ok_or_else(|| {
                        InterpreterError::UnknownVariable {
                            name: name.clone(),
                            address: address.clone(),
                        }
                    })?;

                    stack.push_back(value);
                }
                Op::Closure(closure) => {
                    let function = Function {
                        params: closure.arguments.clone(),
                        body: closure.body.clone(),
                        closure_realm: Gc::clone(&realm),
                    };

                    stack.push_back(Value::Function(Gc::new(function)));
                }

                Op::Return => {
                    return Ok(stack.pop_back().unwrap_or(Value::Nil));
                }
                Op::Label(_) => {
                    debug!("Label encountered, they are stripped in compiler (`resolve_labels`)");
                }
                Op::Jump(target) => {
                    pc = jump_address(target, address)?;
                    continue;
                }
                Op::JumpIfFalse(target) => {
                    let condition = pop_bool(&mut stack, "JumpIfFalse", address)?;

                    if !condition {
                        pc = jump_address(target, address)?;
                        continue;
                    }
                }

                Op::Call(arity) => {
                    let (callee, args) = pop_call(&mut stack, *arity, address)?;
                    let result = self.call_value(callee, args, address)?;

                    stack.push_back(result);
                }

                Op::Add => {
                    let (lhs, rhs) = pop_pair(&mut stack, "Add", address)?;
                    stack.push_back(add_values(lhs, rhs, address)?);
                }
                Op::Sub => {
                    let (lhs, rhs) = pop_pair(&mut stack, "Sub", address)?;
                    stack.push_back(numeric_binary(
                        "Sub",
                        lhs,
                        rhs,
                        address,
                        |a, b| Value::Integer(a - b),
                        |a, b| Value::Real(a - b),
                    )?);
                }
                Op::Mul => {
                    let (lhs, rhs) = pop_pair(&mut stack, "Mul", address)?;
                    stack.push_back(mul_values(lhs, rhs, address)?);
                }
                Op::Div => {
                    let (lhs, rhs) = pop_pair(&mut stack, "Div", address)?;
                    stack.push_back(numeric_binary(
                        "Div",
                        lhs,
                        rhs,
                        address,
                        |a, b| Value::Real(a as f64 / b as f64),
                        |a, b| Value::Real(a / b),
                    )?);
                }
                Op::DivRoundUp => {
                    let (lhs, rhs) = pop_pair(&mut stack, "DivRoundUp", address)?;
                    stack.push_back(numeric_binary(
                        "DivRoundUp",
                        lhs,
                        rhs,
                        address,
                        |a, b| Value::Integer(a / b + i128::from(a % b != 0)),
                        |a, b| Value::Real((a / b).ceil()),
                    )?);
                }
                Op::DivRoundDown => {
                    let (lhs, rhs) = pop_pair(&mut stack, "DivRoundDown", address)?;
                    stack.push_back(numeric_binary(
                        "DivRoundDown",
                        lhs,
                        rhs,
                        address,
                        |a, b| Value::Integer(a / b),
                        |a, b| Value::Real((a / b).floor()),
                    )?);
                }
                Op::Mod => {
                    let (lhs, rhs) = pop_pair(&mut stack, "Mod", address)?;
                    stack.push_back(numeric_binary(
                        "Mod",
                        lhs,
                        rhs,
                        address,
                        |a, b| Value::Integer(a % b),
                        |a, b| Value::Real(a % b),
                    )?);
                }

                Op::BitShiftLeft => {
                    let (lhs, rhs) = pop_pair(&mut stack, "BitShiftLeft", address)?;
                    stack.push_back(integer_binary(
                        "BitShiftLeft",
                        lhs,
                        rhs,
                        address,
                        |a, b| Value::Integer(a << b),
                    )?);
                }
                Op::BitShiftRight => {
                    let (lhs, rhs) = pop_pair(&mut stack, "BitShiftRight", address)?;
                    stack.push_back(integer_binary(
                        "BitShiftRight",
                        lhs,
                        rhs,
                        address,
                        |a, b| Value::Integer(a >> b),
                    )?);
                }
                Op::BitAnd => {
                    let (lhs, rhs) = pop_pair(&mut stack, "BitAnd", address)?;
                    stack.push_back(integer_binary("BitAnd", lhs, rhs, address, |a, b| {
                        Value::Integer(a & b)
                    })?);
                }
                Op::BitOr => {
                    let (lhs, rhs) = pop_pair(&mut stack, "BitOr", address)?;
                    stack.push_back(integer_binary("BitOr", lhs, rhs, address, |a, b| {
                        Value::Integer(a | b)
                    })?);
                }
                Op::BitXor => {
                    let (lhs, rhs) = pop_pair(&mut stack, "BitXor", address)?;
                    stack.push_back(integer_binary("BitXor", lhs, rhs, address, |a, b| {
                        Value::Integer(a ^ b)
                    })?);
                }
                Op::BitNot => {
                    let value = pop(&mut stack, "BitNot", address)?;

                    match value {
                        Value::Integer(i) => stack.push_back(Value::Integer(!i)),
                        other => {
                            return Err(InterpreterError::TypeMismatch {
                                operation: "BitNot",
                                lhs: other.type_name(),
                                rhs: "integer",
                                address: address.clone(),
                            });
                        }
                    }
                }

                Op::Equals
                | Op::NotEquals
                | Op::Greater
                | Op::GreaterOrEquals
                | Op::Less
                | Op::LessOrEquals => {
                    let op = match &instruction.value {
                        Op::Equals => "Equals",
                        Op::NotEquals => "NotEquals",
                        Op::Greater => "Greater",
                        Op::GreaterOrEquals => "GreaterOrEquals",
                        Op::Less => "Less",
                        Op::LessOrEquals => "LessOrEquals",
                        _ => unreachable!(),
                    };

                    let (lhs, rhs) = pop_pair(&mut stack, op, address)?;
                    stack.push_back(compare_values(op, lhs, rhs, address)?);
                }

                Op::And | Op::Or => {
                    let op = if matches!(&instruction.value, Op::And) {
                        "And"
                    } else {
                        "Or"
                    };

                    let (lhs, rhs) = pop_pair(&mut stack, op, address)?;
                    stack.push_back(logical_binary(op, lhs, rhs, address)?);
                }
                Op::Not => {
                    let value = pop_bool(&mut stack, "Not", address)?;
                    stack.push_back(Value::Bool(!value));
                }
            }

            pc += 1;
        }

        Ok(stack.pop_back().unwrap_or(Value::Nil))
    }

    fn call_value(
        &mut self,
        callee: Value,
        args: Vec<Value>,
        address: &Address,
    ) -> InterpreterResult<Value> {
        match callee {
            Value::Native(native) => native(self, &args),
            Value::Function(function) => {
                if function.params.len() != args.len() {
                    return Err(InterpreterError::WrongArgumentCount {
                        expected: function.params.len(),
                        got: args.len(),
                        address: address.clone(),
                    });
                }

                let mut call_realm = Realm::dive(Gc::clone(&function.closure_realm));

                for (name, value) in function.params.iter().zip(args) {
                    call_realm.values_mut().insert(name.clone(), value);
                }

                let call_realm = Gc::new(RwLock::new(call_realm));

                self.execute_code(&function.body, call_realm)
            }
            other => Err(InterpreterError::NotCallable {
                found: other.type_name(),
                address: address.clone(),
            }),
        }
    }
}

fn pop(
    stack: &mut VecDeque<Value>,
    operation: &'static str,
    address: &Address,
) -> InterpreterResult<Value> {
    stack
        .pop_back()
        .ok_or_else(|| InterpreterError::StackUnderflow {
            operation,
            address: address.clone(),
        })
}

fn pop_pair(
    stack: &mut VecDeque<Value>,
    operation: &'static str,
    address: &Address,
) -> InterpreterResult<(Value, Value)> {
    // Right operand was pushed last.
    let rhs = pop(stack, operation, address)?;
    let lhs = pop(stack, operation, address)?;

    Ok((lhs, rhs))
}

fn pop_bool(
    stack: &mut VecDeque<Value>,
    operation: &'static str,
    address: &Address,
) -> InterpreterResult<bool> {
    match pop(stack, operation, address)? {
        Value::Bool(b) => Ok(b),
        other => Err(InterpreterError::ExpectedBoolean {
            operation,
            found: other.type_name(),
            address: address.clone(),
        }),
    }
}

fn pop_call(
    stack: &mut VecDeque<Value>,
    arity: usize,
    address: &Address,
) -> InterpreterResult<(Value, Vec<Value>)> {
    if stack.len() < arity + 1 {
        return Err(InterpreterError::StackUnderflow {
            operation: "Call",
            address: address.clone(),
        });
    }

    let args_start = stack.len() - arity;

    let args = stack.drain(args_start..).collect::<Vec<_>>();
    let callee = stack.pop_back().expect("checked length above");

    Ok((callee, args))
}

fn jump_address(target: &JumpTarget, address: &Address) -> InterpreterResult<usize> {
    match target {
        JumpTarget::Address(address) => Ok(*address),
        JumpTarget::Label(_) => Err(InterpreterError::InvalidJumpTarget {
            address: address.clone(),
        }),
    }
}

#[derive(Clone, Copy)]
enum Numeric {
    Integer(i128),
    Real(f64),
}

impl Numeric {
    fn as_real(self) -> f64 {
        match self {
            Numeric::Integer(i) => i as f64,
            Numeric::Real(r) => r,
        }
    }
}

fn numeric_pair(lhs: &Value, rhs: &Value) -> Option<(Numeric, Numeric)> {
    let lhs = match lhs {
        Value::Integer(i) => Numeric::Integer(*i),
        Value::Real(r) => Numeric::Real(*r),
        _ => return None,
    };

    let rhs = match rhs {
        Value::Integer(i) => Numeric::Integer(*i),
        Value::Real(r) => Numeric::Real(*r),
        _ => return None,
    };

    Some((lhs, rhs))
}

fn numeric_binary(
    operation: &'static str,
    lhs: Value,
    rhs: Value,
    address: &Address,
    integer_op: impl FnOnce(i128, i128) -> Value,
    real_op: impl FnOnce(f64, f64) -> Value,
) -> InterpreterResult<Value> {
    match numeric_pair(&lhs, &rhs) {
        Some((Numeric::Integer(a), Numeric::Integer(b))) => Ok(integer_op(a, b)),
        Some((a, b)) => Ok(real_op(a.as_real(), b.as_real())),
        None => Err(type_mismatch(operation, &lhs, &rhs, address)),
    }
}

fn integer_binary(
    operation: &'static str,
    lhs: Value,
    rhs: Value,
    address: &Address,
    op: impl FnOnce(i128, i128) -> Value,
) -> InterpreterResult<Value> {
    match (lhs, rhs) {
        (Value::Integer(a), Value::Integer(b)) => Ok(op(a, b)),
        (lhs, rhs) => Err(type_mismatch(operation, &lhs, &rhs, address)),
    }
}

fn add_values(lhs: Value, rhs: Value, address: &Address) -> InterpreterResult<Value> {
    match (&lhs, &rhs) {
        (Value::String(a), Value::String(b)) => {
            let mut result = String::with_capacity(a.len() + b.len());
            result.push_str(a);
            result.push_str(b);

            Ok(Value::String(result))
        }
        _ => numeric_binary(
            "Add",
            lhs,
            rhs,
            address,
            |a, b| Value::Integer(a + b),
            |a, b| Value::Real(a + b),
        ),
    }
}

fn mul_values(lhs: Value, rhs: Value, address: &Address) -> InterpreterResult<Value> {
    match (&lhs, &rhs) {
        (Value::String(s), Value::Integer(count)) => {
            Ok(Value::String(s.repeat((*count).max(0) as usize)))
        }
        _ => numeric_binary(
            "Mul",
            lhs,
            rhs,
            address,
            |a, b| Value::Integer(a * b),
            |a, b| Value::Real(a * b),
        ),
    }
}

fn numeric_cmp(lhs: &Value, rhs: &Value) -> Option<Ordering> {
    match (lhs, rhs) {
        (Value::Integer(a), Value::Integer(b)) => Some(a.cmp(b)),
        (Value::Integer(a), Value::Real(b)) => (*a as f64).partial_cmp(b),
        (Value::Real(a), Value::Integer(b)) => a.partial_cmp(&(*b as f64)),
        (Value::Real(a), Value::Real(b)) => a.partial_cmp(b),
        (Value::String(a), Value::String(b)) => Some(a.cmp(b)),
        _ => None,
    }
}

fn values_equal(lhs: &Value, rhs: &Value) -> Option<bool> {
    match (lhs, rhs) {
        (Value::Nil, Value::Nil) => Some(true),
        (Value::Bool(a), Value::Bool(b)) => Some(a == b),
        (Value::Integer(a), Value::Integer(b)) => Some(a == b),
        (Value::Integer(a), Value::Real(b)) => Some(*a as f64 == *b),
        (Value::Real(a), Value::Integer(b)) => Some(*a == *b as f64),
        (Value::Real(a), Value::Real(b)) => Some(a == b),
        (Value::String(a), Value::String(b)) => Some(a == b),
        (Value::Function(a), Value::Function(b)) => Some(Gc::as_ptr(a) == Gc::as_ptr(b)),
        _ => None,
    }
}

fn compare_values(
    operation: &'static str,
    lhs: Value,
    rhs: Value,
    address: &Address,
) -> InterpreterResult<Value> {
    let result = match operation {
        "Equals" => values_equal(&lhs, &rhs),
        "NotEquals" => values_equal(&lhs, &rhs).map(|x| !x),
        _ => numeric_cmp(&lhs, &rhs).map(|ordering| match operation {
            "Greater" => ordering == Ordering::Greater,
            "GreaterOrEquals" => ordering != Ordering::Less,
            "Less" => ordering == Ordering::Less,
            "LessOrEquals" => ordering != Ordering::Greater,
            _ => unreachable!(),
        }),
    };

    result
        .map(Value::Bool)
        .ok_or_else(|| type_mismatch(operation, &lhs, &rhs, address))
}

fn logical_binary(
    operation: &'static str,
    lhs: Value,
    rhs: Value,
    address: &Address,
) -> InterpreterResult<Value> {
    match (lhs, rhs) {
        (Value::Bool(a), Value::Bool(b)) => Ok(Value::Bool(if operation == "And" {
            a && b
        } else {
            a || b
        })),
        (lhs, rhs) => Err(type_mismatch(operation, &lhs, &rhs, address)),
    }
}

fn type_mismatch(
    operation: &'static str,
    lhs: &Value,
    rhs: &Value,
    address: &Address,
) -> InterpreterError {
    InterpreterError::TypeMismatch {
        operation,
        lhs: lhs.type_name(),
        rhs: rhs.type_name(),
        address: address.clone(),
    }
}
