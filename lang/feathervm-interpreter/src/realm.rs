use std::{borrow::Cow, collections::BTreeMap, sync::RwLock};

use dumpster::{Trace, sync::Gc};

use crate::value::Value;

pub type SharedRealm = Gc<RwLock<Realm>>;

/// Realm (context or environment) is a place where runtime objects are stored.
///
/// Realms form a chain: every nested realm has a parent it falls back to when
/// a name is looked up. This is how lexical scoping and closures are modelled.
#[derive(Debug, Clone, Trace)]
pub struct Realm {
    values: BTreeMap<String, Value>,
    pub parent: Option<SharedRealm>,
}

impl Default for Realm {
    fn default() -> Self {
        Self::new()
    }
}

impl Realm {
    pub fn new() -> Self {
        Self {
            values: BTreeMap::new(),
            parent: None,
        }
    }

    /// Enter a new level of the realm chain, hanging it off `shared_realm`.
    pub fn dive(shared_realm: SharedRealm) -> Self {
        Self {
            values: BTreeMap::new(),
            parent: Some(shared_realm),
        }
    }

    pub fn is_root(&self) -> bool {
        self.parent.is_none()
    }

    pub fn into_values(self) -> BTreeMap<String, Value> {
        self.values
    }

    pub fn values(&self) -> &BTreeMap<String, Value> {
        &self.values
    }

    pub fn values_mut(&mut self) -> &mut BTreeMap<String, Value> {
        &mut self.values
    }

    pub fn lookup_ref(&self, term: &str) -> Option<Cow<'_, Value>> {
        if let Some(val) = self.values.get(term) {
            return Some(Cow::Borrowed(val));
        }

        // Look the parent up while holding its read lock, but return an owned
        // copy: the borrow can't outlive the temporary lock guard.
        let parent = self.parent.as_ref()?;
        let parent = parent.read().unwrap();

        Some(Cow::Owned(parent.lookup_ref(term)?.into_owned()))
    }

    pub fn lookup(&self, term: &str) -> Option<Value> {
        self.lookup_ref(term).map(Cow::into_owned)
    }

    /// Walk up the realm chain and overwrite the first existing binding.
    ///
    /// Returns `false` if the name doesn't exist anywhere in the chain.
    pub fn write_existing(&mut self, name: &str, value: Value) -> bool {
        if self.values.contains_key(name) {
            self.values.insert(name.to_owned(), value);
            true
        } else if let Some(parent) = &self.parent {
            parent.write().unwrap().write_existing(name, value)
        } else {
            false
        }
    }

    /// Assign a value: update an existing binding if there is one, otherwise create it locally.
    pub fn define(&mut self, name: &str, value: Value) {
        if !self.write_existing(name, value.clone()) {
            self.values.insert(name.to_owned(), value);
        }
    }
}
