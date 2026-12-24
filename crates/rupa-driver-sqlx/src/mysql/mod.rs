//! MySQL 8.0.19+ on [`sqlx::MySql`] (feature `mysql`).
//!
//! Values are stored as `rupa-driver-mysql` stores them: UUIDs and JSON as
//! text, `DateTime<Utc>` as a UTC `DATETIME(6)`, `bool` as `TINYINT(1)`,
//! decimals as `DECIMAL(P, S)` (bound with sqlx's `rust_decimal` codec).
//! Connections use `CLIENT_FOUND_ROWS`, so `UPDATE` reports matched rows as
//! on Postgres (an unchanged row counts 1). rupa sets the flag itself
//! (`found_rows(true)`) on the options it builds for a pool. `connect(url)`
//! relies on sqlx's default, which is also on. A test in `tests/mysql.rs`
//! fails if an unchanged row ever stops counting 1. sqlx also sets the
//! session time zone to UTC.
//!
//! The registry driver is `sqlx-mysql`, for `mysql:` URLs, with
//! [`MySqlOptions`](rupa_core::config::MySqlOptions): `statement_cache_size`, and `init` statements run on
//! every new connection. TLS is configured in the URL
//! (`?ssl-mode=REQUIRED`) and needs a `tls-*` feature.

#[cfg(feature = "pool")]
mod pool;

#[cfg(feature = "chrono")]
use chrono::{NaiveDate, NaiveDateTime, NaiveTime};
use rupa_core::{RowError, RowSource, SqlType, Value};
use rupa_sql::script::{Backslash, Grammar, Script};
use sqlx::mysql::{MySqlArguments, MySqlRow};
use sqlx::{Arguments as _, Row as _, TypeInfo as _, ValueRef as _};

use crate::backend::BoxDynError;
use crate::backend::sealed::Sealed;
use crate::composites::Composites;
use crate::rows::{driver, int};
use crate::{Backend, SqlxError, SqlxExecutor, SqlxTx};

#[cfg(feature = "dynamic")]
pub use pool::MySqlDriver;
#[cfg(feature = "pool")]
pub use pool::{MySqlManager, MySqlPool};

/// An executor on one `MySqlConnection`.
pub type MySqlExecutor = SqlxExecutor<sqlx::MySql>;
/// A transaction on a [`MySqlExecutor`].
pub type MySqlTx<'t> = SqlxTx<'t, sqlx::MySql>;

crate::backend::sqlx_lazy!(sqlx::MySql, sqlx::mysql::MySqlRow);

impl Sealed for sqlx::MySql {}

impl Backend for sqlx::MySql {
    type Dialect = rupa_core::MySql;
    #[cfg(feature = "migrations")]
    type Migration = rupa_migrate::protocol::mysql::State;
    const DRIVER: &'static str = "sqlx-mysql";
    const SCHEMES: &'static [&'static str] = &["mysql"];

    fn bind(args: &mut MySqlArguments, value: &Value, _: &Composites) -> Result<(), BoxDynError> {
        match value {
            Value::Null(ty) => null(args, *ty),
            Value::Bool(v) => args.add(*v),
            Value::I16(v) => args.add(*v),
            Value::I32(v) => args.add(*v),
            Value::I64(v) => args.add(*v),
            Value::F32(v) => args.add(*v),
            Value::F64(v) => args.add(*v),
            Value::Text(v) => args.add(v.as_str()),
            Value::Enum(v) => args.add(v.as_str()),
            Value::Set(v) => args.add(v.labels().cast_signed()),
            Value::Bytes(v) => args.add(&v[..]),
            #[cfg(feature = "uuid")]
            Value::Uuid(v) => args.add(v.hyphenated().to_string()),
            #[cfg(feature = "chrono")]
            Value::Date(v) => args.add(*v),
            #[cfg(feature = "chrono")]
            Value::Time(v) => args.add(*v),
            #[cfg(feature = "chrono")]
            Value::Timestamp(v) => args.add(*v),
            #[cfg(feature = "chrono")]
            Value::TimestampTz(v) => args.add(v.naive_utc()),
            Value::Json(v) => args.add(v.to_string()),
            #[cfg(feature = "decimal")]
            Value::Decimal(v) => args.add(*v),
            other => Err(format!("unsupported parameter value {other:?}").into()),
        }
    }

    fn read(row: &MySqlRow, index: usize, want: SqlType) -> Result<Value, RowError> {
        let raw = row.try_get_raw(index).map_err(driver(index, want))?;
        if raw.is_null() {
            return Ok(Value::Null(want));
        }

        if let SqlType::Custom(ty) = want {
            let label: &str = row.try_get(index).map_err(driver(index, want))?;

            return Ok(ty.read_text(label));
        }

        let info = raw.type_info();
        let column_type = info.name();
        let cell = cell(row, index, want, column_type)?;

        decode(cell, want, column_type, index)
    }

    crate::backend::sqlx_io!(sqlx::MySql);

    /// One statement at a time, split as `rupa-driver-mysql` splits it: the
    /// whole script first, without assuming the session's
    /// `NO_BACKSLASH_ESCAPES`.
    async fn script(conn: &mut sqlx::MySqlConnection, sql: &str) -> Result<(), SqlxError> {
        let script = Script::parse(sql, Grammar::MySql(Backslash::Unknown))?;

        for statement in script.statements() {
            sqlx::raw_sql(sqlx::AssertSqlSafe(statement))
                .execute(&mut *conn)
                .await?;
        }

        Ok(())
    }
}

/// A `NULL` of the MySQL type rupa stores `ty` as.
fn null(args: &mut MySqlArguments, ty: SqlType) -> Result<(), BoxDynError> {
    match ty {
        SqlType::Bool => args.add(None::<bool>),
        SqlType::I16 | SqlType::I32 | SqlType::I64 => args.add(None::<i64>),
        SqlType::F32 | SqlType::F64 => args.add(None::<f64>),
        SqlType::Text | SqlType::Uuid | SqlType::Json | SqlType::Custom(_) => {
            args.add(None::<&str>)
        }
        SqlType::Bytes => args.add(None::<&[u8]>),
        #[cfg(feature = "chrono")]
        SqlType::Date => args.add(None::<NaiveDate>),
        #[cfg(feature = "chrono")]
        SqlType::Time => args.add(None::<NaiveTime>),
        #[cfg(feature = "chrono")]
        SqlType::Timestamp | SqlType::TimestampTz => args.add(None::<NaiveDateTime>),
        #[cfg(feature = "decimal")]
        SqlType::Decimal => args.add(None::<rust_decimal::Decimal>),
        #[cfg(not(all(feature = "chrono", feature = "decimal")))]
        other => Err(RowError::not_enabled(other).into()),
    }
}

/// `cell`, read from column `index` of MySQL type `column_type`, as `want`;
/// a refusal names the column's type, and the reason when there is one.
fn decode(cell: Cell, want: SqlType, column_type: &str, index: usize) -> Result<Value, RowError> {
    match convert(cell, want) {
        Ok(Some(Value::I64(n))) if want != SqlType::I64 => int(n, want, index),
        Ok(Some(value)) => Ok(value),
        Ok(None) => Err(RowError::mismatch(index, want, column_type.to_owned())),
        Err(reason) => Err(RowError::Invalid {
            index,
            want,
            found: column_type.to_owned().into(),
            source: Some(reason),
        }),
    }
}

/// A non-null MySQL value, decoded by its column type.
#[derive(Debug)]
enum Cell {
    Int(i64),
    UInt(u64),
    Float(f64),
    /// Text, binary strings, `DECIMAL` (as its digits) and JSON.
    Bytes(Vec<u8>),
    #[cfg(feature = "chrono")]
    Date(NaiveDate),
    #[cfg(feature = "chrono")]
    DateTime(NaiveDateTime),
    #[cfg(feature = "chrono")]
    Time(NaiveTime),
}

/// Decoding is unchecked: the column type picked the Rust type, and the
/// conversion to `want` happens in `convert`.
fn cell(row: &MySqlRow, index: usize, want: SqlType, column_type: &str) -> Result<Cell, RowError> {
    macro_rules! get {
        ($t:ty) => {
            row.try_get_unchecked::<$t, _>(index)
                .map_err(driver(index, want))?
        };
    }
    Ok(match column_type {
        t if t.ends_with(" UNSIGNED") => Cell::UInt(get!(u64)),
        "BOOLEAN" | "TINYINT" | "SMALLINT" | "MEDIUMINT" | "INT" | "BIGINT" | "YEAR" => {
            Cell::Int(get!(i64))
        }
        "FLOAT" => Cell::Float(f64::from(get!(f32))),
        "DOUBLE" => Cell::Float(get!(f64)),
        #[cfg(feature = "chrono")]
        "DATE" => Cell::Date(get!(NaiveDate)),
        #[cfg(feature = "chrono")]
        "DATETIME" | "TIMESTAMP" => Cell::DateTime(get!(NaiveDateTime)),
        #[cfg(feature = "chrono")]
        "TIME" => Cell::Time(get!(NaiveTime)),
        _ => Cell::Bytes(get!(Vec<u8>)),
    })
}

/// `cell` as `want`, with the conversions `rupa-driver-mysql` makes.
/// Integers come back as `I64`, for the caller to narrow. Text and bytes
/// move into the value without a copy.
///
/// `DECIMAL` (e.g. `SUM` of integers) arrives as digits. `Ok(None)` is a
/// value of the wrong shape; `Err` is why a value of the right shape was
/// refused: text that is not UTF-8, a UUID or JSON, or digits that do not
/// fit a `rust_decimal::Decimal` exactly.
fn convert(cell: Cell, want: SqlType) -> Result<Option<Value>, RowSource> {
    #[cfg(feature = "decimal")]
    if want == SqlType::Decimal {
        return decimal(&cell);
    }

    scalar(cell, want)
}

/// A decimal from its digits.
#[cfg(feature = "decimal")]
fn decimal(cell: &Cell) -> Result<Option<Value>, RowSource> {
    Ok(Some(match cell {
        Cell::Bytes(b) => {
            let Ok(digits) = std::str::from_utf8(b) else {
                return Ok(None);
            };

            Value::Decimal(rupa_core::decimal::parse_digits(digits).map_err(reason)?)
        }
        Cell::Int(n) => Value::Decimal((*n).into()),
        Cell::UInt(n) => Value::Decimal((*n).into()),
        _ => return Ok(None),
    }))
}

/// `cell` as any `want` but a decimal, which [`decimal`] reads.
fn scalar(cell: Cell, want: SqlType) -> Result<Option<Value>, RowSource> {
    let integer = |cell: &Cell| -> Option<i64> {
        match cell {
            Cell::Int(n) => Some(*n),
            Cell::UInt(n) => i64::try_from(*n).ok(),
            Cell::Bytes(b) => std::str::from_utf8(b).ok()?.parse().ok(),
            _ => None,
        }
    };
    let float = |cell: &Cell| -> Option<f64> {
        match cell {
            Cell::Float(f) => Some(*f),
            Cell::Int(n) => Some(*n as f64),
            Cell::Bytes(b) => std::str::from_utf8(b).ok()?.parse().ok(),
            _ => None,
        }
    };
    let value = match (want, cell) {
        (SqlType::Bool, cell) => integer(&cell).map(|n| Value::Bool(n != 0)),
        (SqlType::I16 | SqlType::I32 | SqlType::I64, cell) => integer(&cell).map(Value::I64),
        (SqlType::F32, cell) => float(&cell).map(|f| Value::F32(f as f32)),
        (SqlType::F64, cell) => float(&cell).map(Value::F64),
        (SqlType::Text, Cell::Bytes(b)) => Some(Value::Text(String::from_utf8(b).map_err(reason)?)),
        (SqlType::Bytes, Cell::Bytes(b)) => Some(Value::Bytes(b.into())),
        #[cfg(feature = "uuid")]
        (SqlType::Uuid, Cell::Bytes(b)) if b.len() == 16 => {
            Some(Value::Uuid(uuid::Uuid::from_slice(&b).map_err(reason)?))
        }
        #[cfg(feature = "uuid")]
        (SqlType::Uuid, Cell::Bytes(b)) => {
            let text = std::str::from_utf8(&b).map_err(reason)?;

            Some(Value::Uuid(text.parse().map_err(reason)?))
        }
        #[cfg(feature = "chrono")]
        (SqlType::Date, Cell::Date(d)) => Some(Value::Date(d)),
        #[cfg(feature = "chrono")]
        (SqlType::Date, Cell::DateTime(t)) => Some(Value::Date(t.date())),
        #[cfg(feature = "chrono")]
        (SqlType::Time, Cell::Time(t)) => Some(Value::Time(t)),
        #[cfg(feature = "chrono")]
        (SqlType::Timestamp, Cell::DateTime(t)) => Some(Value::Timestamp(t)),
        #[cfg(feature = "chrono")]
        (SqlType::TimestampTz, Cell::DateTime(t)) => Some(Value::TimestampTz(t.and_utc())),
        (SqlType::Json, Cell::Bytes(b)) => {
            Some(Value::Json(serde_json::from_slice(&b).map_err(reason)?))
        }
        _ => None,
    };

    Ok(value)
}

/// `e`, as the reason a value was refused.
fn reason(e: impl std::error::Error + Send + Sync + 'static) -> RowSource {
    RowSource::erase(e)
}

#[cfg(test)]
mod tests;
