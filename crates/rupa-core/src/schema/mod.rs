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
    BTree, ClassSupport, ExprResult, Gin, Gist, Hash, Index, IndexBuilder, IndexColumn, IndexExpr,
    IndexKind, IndexMethod, IndexPart, IndexSupport, IndexableBy, IndexableColumn,
    IndexableColumnWith, IndexableExpr, IndexableWith, JsonIndexKind, JsonOpClass, OpClass,
    OperatorClass,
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

/// One column of a table. Deliberately exhaustive: a new field must break
/// every checksum encoder.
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
    /// The comment the database stores with the column, if any.
    pub comment: Option<&'static str>,
}

/// `CREATE TABLE`: columns, primary key, foreign keys, constraints and a
/// comment. Deliberately exhaustive: a new field must break every checksum
/// encoder.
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
    /// The comment the database stores with the table, if any.
    pub comment: Option<&'static str>,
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
