use std::sync::RwLock;

use dumpster::{TraceWith, Visitor, sync::Gc};
use feathervm_definitions::block::BlockValue;

use crate::realm::Realm;

#[derive(Clone)]
pub struct Function {
    pub params: Vec<String>,
    pub body: Vec<BlockValue>,
    pub closure_realm: Gc<RwLock<Realm>>,
}

// SAFETY: `body` only contains bytecode operands, which hold no garbage-collected
// references.
unsafe impl<V: Visitor> TraceWith<V> for Function {
    fn accept(&self, visitor: &mut V) -> Result<(), ()> {
        self.closure_realm.accept(visitor)
    }
}

impl core::fmt::Debug for Function {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("Function")
            .field("params", &self.params)
            .field("body_len", &self.body.len())
            .field("closure_realm", &"...")
            .finish()
    }
}
