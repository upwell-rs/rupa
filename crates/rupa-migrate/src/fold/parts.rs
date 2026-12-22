//! What the schema so far is made of: tables, columns, constraints and
//! types, each with the migration that made it.

use rupa_core::schema::{ColumnType, ConstraintKind, TypeRef};

use super::graves::Graves;
use super::indexes::IndexState;
use super::names::{Name, Space};
use crate::{DatabaseColumn, DatabaseForeignKey};

/// Which migration made something, and in which epoch.
#[derive(Debug, Clone)]
pub(super) struct Made<M> {
    pub(super) by: M,
    pub(super) since: u32,
}

/// A label of an enum and who made it.
#[derive(Debug, Clone)]
pub(super) struct LabelState<M> {
    pub(super) made: Made<M>,
    pub(super) name: &'static str,
}

/// A table.
#[derive(Debug, Clone)]
pub(super) struct TableState<M> {
    pub(super) made: Made<M>,
    pub(super) schema: Option<String>,
    pub(super) name: String,
    pub(super) columns: Vec<ColumnState<M>>,
    pub(super) primary_key: Vec<String>,
    pub(super) foreign_keys: Vec<DatabaseForeignKey>,
    pub(super) constraints: Vec<ConstraintState<M>>,
    pub(super) indexes: Vec<IndexState<M>>,
    pub(super) comment: Option<String>,
    /// The columns and constraints that are gone, and on MySQL the indexes.
    pub(super) graves: Graves<M>,
}

/// A column of a table, or a field of a composite type.
#[derive(Debug, Clone)]
pub(super) struct ColumnState<M> {
    pub(super) made: Made<M>,
    pub(super) column: DatabaseColumn,
    pub(super) uses: Option<TypeUse>,
}

/// The type a column or field is of, or holds an array or a set of.
#[derive(Debug, Clone)]
pub(super) struct TypeUse {
    pub(super) ty: TypeRef,
    pub(super) form: Form,
    /// The name of the column.
    pub(super) column: &'static str,
    /// The type as the column's step writes it.
    pub(super) written: ColumnType,
    /// The labels the column takes, if the type is an enum. MySQL's column
    /// lists them itself, so they may differ from the type's.
    pub(super) labels: Vec<&'static str>,
}

/// How a column uses a type.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Form {
    /// A value of it.
    One,
    /// An array of it.
    Array,
    /// A set of the enum, which PostgreSQL keeps in a type of its own.
    Set,
}

/// A `CHECK` or `UNIQUE` constraint, and the columns it names.
#[derive(Debug, Clone)]
pub(super) struct ConstraintState<M> {
    pub(super) made: Made<M>,
    /// `None` for a unique column on SQLite, which names none.
    pub(super) name: Option<String>,
    pub(super) kind: ConstraintKind,
    pub(super) columns: Vec<String>,
}

/// An enum or a composite type.
#[derive(Debug, Clone)]
pub(super) struct TypeState<M> {
    pub(super) made: Made<M>,
    pub(super) ty: TypeRef,
    pub(super) body: TypeBody<M>,
    /// The labels or fields that are gone.
    pub(super) graves: Graves<M>,
}

/// What a type is made of.
#[derive(Debug, Clone)]
pub(super) enum TypeBody<M> {
    /// An enum's labels, in order.
    Enum(Vec<LabelState<M>>),
    /// A composite's fields, in order.
    Composite(Vec<ColumnState<M>>),
}

impl<M> ColumnState<M> {
    pub(super) fn rename(&mut self, to: &'static str) {
        to.clone_into(&mut self.column.name);

        if let Some(used) = &mut self.uses {
            used.column = to;
        }
    }
}

impl<M> TableState<M> {
    pub(super) fn name(&self) -> Name<'_> {
        Name {
            space: Space::Table,
            schema: self.schema.as_deref(),
            name: &self.name,
        }
    }

    /// The name of an index of the table where indexes belong to a schema.
    pub(super) fn index_name<'n>(&'n self, name: &'n str) -> Name<'n> {
        Name {
            space: Space::Index,
            name,
            ..self.name()
        }
    }
}

impl<M> TypeState<M> {
    pub(super) fn name(&self) -> Name<'_> {
        Name {
            space: Space::Type,
            schema: self.ty.schema,
            name: self.ty.name,
        }
    }
}
