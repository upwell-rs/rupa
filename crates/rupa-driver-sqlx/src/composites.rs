//! A connection with the composite types it has checked: for each, the type
//! of every field in the database, which a composite value is written with.
//!
//! sqlx encodes a parameter before it knows the parameter's type, so a
//! composite value cannot be checked against the database's type while it is
//! written. The executor asks the catalog once per connection and type,
//! before it binds the first value of the type, and keeps the answer with
//! the connection, under the lock that guards it.

use std::collections::HashMap;
use std::ops::{Deref, DerefMut};

use rupa_core::custom::CustomType;

use crate::Backend;

/// A sqlx connection and the composite types checked on it. An
/// implementation detail of [`Backend`].
pub struct Connection<DB: Backend> {
    pub(crate) raw: DB::Connection,
    pub(crate) composites: Composites,
}

impl<DB: Backend> Connection<DB> {
    /// `raw`, with no composite type checked yet.
    pub(crate) fn new(raw: DB::Connection) -> Self {
        Self {
            raw,
            composites: Composites::default(),
        }
    }
}

impl<DB: Backend> Deref for Connection<DB> {
    type Target = DB::Connection;

    fn deref(&self) -> &DB::Connection {
        &self.raw
    }
}

impl<DB: Backend> DerefMut for Connection<DB> {
    fn deref_mut(&mut self) -> &mut DB::Connection {
        &mut self.raw
    }
}

/// The checked composite types of one connection: the type each Rust type
/// names, an enum's too when an array holds it, and the fields of each
/// type checked against a Rust type's. A Rust
/// type can be checked against more than one type, as a field of another
/// composite can be of a type of the same fields under another name. An
/// implementation detail of [`Backend`].
#[derive(Debug, Default)]
pub struct Composites {
    oids: HashMap<CustomType, u32>,
    fields: HashMap<(CustomType, u32), Vec<Field>>,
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
    /// The type `ty` names in the database, once it is checked.
    pub(crate) fn oid(&self, ty: &CustomType) -> Option<u32> {
        self.oids.get(ty).copied()
    }

    /// The fields of the type `oid`, once it is checked against `ty`.
    pub(crate) fn fields(&self, ty: &CustomType, oid: u32) -> Option<&[Field]> {
        self.fields.get(&(*ty, oid)).map(Vec::as_slice)
    }

    /// Records `oid` as the type `ty` names.
    pub(crate) fn name(&mut self, ty: CustomType, oid: u32) {
        self.oids.insert(ty, oid);
    }

    /// Records `fields` as those of the type `oid`, which match the ones
    /// `ty` declares.
    pub(crate) fn insert(&mut self, ty: CustomType, oid: u32, fields: Vec<Field>) {
        self.fields.insert((ty, oid), fields);
    }
}
