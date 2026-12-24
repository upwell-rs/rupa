//! [`SchemaOp`], one schema change.

use super::{ColumnDef, Constraint, ConstraintKind, Index, Table, TypeChange, TypeKind, TypeRef};
use crate::custom::CustomType;
use crate::ir::TableRef;

/// One schema change. Deliberately exhaustive: a new operation must break
/// every renderer's and every checksum encoder's match.
#[derive(Debug, Clone, PartialEq)]
pub enum SchemaOp {
    /// `CREATE TABLE`.
    CreateTable(Table),
    /// `DROP TABLE`.
    DropTable(TableRef),
    /// Renames a table within its schema.
    RenameTable {
        /// The table to rename.
        table: TableRef,
        /// The new name.
        to: &'static str,
    },
    /// Adds a column to an existing table.
    AddColumn {
        /// The table to change.
        table: TableRef,
        /// The new column.
        column: ColumnDef,
    },
    /// Drops a column.
    DropColumn {
        /// The table to change.
        table: TableRef,
        /// The column to drop.
        column: &'static str,
    },
    /// Renames a column.
    RenameColumn {
        /// The table to change.
        table: TableRef,
        /// The current column name.
        from: &'static str,
        /// The new column name.
        to: &'static str,
    },
    /// `CREATE [UNIQUE] INDEX`.
    CreateIndex(Index),
    /// `DROP INDEX`. The table is needed by dialects whose indexes belong to
    /// a table (MySQL) and gives the schema elsewhere.
    DropIndex {
        /// The indexed table.
        table: TableRef,
        /// The index name.
        name: &'static str,
    },
    /// `ALTER TABLE .. ADD CONSTRAINT`. SQLite cannot, and refuses it.
    AddConstraint {
        /// The table to change.
        table: TableRef,
        /// The new constraint.
        constraint: Constraint,
    },
    /// Drops a constraint. SQLite cannot, and refuses it.
    DropConstraint {
        /// The table to change.
        table: TableRef,
        /// The constraint name.
        name: &'static str,
        /// The constraint's kind, which MySQL needs to drop it.
        kind: ConstraintKind,
    },
    /// Sets or removes a table's comment. SQLite stores none, so it runs
    /// nothing there.
    CommentTable {
        /// The table to change.
        table: TableRef,
        /// The new comment; `None` removes it.
        comment: Option<&'static str>,
    },
    /// Sets or removes a column's comment, the one `column` carries. SQLite
    /// stores none, so it runs nothing there.
    ///
    /// PostgreSQL reads only the column's name and comment. MySQL restates
    /// the whole column, so `column` must match the existing one: see
    /// [`ColumnDef::comment`].
    CommentColumn {
        /// The table to change.
        table: TableRef,
        /// The column as it exists, with its new comment; a `comment` of
        /// `None` removes it.
        column: ColumnDef,
    },
    /// `CREATE TYPE` of an enum or a composite, under the PostgreSQL name
    /// `ty` carries. Only PostgreSQL has types of their own: the other
    /// engines create none, and a later step on an enum changes the columns
    /// of it instead. A composite's step runs nothing there, with a warning.
    CreateType(CustomType),
    /// `ALTER TYPE`: one change of an enum or a composite. Never `CASCADE`.
    AlterType {
        /// The type to change.
        ty: TypeRef,
        /// The change.
        change: TypeChange,
    },
    /// Renames a type within its schema.
    RenameType {
        /// The type to rename.
        ty: TypeRef,
        /// Its kind, which the engines without types need.
        kind: TypeKind,
        /// The new name.
        to: &'static str,
    },
    /// `DROP TYPE`, refused by PostgreSQL while anything uses it. Never
    /// `CASCADE`.
    DropType {
        /// The type to drop.
        ty: TypeRef,
        /// Its kind, which the engines without types need.
        kind: TypeKind,
    },
}

impl SchemaOp {
    /// The type a type step creates or changes, and its kind; `None` for
    /// every other step, and for a type no step can create, such as one
    /// without a PostgreSQL name.
    pub fn custom_type(&self) -> Option<(TypeRef, TypeKind)> {
        match self {
            Self::CreateType(ty) => Some((ty.name?.into(), TypeKind::of(ty)?)),
            Self::AlterType { ty, change } => Some((*ty, change.kind())),
            Self::RenameType { ty, kind, .. } | Self::DropType { ty, kind } => Some((*ty, *kind)),
            _ => None,
        }
    }
}
