//! The composite types a connection has checked: for each, the type of
//! every field in the database, which a composite value is written with.
//!
//! sqlx encodes a parameter before it knows the parameter's type, so a
//! composite value cannot be checked against the database's type while it is
//! written. The executor asks the catalog once per connection and type,
//! before it binds the first value of the type, and keeps the answer here.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use rupa_core::custom::CustomType;

/// The checked composite types of one connection. An implementation detail
/// of [`Backend`](crate::Backend).
#[derive(Debug, Default)]
pub struct Composites {
    checked: Mutex<HashMap<CustomType, Arc<[Field]>>>,
}

/// A field of a composite type, as the database has it.
#[cfg_attr(not(feature = "postgres"), allow(dead_code))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Field {
    /// The field's type, which a value of it is sent as.
    pub(crate) oid: u32,
    /// The type it stores: a domain's base type, or the field's type.
    pub(crate) base: u32,
    /// What kind of type the base type is.
    pub(crate) kind: FieldKind,
}

/// The kinds of types a composite's field can be of that a value is
/// written differently to.
#[cfg_attr(not(feature = "postgres"), allow(dead_code))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum FieldKind {
    /// An enum, written as its label.
    Enum,
    /// Another composite type.
    Composite,
    /// Any other type, written as its own values are.
    Other,
}

#[cfg_attr(not(feature = "postgres"), allow(dead_code))]
impl Composites {
    /// The fields of `ty` in the database, once it is checked.
    pub(crate) fn get(&self, ty: &CustomType) -> Option<Arc<[Field]>> {
        self.lock().get(ty).cloned()
    }

    /// Records `fields` as the database's fields of `ty`, which match the
    /// ones it declares.
    pub(crate) fn insert(&self, ty: CustomType, fields: Arc<[Field]>) {
        self.lock().insert(ty, fields);
    }

    /// The types. Every update is a single map operation, so one that
    /// panicked leaves a valid map behind and a poisoned lock is still
    /// usable, as the statement caches of the drivers do.
    fn lock(&self) -> MutexGuard<'_, HashMap<CustomType, Arc<[Field]>>> {
        self.checked.lock().unwrap_or_else(PoisonError::into_inner)
    }
}
