use crate::{
    Interpreter, error::InterpreterResult, realm::SharedRealm, runtime::RustInteropFn, value::Value,
};

fn inner_print(_interpreter: &mut Interpreter, args: &[Value]) -> InterpreterResult<Value> {
    let rendered = args
        .iter()
        .map(Value::to_display_string)
        .collect::<Vec<_>>()
        .join(" ");

    println!("{rendered}");

    Ok(Value::Nil)
}

pub fn init(builtins: &SharedRealm) {
    builtins.write().unwrap().values_mut().insert(
        String::from("print"),
        Value::Native(RustInteropFn::new(inner_print)),
    );
}
