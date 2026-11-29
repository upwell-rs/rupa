//! Dialect-free schema operations (DDL).
//!
//! Operations are plain data: a migration plan holding them can be inspected,
//! checksummed and rendered for any dialect without a connection. Rendering
//! lives in `rupa-sql`, which rejects what a dialect cannot express instead
//! of approximating it.
//!
//! Like the query IR, every identifier and SQL fragment is `&'static str`:
//! author-controlled source text, never runtime input. Default values are the
//! only data, and renderers write them as checked literals.
//!
//! Definitions can be written from literals ([`Table::named`],
//! [`ColumnDef::new`]) or derived from entities ([`Table::of`],
//! [`ColumnDef::of`]), and adjusted afterwards.

mod build;
mod column_kind;
mod constraint;
mod expr;
mod index;

use crate::column::Generated;
use crate::ir::TableRef;
use crate::value::{SqlType, Value};

pub use crate::column::Reference;
pub use build::column;
pub use column_kind::{ColumnKind, ColumnSpec, TypeSupport};
pub use constraint::{Check, Constraint, ConstraintKind, Unique, UniqueBuilder};
pub use expr::DdlExpr;
pub use index::{
    BTree, BtreeGist, ClassSupport, ExprResult, Extension, Gin, Gist, Hash, Index, IndexBuilder,
    IndexColumn, IndexExpr, IndexKind, IndexMethod, IndexPart, IndexSupport, IndexableBy,
    IndexableColumn, IndexableColumnWith, IndexableExpr, IndexableWith, JsonIndexKind, JsonOpClass,
    JsonbPathOps, OpClass, OperatorClass, TrgmOps,
};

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
    /// `CREATE EXTENSION IF NOT EXISTS`, an explicit step a plan adds before
    /// an index needs the extension's operator classes. Only PostgreSQL has
    /// extensions; other dialects refuse it.
    CreateExtension(Extension),
    /// `DROP EXTENSION IF EXISTS`. Only PostgreSQL has extensions.
    DropExtension(Extension),
}

/// A portable column type. Each dialect renders it as the type its driver
/// binds and decodes values of the matching [`SqlType`] with.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ColumnType {
    /// A boolean.
    Bool,
    /// A 16-bit integer.
    SmallInt,
    /// A 32-bit integer.
    Int,
    /// A 64-bit integer.
    BigInt,
    /// A 32-bit float.
    Real,
    /// A 64-bit float.
    Double,
    /// An exact decimal with `precision` digits, `scale` after the point.
    Decimal {
        /// Total digits.
        precision: u8,
        /// Digits after the decimal point.
        scale: u8,
    },
    /// Unbounded text.
    Text,
    /// Text of at most `n` characters; indexable on every dialect.
    VarChar(u32),
    /// Unbounded bytes.
    Bytes,
    /// At most `n` bytes; indexable on every dialect.
    VarBinary(u32),
    /// Exactly `n` bytes; indexable on every dialect.
    Binary(u32),
    /// A UUID.
    Uuid,
    /// A calendar date.
    Date,
    /// A time of day.
    Time,
    /// A date and time without a time zone.
    Timestamp,
    /// An instant, stored in UTC.
    TimestampTz,
    /// A JSON document.
    Json,
    /// An extensible type: see [`ColumnKind`].
    Kind(&'static ColumnSpec),
}

impl From<SqlType> for ColumnType {
    fn from(ty: SqlType) -> Self {
        Self::from_sql(ty)
    }
}

/// A column's default.
#[derive(Debug, Clone, PartialEq)]
pub enum ColumnDefault {
    /// A literal value (booleans, numbers and text).
    Value(Value),
    /// A static SQL expression, written verbatim (`CURRENT_TIMESTAMP`).
    Sql(&'static str),
}

/// One column of a table.
#[derive(Debug, Clone, PartialEq)]
pub struct ColumnDef {
    /// The column name.
    pub name: &'static str,
    /// The column type.
    pub ty: ColumnType,
    /// Whether the column admits `NULL`.
    pub nullable: bool,
    /// How the database supplies the value, if it does. A database-generated
    /// column needs a [`default`](Self::default); an identity needs an
    /// integer type.
    pub generated: Option<Generated>,
    /// The default value.
    pub default: Option<ColumnDefault>,
    /// A single-column `UNIQUE` constraint.
    pub unique: bool,
}

/// `CREATE TABLE`: columns, primary key, foreign keys and constraints.
#[derive(Debug, Clone, PartialEq)]
pub struct Table {
    /// The table, with its schema if any.
    pub table: TableRef,
    /// The columns, in order.
    pub columns: Vec<ColumnDef>,
    /// Primary key column names, in key order.
    pub primary_key: Vec<&'static str>,
    /// Foreign keys.
    pub foreign_keys: Vec<ForeignKey>,
    /// Named `CHECK` and `UNIQUE` constraints.
    pub constraints: Vec<Constraint>,
}

/// A foreign key constraint.
#[derive(Debug, Clone, PartialEq)]
pub struct ForeignKey {
    /// The referencing columns, in the referenced columns' order.
    pub columns: Vec<&'static str>,
    /// The referenced table and columns.
    pub references: Reference,
    /// What deleting a referenced row does.
    pub on_delete: ReferentialAction,
}

/// What deleting a referenced row does to referencing rows.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub enum ReferentialAction {
    /// Fail at the end of the statement (every dialect's default).
    #[default]
    NoAction,
    /// Fail immediately.
    Restrict,
    /// Delete the referencing rows.
    Cascade,
    /// Set the referencing columns to `NULL`.
    SetNull,
}

#[cfg(test)]
mod tests;
