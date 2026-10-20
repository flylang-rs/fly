use feathervm_definitions::block::BlockValue;

pub struct Interpreter {
    code: Vec<BlockValue>,

    pc: usize,
}

impl Interpreter {
    pub fn new(code: Vec<BlockValue>) -> Self {
        Self { code, pc: 0 }
    }
}
