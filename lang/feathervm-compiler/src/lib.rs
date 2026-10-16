use feathervm_definitions::block::{BlockValue, Closure, JumpTarget, Op};
use feathervm_definitions::resolve::resolve_labels;
use flylang_common::address::Address;
use flylang_common::spanned::Spanned;
use flylang_parser::ast::{
    DivisionKind, ExprKind, Expression, Function, If, Statement, StatementKind, While,
};
use log::debug;

mod value;

/// Labels of the innermost loop that is being compiled right now.
/// Used to translate `break` and `continue` into jumps.
#[derive(Debug, Clone)]
struct LoopLabels {
    break_label: String,
    continue_label: String,
}

pub struct Compiler {
    /// Monotonic label id generator. Ids are unique for the whole compiler run.
    next_label_id: usize,
    /// Stack of enclosing loops (innermost last).
    /// Taken (cleared) at every compilation-unit boundary
    /// See [`Compiler::compile`] - so `break` inside a function defined inside a loop can't see that loop.
    loop_stack: Vec<LoopLabels>,
}

impl Compiler {
    pub fn new() -> Self {
        Compiler {
            next_label_id: 0,
            loop_stack: Vec::new(),
        }
    }

    /// Compile one compilation unit - a top-level program or a function body -
    /// into a flat instruction stream with all labels resolved to addresses.
    ///
    /// The unit is self-contained: jumps never cross unit boundaries (a closure
    /// body is resolved inside its own `compile` call, its labels live in
    /// `Closure::body`'s address space).
    pub fn compile(&mut self, ast: &[Statement]) -> Result<Vec<BlockValue>, String> {
        // AST shouldn't be empty, so we can work safely with address info.
        assert!(!ast.is_empty());

        // Isolate loop context: a unit compiled inside a loop (a closure body)
        // must not resolve `break`/`continue` against the outer loop.
        let outer_loops = std::mem::take(&mut self.loop_stack);

        let result = self.compile_unit(ast);

        self.loop_stack = outer_loops;

        result
    }

    fn compile_unit(&mut self, ast: &[Statement]) -> Result<Vec<BlockValue>, String> {
        // Stage 1: emit symbolic code, statement by statement.
        let mut code: Vec<BlockValue> = Vec::new();

        for i in ast {
            code.extend(self.compile_statement(i)?);
        }

        // Stage 2: Sometimes the code doesn't end with a Return operation. Add it.
        let ends_with_return = matches!(code.last().map(|x| &x.value), Some(Op::Return));

        if !ends_with_return {
            let return_address = {
                let first = ast.first().map(|x| x.address.clone()).unwrap();
                let last = ast.last().map(|x| &x.address).unwrap();

                first.merge(last)
            };

            code.push(BlockValue::new(Op::Return, return_address));
        }

        // Stage 3: rewrite symbolic jumps into absolute addresses
        // and strip `Op::Label` pseudo-ops from the instruction stream.
        resolve_labels(code)
    }

    /// Allocate a fresh symbolic label (e.g. `while_end_0007`).
    fn fresh_label(&mut self, hint: &str) -> String {
        let id = self.next_label_id;
        self.next_label_id += 1;

        format!("{hint}_{id:04}")
    }

    /// Build a single spanned operation, reusing the given source address.
    fn op(op: Op, addr: &Address) -> BlockValue {
        BlockValue::new(op, addr.clone())
    }

    fn span_error(&self, message: &str, addr: &Address) -> String {
        format!("{message} (at {}:{:?})", addr.source.filepath, addr.span)
    }

    fn compile_statement(&mut self, statement: &Statement) -> Result<Vec<BlockValue>, String> {
        match &statement.value {
            StatementKind::Expr(spanned) => self.compile_expr(spanned),
            StatementKind::Break => {
                // `break` jumps out of the whole loop...
                let label = self
                    .loop_stack
                    .last()
                    .map(|x| x.break_label.clone())
                    .ok_or_else(|| {
                        self.span_error("`break` outside of a loop", &statement.address)
                    })?;

                Ok(vec![Self::op(
                    Op::Jump(JumpTarget::Label(label)),
                    &statement.address,
                )])
            }
            StatementKind::Continue => {
                // ...and `continue` jumps back to the loop's condition check.
                let label = self
                    .loop_stack
                    .last()
                    .map(|x| x.continue_label.clone())
                    .ok_or_else(|| {
                        self.span_error("`continue` outside of a loop", &statement.address)
                    })?;

                Ok(vec![Self::op(
                    Op::Jump(JumpTarget::Label(label)),
                    &statement.address,
                )])
            }
            StatementKind::VariableDefinition(_) => todo!(),
            StatementKind::Function(function) => {
                self.compile_function(Spanned::new(function, statement.address.clone()))
            }
            StatementKind::If(cond) => self.compile_if(cond, &statement.address),
            StatementKind::While(while_loop) => self.compile_while(while_loop, &statement.address),
            StatementKind::RecordDefinition(_) => todo!(),
            StatementKind::ModuleUsageDeclaration { .. } => todo!(),
            StatementKind::Scope { .. } => todo!(),
            StatementKind::Return { value } => self.compile_return(value),
            StatementKind::NoOp => Ok(vec![]),
        }
    }

    /// ```text
    /// if cond { then } else { other }
    ///
    ///   <cond>
    ///   JumpIfFalse  :else      ; pops the condition
    ///   <then>
    ///   Jump         :end
    /// :else
    ///   <other>
    /// :end
    /// ```
    /// Without an `else` branch the `:else` label and the second jump
    /// disappear, and the condition jump goes straight to `:end`.
    fn compile_if(&mut self, if_stmt: &If, addr: &Address) -> Result<Vec<BlockValue>, String> {
        let mut code = self.compile_expr(&if_stmt.condition)?;

        match &if_stmt.else_body {
            Some(else_body) => {
                let else_label = self.fresh_label("if_else");
                let end_label = self.fresh_label("if_end");

                code.push(Self::op(
                    Op::JumpIfFalse(JumpTarget::Label(else_label.clone())),
                    addr,
                ));
                code.extend(self.compile_statement(&if_stmt.body)?);
                code.push(Self::op(
                    Op::Jump(JumpTarget::Label(end_label.clone())),
                    addr,
                ));
                code.push(Self::op(Op::Label(else_label), addr));
                code.extend(self.compile_statement(else_body)?);
                code.push(Self::op(Op::Label(end_label), addr));
            }
            None => {
                let end_label = self.fresh_label("if_end");

                code.push(Self::op(
                    Op::JumpIfFalse(JumpTarget::Label(end_label.clone())),
                    addr,
                ));
                code.extend(self.compile_statement(&if_stmt.body)?);
                code.push(Self::op(Op::Label(end_label), addr));
            }
        }

        Ok(code)
    }

    /// ```text
    /// while cond { body }
    ///
    /// :loop_start
    ///   <cond>
    ///   JumpIfFalse  :loop_end  ; pops the condition
    ///   <body>
    ///   Jump         :loop_start
    /// :loop_end
    /// ```
    ///
    /// `continue` targets `:loop_start` (the condition is re-evaluated),
    /// `break` targets `:loop_end`.
    fn compile_while(
        &mut self,
        while_stmt: &While,
        addr: &Address,
    ) -> Result<Vec<BlockValue>, String> {
        let start_label = self.fresh_label("while_start");
        let end_label = self.fresh_label("while_end");

        let mut code = vec![Self::op(Op::Label(start_label.clone()), addr)];
        code.extend(self.compile_expr(&while_stmt.condition)?);
        code.push(Self::op(
            Op::JumpIfFalse(JumpTarget::Label(end_label.clone())),
            addr,
        ));

        // Body sees this loop for `break`/`continue`.
        self.loop_stack.push(LoopLabels {
            break_label: end_label.clone(),
            continue_label: start_label.clone(),
        });
        let body = self.compile_statement(&while_stmt.body);
        self.loop_stack.pop();

        code.extend(body?);

        code.push(Self::op(Op::Jump(JumpTarget::Label(start_label)), addr));
        code.push(Self::op(Op::Label(end_label), addr));

        Ok(code)
    }

    fn load_value(&mut self, expr: &Expression) -> Result<Vec<BlockValue>, String> {
        self.compile_expr(expr)
    }

    fn compile_return(&mut self, expr: &Expression) -> Result<Vec<BlockValue>, String> {
        let mut value = self.compile_expr(expr)?;

        value.push(BlockValue::new(Op::Return, expr.address.clone()));

        Ok(value)
    }

    fn compile_expr(&mut self, statement: &Expression) -> Result<Vec<BlockValue>, String> {
        match &statement.value {
            ExprKind::Add(a, b) => self.compile_binary(Op::Add, a, b, statement),
            ExprKind::Mul(a, b) => self.compile_binary(Op::Mul, a, b, statement),
            ExprKind::Sub(a, b) => self.compile_binary(Op::Sub, a, b, statement),
            ExprKind::Div(a, b, dk) => {
                let op = match dk {
                    DivisionKind::Neutral => Op::Div,
                    DivisionKind::RoundingUp => Op::DivRoundUp,
                    DivisionKind::RoundingDown => Op::DivRoundDown,
                };

                self.compile_binary(op, a, b, statement)
            }
            ExprKind::Mod(a, b) => self.compile_binary(Op::Mod, a, b, statement),
            // Comparison operators
            ExprKind::Equals(a, b) => self.compile_binary(Op::Equals, a, b, statement),
            ExprKind::NotEquals(a, b) => self.compile_binary(Op::NotEquals, a, b, statement),
            ExprKind::Greater(a, b) => self.compile_binary(Op::Greater, a, b, statement),
            ExprKind::GreaterOrEquals(a, b) => {
                self.compile_binary(Op::GreaterOrEquals, a, b, statement)
            }
            ExprKind::Less(a, b) => self.compile_binary(Op::Less, a, b, statement),
            ExprKind::LessOrEquals(a, b) => self.compile_binary(Op::LessOrEquals, a, b, statement),
            // Logical operators (strict, like in the TTE: both operands are
            // evaluated and must be booleans - no short-circuiting needed).
            ExprKind::And(a, b) => self.compile_binary(Op::And, a, b, statement),
            ExprKind::Or(a, b) => self.compile_binary(Op::Or, a, b, statement),
            ExprKind::Not(a) => {
                let mut code = self.load_value(a)?;
                code.push(Self::op(Op::Not, &statement.address));

                Ok(code)
            }
            ExprKind::Number(nr) => Ok(vec![Self::op(
                Op::PushNumber(nr.clone()),
                &statement.address,
            )]),
            ExprKind::String(st) => Ok(vec![Self::op(
                Op::PushString(st.clone()),
                &statement.address,
            )]),
            ExprKind::True => Ok(vec![Self::op(Op::PushBool(true), &statement.address)]),
            ExprKind::False => Ok(vec![Self::op(Op::PushBool(false), &statement.address)]),
            ExprKind::Identifier(id) => Ok(vec![Self::op(
                Op::LoadName(id.to_string()),
                &statement.address,
            )]),
            ExprKind::Assignment { name, value } => {
                let mut result = self.compile_expr(value)?;

                result.push(Self::op(
                    Op::Define(
                        name.value
                            .as_id()
                            .expect("Expected identifier as variable name.")
                            .into(),
                    ),
                    &statement.address,
                ));

                Ok(result)
            }
            ExprKind::Block(statements) => {
                // Blocks are compiled inline: their statements land in the
                // surrounding flat instruction stream, so loops/conditions
                // inside the block use the same label address space.
                let mut code = Vec::new();

                for stmt in statements {
                    code.extend(self.compile_statement(stmt)?);
                }

                Ok(code)
            }
            ExprKind::Call { callee, parameters } => {
                let mut code = self.load_value(callee)?;

                let param_len = parameters.len();

                for parameter in parameters {
                    code.extend(self.compile_expr(parameter)?);
                }

                code.push(Self::op(Op::Call(param_len), &statement.address));

                Ok(code)
            }
            ExprKind::Nil => Ok(vec![Self::op(Op::PushNil, &statement.address)]),
            kind => todo!("Compile other expression kinds: {kind:?}"),
        }
    }

    /// `<lhs> <rhs> <op>` - operands are pushed left to right.
    fn compile_binary(
        &mut self,
        op: Op,
        a: &Expression,
        b: &Expression,
        statement: &Expression,
    ) -> Result<Vec<BlockValue>, String> {
        let mut code = self.load_value(a)?;
        code.extend(self.load_value(b)?);
        code.push(Self::op(op, &statement.address));

        Ok(code)
    }

    fn compile_function(&mut self, func: Spanned<&Function>) -> Result<Vec<BlockValue>, String> {
        let (func, addr) = (func.value, func.address);

        let name = match &func.name.value {
            ExprKind::Identifier(id) => id,
            kind => todo!("Function name is complex: {kind:?}"),
        };

        let body = match &func.body.value {
            StatementKind::Expr(spanned) => match &spanned.value {
                ExprKind::Block(bk) => bk,
                _ => unreachable!("Function body is not a block expression"),
            },
            _ => unreachable!("Function body is not an expression"),
        };

        let arglist: Vec<_> = func
            .arguments
            .iter()
            .map(|x| match x.value.as_id() {
                Some(x) => x.to_string(),
                None => panic!("Expected identifier as argument, got: {:?}", x),
            })
            .collect();

        debug!("Argument list: {arglist:?}");

        // Function bodies are their own compilation units: `compile` resolves
        // their labels and returns a flat, ready-to-run stream.
        let body_compiled = self.compile(body)?;

        let closure = Op::Closure(Closure {
            body: body_compiled,
            arguments: arglist,
        });

        let mut result = vec![];

        result.push(BlockValue::new(closure, addr.clone()));
        result.push(BlockValue::new(Op::Define(name.clone()), addr));

        Ok(result)
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use feathervm_definitions::block::JumpTarget;
    use flylang_common::source::Source;

    use super::*;

    fn compile(source: &str) -> Vec<BlockValue> {
        let ast = flylang_lexparse_glue::parse_source(Arc::new(Source::new(
            "test.fly".to_string(),
            source.to_string(),
        )))
        .expect("source should parse");

        Compiler::new()
            .compile(&ast)
            .expect("source should compile")
    }

    fn jump_target(block: &BlockValue) -> Option<&JumpTarget> {
        match &block.value {
            Op::Jump(target) | Op::JumpIfFalse(target) => Some(target),
            _ => None,
        }
    }

    fn address(target: &JumpTarget) -> usize {
        match target {
            JumpTarget::Address(a) => *a,
            JumpTarget::Label(name) => {
                panic!("label `{name}` was not resolved")
            }
        }
    }

    /// Indices of all jump instructions in the compiled program.
    fn jumps(code: &[BlockValue]) -> Vec<(usize, &JumpTarget)> {
        code.iter()
            .enumerate()
            .filter_map(|(i, b)| jump_target(b).map(|t| (i, t)))
            .collect()
    }

    #[test]
    fn code_contains_no_labels_or_symbolic_jumps() {
        let code = compile("i = 0\nwhile i < 3 {\n i = i + 1\n}\n");

        assert!(
            !code.iter().any(|x| matches!(x.value, Op::Label(_))),
            "label pseudo-ops must be stripped before the VM sees the code"
        );
        assert!(
            jumps(&code)
                .iter()
                .all(|(_, t)| matches!(t, JumpTarget::Address(_))),
            "every jump must reference an absolute address"
        );
    }

    #[test]
    fn while_condition_falls_through_and_back_edge_is_backward() {
        //   0 PushNumber 0
        //   1 Define i
        //   2 LoadName i          <- loop_start
        //   3 PushNumber 3
        //   4 Less
        //   5 JumpIfFalse -> 11   <- loop_end
        //   6 LoadName i
        //   7 PushNumber 1
        //   8 Add
        //   9 Define i
        //  10 Jump -> 2           <- back edge
        //  11 Return
        let code = compile("i = 0\nwhile i < 3 {\n i = i + 1\n}\n");

        let all = jumps(&code);
        assert_eq!(
            all.len(),
            2,
            "a plain loop has a condition jump and a back edge"
        );

        let (cond_index, cond_target) = all[0];
        let (back_index, back_target) = all[1];

        assert!(matches!(code[cond_index].value, Op::JumpIfFalse(_)));
        assert!(matches!(code[back_index].value, Op::Jump(_)));

        let loop_start = address(back_target);
        let loop_end = address(cond_target);

        // `i = 0` occupies addresses 0..=1, so the condition begins at 2.
        assert_eq!(loop_start, 2, "back edge re-evaluates the condition");
        assert_eq!(cond_index, loop_start + 3, "Less is the last condition op");
        assert_eq!(
            loop_end,
            back_index + 1,
            "the loop ends right after the back edge"
        );
        assert!(loop_start < cond_index, "condition is entered at the top");
        assert!(back_index < loop_end, "back edge stays inside the loop");
    }

    #[test]
    fn break_and_continue_target_loop_end_and_start() {
        let code = compile(
            "i = 0\nwhile i < 3 {\n if i == 1 { continue }\n if i == 2 { break }\n i = i + 1\n}\n",
        );

        let all = jumps(&code);

        // The back edge is the last jump of the loop body.
        let (back_index, back_target) = all
            .iter()
            .copied()
            .filter(|(i, _)| matches!(code[*i].value, Op::Jump(_)))
            .max_by_key(|(i, _)| *i)
            .expect("a loop always has a back edge");

        let loop_start = address(back_target);
        let loop_end = back_index + 1;

        // `continue` is an unconditional jump to the loop start (the back edge
        // targets the same address, so there must be two of them).
        let continue_jumps: Vec<_> = all
            .iter()
            .copied()
            .filter(|(i, t)| matches!(code[*i].value, Op::Jump(_)) && address(t) == loop_start)
            .collect();

        assert_eq!(continue_jumps.len(), 2, "back edge + `continue`");

        let continue_index = continue_jumps
            .iter()
            .map(|(i, _)| *i)
            .find(|i| *i != back_index)
            .expect("`continue` is the jump to the loop start that isn't the back edge");

        // `break` is an unconditional jump straight past the loop.
        let break_index = all
            .iter()
            .copied()
            .find(|(i, t)| {
                matches!(code[*i].value, Op::Jump(_)) && address(t) == loop_end && *i != back_index
            })
            .map(|(i, _)| i)
            .expect("`break` should jump past the loop");

        // Both `break` and `continue` fire from inside the loop body...
        assert!(loop_start < continue_index && continue_index < break_index);
        assert!(break_index < back_index, "back edge closes the body");
        // ...and the condition jump still exits at `loop_end`.
        assert!(
            all.iter().any(
                |(i, t)| matches!(code[*i].value, Op::JumpIfFalse(_)) && address(t) == loop_end
            )
        );
    }

    #[test]
    fn closure_bodies_are_resolved_as_their_own_unit() {
        let code = compile("func f(n) {\n i = 0\n while i < n {\n i = i + 1\n }\n return i\n}\n");

        // The top level is just `Closure` + `Define` + `Return`.
        let closure = code
            .iter()
            .find_map(|b| match &b.value {
                Op::Closure(c) => Some(c),
                _ => None,
            })
            .expect("the function definition should emit a closure");

        assert!(
            !closure.body.iter().any(|x| matches!(x.value, Op::Label(_))),
            "closure body must be label-free"
        );

        let body_jumps: Vec<_> = closure.body.iter().filter_map(jump_target).collect();

        assert!(
            !body_jumps.is_empty(),
            "the loop inside the function must leave jumps behind"
        );
        assert!(
            body_jumps
                .iter()
                .all(|t| matches!(t, JumpTarget::Address(_))),
            "closure-body jumps must be resolved against the closure's own addresses"
        );
    }

    #[test]
    fn break_outside_a_loop_is_a_compile_error() {
        let ast = flylang_lexparse_glue::parse_source(Arc::new(Source::new(
            "test.fly".to_string(),
            "break\n".to_string(),
        )))
        .expect("source should parse");

        let error = Compiler::new().compile(&ast).unwrap_err();

        assert!(error.contains("break"), "got: {error}");
    }

    #[test]
    fn break_does_not_leak_into_a_function_body() {
        // The loop stack must be cleared at the function-body boundary.
        let ast = flylang_lexparse_glue::parse_source(Arc::new(Source::new(
            "test.fly".to_string(),
            "while 1 < 2 {\n func f() { break }\n}\n".to_string(),
        )))
        .expect("source should parse");

        let error = Compiler::new().compile(&ast).unwrap_err();

        assert!(error.contains("break"), "got: {error}");
    }
}
