//! The Rust items made for a schema, before they are written.

use std::borrow::Cow;

use rupa_migrate::{DatabaseColumn, DatabaseForeignKey, DatabaseTable, DatabaseType};

use super::Capabilities;
use super::casing::Casing;
use super::resolve::type_key;
use super::said::Own;

/// The type made for one table: an entity, or a `table!` marker.
pub(super) struct Item<'a> {
    pub(super) table: &'a DatabaseTable,
    pub(super) name: String,
    pub(super) kind: ItemKind,
    /// The lines of the documentation the migrations give it.
    pub(super) docs: Vec<&'a str>,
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
    /// Columns the options leave out.
    pub(super) skipped: Vec<&'a DatabaseColumn>,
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
    /// The base of the domain the column is of, if it is of one.
    pub(super) domain: Option<&'a DatabaseColumn>,
    /// A type of the options' for a JSON column, marked `#[column(json)]`.
    pub(super) json: bool,
    /// Whether the field is an id of an entity, and which kind.
    pub(super) id: Option<IdKind>,
    pub(super) generated: bool,
    /// `references = Target` and its relation name, if not the default.
    pub(super) references: Option<(String, Option<String>)>,
    /// The lines of the documentation the migrations give it.
    pub(super) docs: Vec<&'a str>,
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

/// An enum made for a PostgreSQL enum type, or for MySQL `ENUM` and `SET`
/// columns, or the application's enum used for them.
pub(super) struct EnumItem<'a> {
    /// The Rust name, or the path of the application's enum.
    pub(super) name: String,
    pub(super) kind: EnumKind,
    /// The PostgreSQL type, if the enum is one.
    pub(super) ty: Option<&'a DatabaseType>,
    /// The name of the enum the migrations declare for it, if they do.
    pub(super) declared: Option<&'a str>,
    /// The columns given the enum, written `table.column`, if it is no
    /// PostgreSQL type's columns that name the type.
    pub(super) columns: Vec<String>,
    /// The labels, in the order of the type or the first column.
    pub(super) labels: &'a [String],
    /// The variant of each label.
    pub(super) variants: Vec<String>,
    /// What the migrations say of each label.
    pub(super) said: Vec<Own<'a>>,
    /// The bit of each label in a set of the enum.
    pub(super) bits: Vec<u32>,
    pub(super) casing: Option<Casing>,
    pub(super) storage: Storage,
    /// The lines of the documentation the migrations give it.
    pub(super) docs: Vec<&'a str>,
    pub(super) derives: Vec<String>,
    pub(super) attributes: Vec<String>,
    /// The columns and attributes whose type it is, written `table.column`
    /// or `type.attribute`.
    pub(super) users: Vec<String>,
    /// MySQL and SQLite: the other enums with the same labels, by their place among
    /// the schema's enums.
    pub(super) alike: Vec<usize>,
}

impl EnumItem<'_> {
    /// How the options name what the enum is for: its PostgreSQL type, its
    /// first column, or the enum the migrations declare.
    pub(super) fn key(&self) -> Cow<'_, str> {
        match self.ty {
            Some(ty) => type_key(ty),
            None => {
                let column = self.columns.first().map(String::as_str);

                Cow::Borrowed(column.or(self.declared).unwrap_or_default())
            }
        }
    }
}

/// Whether an enum is generated or the application's.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum EnumKind {
    Generated,
    /// The application's, whose labels the generated code checks.
    Existing,
}

/// How the columns of an enum store it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Storage {
    /// As one label.
    Label,
    /// As a set's bits too: each variant keeps its discriminant, and the
    /// enum derives `EnumSetType`.
    Bits,
}

/// A struct made for a PostgreSQL composite type.
pub(super) struct CompositeItem<'a> {
    pub(super) ty: &'a DatabaseType,
    pub(super) name: String,
    /// The lines of the documentation the migrations give it.
    pub(super) docs: Vec<&'a str>,
    pub(super) fields: Vec<AttributeField<'a>>,
    pub(super) derives: Vec<String>,
    pub(super) attributes: Vec<String>,
    /// The columns and attributes whose type it is.
    pub(super) users: Vec<String>,
}

/// The field made for an attribute of a composite type, always an
/// `Option`.
pub(super) struct AttributeField<'a> {
    pub(super) attribute: &'a DatabaseColumn,
    /// The lines of the documentation the migrations give it.
    pub(super) docs: Vec<&'a str>,
    pub(super) attributes: Vec<String>,
    pub(super) name: String,
    pub(super) ty: String,
    /// The base of the domain the attribute is of, if it is of one.
    pub(super) domain: Option<&'a DatabaseColumn>,
}
