//! What the schema so far is made of: tables, columns, constraints and
//! types, each with the migration that made it.

use rupa_core::schema::{ColumnType, ConstraintKind};

use super::graves::Graves;
use super::indexes::IndexState;
use super::names::{Name, Qualified, Space};
use crate::{DatabaseColumn, DatabaseColumnType, DatabaseForeignKey};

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
    pub(super) name: String,
}

/// A table.
#[derive(Debug, Clone)]
pub(super) struct TableState<M> {
    pub(super) made: Made<M>,
    pub(super) schema: Option<String>,
    pub(super) name: String,
    pub(super) columns: Vec<ColumnState<M>>,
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
    pub(super) ty: Qualified,
    pub(super) form: Form,
    /// How the plan step that made the column writes it; `None` if SQL did.
    pub(super) written: Option<Written>,
    /// The labels the column takes, if the type is an enum. MySQL's column
    /// lists them itself, so they may differ from the type's.
    pub(super) labels: Vec<String>,
}

/// A column as a plan step writes it.
#[derive(Debug, Clone, Copy)]
pub(super) struct Written {
    /// The name the step gives it.
    pub(super) column: &'static str,
    pub(super) ty: ColumnType,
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

/// A key or check of a table, and the columns it names.
#[derive(Debug, Clone)]
pub(super) struct ConstraintState<M> {
    pub(super) made: Made<M>,
    /// `None` for a primary key outside PostgreSQL, and for a unique column
    /// on SQLite, which names none.
    pub(super) name: Option<String>,
    pub(super) kind: KeyKind,
    pub(super) columns: Vec<String>,
}

/// What a constraint is. Foreign keys are kept apart.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum KeyKind {
    /// The primary key.
    Primary,
    /// A `UNIQUE` constraint.
    Unique,
    /// A `CHECK` constraint.
    Check,
}

impl KeyKind {
    /// Whether an index of the constraint's name enforces it.
    pub(super) const fn is_indexed(self) -> bool {
        matches!(self, Self::Primary | Self::Unique)
    }
}

impl From<ConstraintKind> for KeyKind {
    fn from(kind: ConstraintKind) -> Self {
        match kind {
            ConstraintKind::Check => Self::Check,
            ConstraintKind::Unique => Self::Unique,
        }
    }
}

/// An enum or a composite type.
#[derive(Debug, Clone)]
pub(super) struct TypeState<M> {
    pub(super) made: Made<M>,
    pub(super) ty: Qualified,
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
    pub(super) fn rename(&mut self, to: &str) {
        to.clone_into(&mut self.column.name);
    }
}

/// Gives the named type that `ty` is, or is an array of, the name `to`.
pub(super) fn retype(ty: &mut DatabaseColumnType, to: &Qualified) {
    match ty {
        DatabaseColumnType::Named { schema, name } => {
            schema.clone_from(&to.schema);
            name.clone_from(&to.name);
        }
        DatabaseColumnType::Array(element) => retype(element, to),
        _ => {}
    }
}

/// Gives the enum or set that `ty` is the labels `to`.
pub(super) fn relabel(ty: &mut DatabaseColumnType, to: &[String]) {
    if let DatabaseColumnType::Enum(labels) | DatabaseColumnType::Set(labels) = ty {
        to.clone_into(labels);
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

    /// The columns of the primary key.
    pub(super) fn primary_key(&self) -> &[String] {
        self.constraints
            .iter()
            .find(|own| own.kind == KeyKind::Primary)
            .map_or(&[], |own| &own.columns)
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
        self.ty.ty()
    }
}
