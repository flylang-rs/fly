//! Label resolution: the final lowering step of codegen.
//!
//! The compiler emits jumps symbolically (`Op::Jump(JumpTarget::Label("while_end_0003"))`)
//! together with `Op::Label` pseudo-ops.
//! A compilation unit is a flat instruction stream - either the top-level program or a single closure body;
//! jump targets are addresses local to that unit.
//!
//! [`resolve_labels`] computes the final address of every label, rewrites all jumps
//! to absolute [`JumpTarget::Address`]es and removes the label pseudo-ops, so the VM
//! sees a clean `Vec<BlockValue>` it can run with a plain program counter.

use std::collections::HashMap;

use flylang_common::spanned::Spanned;

use crate::block::{BlockValue, JumpTarget, Op};

/// Resolve all symbolic labels in one compilation unit.
pub fn resolve_labels(mut code: Vec<BlockValue>) -> Result<Vec<BlockValue>, String> {
    // Pass 1: measure every label's final address.
    // Keys are owned because pass 2 drains (moves out of) `code`.
    let mut label_addresses: HashMap<String, usize> = HashMap::new();
    let mut address = 0usize;

    for op in &code {
        if let Op::Label(name) = &op.value {
            if label_addresses.insert(name.clone(), address).is_some() {
                return Err(format!("duplicate label `{name}`"));
            }
        } else {
            address += 1;
        }
    }

    // Pass 2: emit real instructions only, patching jump targets in place.
    // `code` is drained rather than iterated by reference so operands
    // (which are move-only, e.g. `Closure`) don't need cloning.
    let mut resolved = Vec::with_capacity(address);

    for op in code.drain(..) {
        let Spanned {
            value,
            address: span,
        } = op;

        let value = match value {
            Op::Label(_) => continue, // labels take no space in the final stream
            Op::Jump(target) => Op::Jump(patch(&label_addresses, target)?),
            Op::JumpIfFalse(target) => Op::JumpIfFalse(patch(&label_addresses, target)?),
            other => other,
        };

        resolved.push(Spanned::new(value, span));
    }

    debug_assert_eq!(resolved.len(), address, "address accounting is off");

    Ok(resolved)
}

fn patch(labels: &HashMap<String, usize>, target: JumpTarget) -> Result<JumpTarget, String> {
    match target {
        JumpTarget::Label(name) => match labels.get(&name) {
            Some(&addr) => Ok(JumpTarget::Address(addr)),
            None => Err(format!("undefined label `{name}`")),
        },
        // Already resolved (e.g. re-resolving) — pass it through.
        already @ JumpTarget::Address(_) => Ok(already),
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use flylang_common::address::Address;
    use flylang_common::source::Source;

    use super::*;

    fn op(value: Op) -> BlockValue {
        let source = Arc::new(Source::new("test.fly".to_string(), " ".repeat(64)));

        Spanned::new(value, Address { source, span: 0..1 })
    }

    fn jump_address(op: &Op) -> Option<usize> {
        match op {
            Op::Jump(JumpTarget::Address(a)) | Op::JumpIfFalse(JumpTarget::Address(a)) => Some(*a),
            _ => None,
        }
    }

    #[test]
    fn forward_jump_points_past_labels() {
        // 0: PushNil
        // 1: Jump -> second
        // 2: PushNil
        //    :second          (address 3, labels take no slot)
        // 3: Return
        let code = vec![
            op(Op::PushNil),
            op(Op::Jump(JumpTarget::label("second"))),
            op(Op::PushNil),
            op(Op::Label("second".into())),
            op(Op::Return),
        ];

        let resolved = resolve_labels(code).unwrap();

        assert_eq!(resolved.len(), 4, "label pseudo-op must be stripped");
        assert_eq!(jump_address(&resolved[1].value), Some(3));
        assert!(!resolved.iter().any(|x| matches!(x.value, Op::Label(_))));
    }

    #[test]
    fn backward_jump_and_conditional_share_addresses() {
        // :start (0)
        // 0: PushNil
        // 1: JumpIfFalse -> end
        // 2: Jump         -> start
        // :end (3)
        // 3: Return
        let code = vec![
            op(Op::Label("start".into())),
            op(Op::PushNil),
            op(Op::JumpIfFalse(JumpTarget::label("end"))),
            op(Op::Jump(JumpTarget::label("start"))),
            op(Op::Label("end".into())),
            op(Op::Return),
        ];

        let resolved = resolve_labels(code).unwrap();

        assert_eq!(jump_address(&resolved[1].value), Some(3)); // forward, to Return
        assert_eq!(jump_address(&resolved[2].value), Some(0)); // backward, to start
    }

    #[test]
    fn undefined_label_is_an_error() {
        let code = vec![op(Op::Jump(JumpTarget::label("nowhere")))];

        let error = resolve_labels(code).unwrap_err();

        assert!(error.contains("undefined label"), "got: {error}");
    }

    #[test]
    fn duplicate_label_is_an_error() {
        let code = vec![op(Op::Label("same".into())), op(Op::Label("same".into()))];

        let error = resolve_labels(code).unwrap_err();

        assert!(error.contains("duplicate label"), "got: {error}");
    }
}
