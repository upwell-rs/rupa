//! The Rust items made for a schema, before they are written.

use rupa_migrate::{DatabaseColumn, DatabaseForeignKey, DatabaseTable};

use super::Capabilities;

/// The type made for one table: an entity, or a `table!` marker.
pub(super) struct Item<'a> {
    pub(super) table: &'a DatabaseTable,
    pub(super) name: String,
    pub(super) kind: ItemKind,
    pub(super) capabilities: Capabilities,
    pub(super) derives: Vec<String>,
    pub(super) attributes: Vec<String>,
    pub(super) fields: Vec<Field<'a>>,
    /// `foreign_key(..)` options of a key of several columns.
    pub(super) foreign_keys: Vec<String>,
    /// The content of `unique_keys(..)`, when every unique key can be
    /// named there.
    pub(super) unique_keys: Option<String>,
    /// Foreign keys that are only documented.
    pub(super) documented: Vec<&'a DatabaseForeignKey>,
}

/// What is made for a table.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum ItemKind {
    /// A `#[derive(Entity)]` struct, for a primary key of one to four
    /// columns.
    Entity,
    /// A `table!` marker, for any other table.
    Marker,
}

impl Item<'_> {
    /// The field of `column`.
    pub(super) fn field(&self, column: &str) -> Option<&Field<'_>> {
        self.fields.iter().find(|field| field.column.name == column)
    }
}

/// The field made for one column.
pub(super) struct Field<'a> {
    pub(super) column: &'a DatabaseColumn,
    pub(super) name: String,
    /// The type, without the `Option` of a nullable column.
    pub(super) ty: String,
    /// A type of the options' for a JSON column, marked `#[column(json)]`.
    pub(super) json: bool,
    /// Whether the field is an id of an entity, and which kind.
    pub(super) id: Option<IdKind>,
    pub(super) generated: bool,
    /// `references = Target` and its relation name, if not the default.
    pub(super) references: Option<(String, Option<String>)>,
    pub(super) attributes: Vec<String>,
}

/// How a field is an entity's id.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum IdKind {
    /// One of the primary key's columns: `#[id]`.
    Id,
    /// An identity, the single id: `#[id(generated)]`.
    Identity,
}
