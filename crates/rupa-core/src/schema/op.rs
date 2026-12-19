//! [`SchemaOp`], one schema change.

use super::{ColumnDef, Constraint, ConstraintKind, Index, Table};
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
}
