//! The data of `CREATE TABLE`: [`Table`], [`ColumnDef`], their types and foreign keys.

use super::{ColumnSpec, Constraint, Reference};
use crate::column::Generated;
use crate::custom::CustomType;
use crate::ir::TableRef;
use crate::value::{SqlType, Value};

/// A portable column type. Each dialect renders it as the type its driver
/// binds and decodes values of the matching [`SqlType`] with. Deliberately
/// exhaustive: a new type must break every renderer's and every checksum
/// encoder's match.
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
    /// An extensible type: see [`ColumnKind`](super::ColumnKind).
    Kind(&'static ColumnSpec),
    /// A type of one's own, such as an enum: see [`CustomType`].
    Custom(&'static CustomType),
}

impl From<SqlType> for ColumnType {
    fn from(ty: SqlType) -> Self {
        Self::from_sql(ty)
    }
}

/// A column's default. Deliberately exhaustive: a new kind must break every
/// renderer's and every checksum encoder's match.
#[derive(Debug, Clone, PartialEq)]
pub enum ColumnDefault {
    /// A literal value (booleans, numbers, text and enum labels).
    Value(Value),
    /// A static SQL expression, written verbatim (`lower('A')`).
    Sql(&'static str),
    /// The date and time of the insert in UTC, whatever the session's time
    /// zone is, stored as the drivers bind a value of the column's type, so
    /// both compare. Only a [`Date`](ColumnType::Date), a
    /// [`Time`](ColumnType::Time), a [`Timestamp`](ColumnType::Timestamp) and
    /// a [`TimestampTz`](ColumnType::TimestampTz) column can have it.
    ///
    /// SQLite can't add a column with it to an existing table.
    Now,
    /// As [`Sql`](Self::Sql), but never refused. SQLite refuses a raw
    /// `CURRENT_TIMESTAMP`, `CURRENT_TIME` or `CURRENT_DATE` as the default
    /// of a date, a time or a date and time, because the text they store is
    /// not in the form bound values have; only `CURRENT_DATE` on a date is.
    /// This keeps one in a migration that is already applied: the SQL and the
    /// checksum are the same.
    Verbatim(&'static str),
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

/// What deleting a referenced row does to referencing rows. Deliberately
/// exhaustive: a new action must break every renderer's and every checksum
/// encoder's match.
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
