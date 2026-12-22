//! Conversions between rupa [`Value`]s and SQLite storage values; see the
//! storage table in the crate docs.

use rupa_core::ValueRef as Arg;
#[cfg(feature = "chrono")]
use rupa_core::chrono_text;
use rupa_core::{RowCursor, RowError, SqlType, Value};
use rusqlite::ToSql;
use rusqlite::types::{ToSqlOutput, Value as SqlValue, ValueRef};

#[cfg(test)]
mod tests;

/// A [`Value`] bound as a SQLite parameter. Text and blobs are borrowed, not
/// copied.
pub(crate) struct Param<'a>(pub(crate) &'a Value);

impl ToSql for Param<'_> {
    fn to_sql(&self) -> rusqlite::Result<ToSqlOutput<'_>> {
        bind(self.0)
    }
}

/// A call's value bound as a SQLite parameter, for a statement prepared once.
/// Text and blobs are borrowed, not copied.
pub(crate) struct ParamRef<'a>(pub(crate) Arg<'a>);

impl ToSql for ParamRef<'_> {
    fn to_sql(&self) -> rusqlite::Result<ToSqlOutput<'_>> {
        let owned = |v: SqlValue| Ok(ToSqlOutput::Owned(v));

        match &self.0 {
            Arg::Null(_) => owned(SqlValue::Null),
            Arg::Bool(b) => owned(SqlValue::Integer(i64::from(*b))),
            Arg::I16(n) => owned(SqlValue::Integer(i64::from(*n))),
            Arg::I32(n) => owned(SqlValue::Integer(i64::from(*n))),
            Arg::I64(n) => owned(SqlValue::Integer(*n)),
            Arg::F32(n) => owned(SqlValue::Real(f64::from(*n))),
            Arg::F64(n) => owned(SqlValue::Real(*n)),
            Arg::Text(s) => Ok(text(s)),
            Arg::Bytes(b) => Ok(ToSqlOutput::Borrowed(ValueRef::Blob(b))),
            Arg::Enum(label) => Ok(text(label.as_str())),
            Arg::Json(j) => owned(SqlValue::Text(j.to_string())),
            Arg::Value(value) => bind(value),
            Arg::Owned(value) => bind(value),
            other => Err(rusqlite::Error::ToSqlConversionFailure(
                format!("cannot bind {other:?}: this driver predates it").into(),
            )),
        }
    }
}

/// `text` as a SQLite parameter, borrowed.
fn text(text: &str) -> ToSqlOutput<'_> {
    ToSqlOutput::Borrowed(ValueRef::Text(text.as_bytes()))
}

/// `value` as a SQLite parameter, borrowing its text and bytes.
fn bind(value: &Value) -> rusqlite::Result<ToSqlOutput<'_>> {
    let owned = |v: SqlValue| Ok(ToSqlOutput::Owned(v));

    match value {
        Value::Null(_) => owned(SqlValue::Null),
        Value::Bool(b) => owned(SqlValue::Integer(i64::from(*b))),
        Value::I16(n) => owned(SqlValue::Integer(i64::from(*n))),
        Value::I32(n) => owned(SqlValue::Integer(i64::from(*n))),
        Value::I64(n) => owned(SqlValue::Integer(*n)),
        Value::F32(n) => owned(SqlValue::Real(f64::from(*n))),
        Value::F64(n) => owned(SqlValue::Real(*n)),
        Value::Text(s) => Ok(text(s)),
        Value::Enum(label) => Ok(text(label.as_str())),
        Value::Set(set) => owned(SqlValue::Integer(set.bits().cast_signed())),
        Value::Bytes(b) => Ok(ToSqlOutput::Borrowed(ValueRef::Blob(b))),
        #[cfg(feature = "uuid")]
        Value::Uuid(u) => owned(SqlValue::Text(u.hyphenated().to_string())),
        #[cfg(feature = "chrono")]
        Value::Date(d) => owned(SqlValue::Text(chrono_text::format_date(d))),
        #[cfg(feature = "chrono")]
        Value::Time(t) => owned(SqlValue::Text(chrono_text::format_time(t))),
        #[cfg(feature = "chrono")]
        Value::Timestamp(t) => owned(SqlValue::Text(chrono_text::format_timestamp(t))),
        #[cfg(feature = "chrono")]
        Value::TimestampTz(t) => owned(SqlValue::Text(chrono_text::format_timestamp_tz(t))),
        Value::Json(j) => owned(SqlValue::Text(j.to_string())),
        #[cfg(feature = "decimal")]
        Value::Decimal(d) => match i64::try_from(d.mantissa()) {
            Ok(scaled) => owned(SqlValue::Integer(scaled)),
            Err(_) => Err(rusqlite::Error::ToSqlConversionFailure(
                format!("{d} has more digits than SQLite's scaled integer holds").into(),
            )),
        },
        other => Err(rusqlite::Error::ToSqlConversionFailure(
            format!("cannot bind {other:?}: enable the driver's matching feature").into(),
        )),
    }
}

/// Converts a stored value to the requested SQL type. A decimal is read as
/// its scaled integer, [`Value::I64`], which the `Decimal<P, S>` scales back.
///
/// It reads SQLite's own buffer, so only the [`Value`] it returns copies
/// text or a blob.
pub(crate) fn from_sql(v: ValueRef<'_>, want: SqlType, index: usize) -> Result<Value, RowError> {
    let found = storage_class(v);
    #[cfg(feature = "chrono")]
    let invalid = || RowError::invalid(index, want, found);
    let int = |n: i64| -> Result<Value, RowError> {
        let out_of_range = |_| RowError::out_of_range(index, want, n);

        Ok(match want {
            SqlType::I16 => Value::I16(n.try_into().map_err(out_of_range)?),
            SqlType::I32 => Value::I32(n.try_into().map_err(out_of_range)?),
            _ => Value::I64(n),
        })
    };
    let text = |bytes| std::str::from_utf8(bytes).map_err(refused(index, want, found));

    Ok(match (want, v) {
        (_, ValueRef::Null) => Value::Null(want),
        (SqlType::Bool, ValueRef::Integer(n)) => Value::Bool(n != 0),
        (SqlType::I16 | SqlType::I32 | SqlType::I64, ValueRef::Integer(n)) => int(n)?,
        (SqlType::Decimal, ValueRef::Integer(n)) => Value::I64(n),
        (SqlType::F32, ValueRef::Real(f)) => Value::F32(f as f32),
        (SqlType::F32, ValueRef::Integer(n)) => Value::F32(n as f32),
        (SqlType::F64, ValueRef::Real(f)) => Value::F64(f),
        (SqlType::F64, ValueRef::Integer(n)) => Value::F64(n as f64),
        (SqlType::Text, ValueRef::Text(s)) => Value::Text(text(s)?.to_owned()),
        (SqlType::Text, ValueRef::Integer(n)) => Value::Text(n.to_string()),
        (SqlType::Text, ValueRef::Real(f)) => Value::Text(f.to_string()),
        (SqlType::Custom(ty), ValueRef::Text(s)) => ty.read_text(text(s)?),
        (SqlType::Custom(ty), ValueRef::Integer(n)) if ty.is_set() => Value::I64(n),
        (SqlType::Bytes, ValueRef::Blob(b)) => Value::Bytes(b.to_vec().into()),
        #[cfg(feature = "uuid")]
        (SqlType::Uuid, ValueRef::Text(s)) => {
            Value::Uuid(text(s)?.parse().map_err(refused(index, want, found))?)
        }
        #[cfg(feature = "uuid")]
        (SqlType::Uuid, ValueRef::Blob(b)) => {
            Value::Uuid(uuid::Uuid::from_slice(b).map_err(refused(index, want, found))?)
        }
        #[cfg(feature = "chrono")]
        (SqlType::Date, ValueRef::Text(s)) => {
            Value::Date(chrono_text::parse_date(text(s)?).ok_or_else(invalid)?)
        }
        #[cfg(feature = "chrono")]
        (SqlType::Time, ValueRef::Text(s)) => {
            Value::Time(chrono_text::parse_time(text(s)?).ok_or_else(invalid)?)
        }
        #[cfg(feature = "chrono")]
        (SqlType::Timestamp, ValueRef::Text(s)) => {
            Value::Timestamp(chrono_text::parse_timestamp(text(s)?).ok_or_else(invalid)?)
        }
        #[cfg(feature = "chrono")]
        (SqlType::TimestampTz, ValueRef::Text(s)) => {
            Value::TimestampTz(chrono_text::parse_timestamp_tz(text(s)?).ok_or_else(invalid)?)
        }
        (SqlType::Json, ValueRef::Text(s)) => {
            Value::Json(serde_json::from_slice(s).map_err(refused(index, want, found))?)
        }
        (SqlType::Json, ValueRef::Integer(n)) => Value::Json(n.into()),
        (SqlType::Json, ValueRef::Real(f)) => Value::Json(serde_json::Value::from(f)),
        _ => return Err(RowError::mismatch(index, want, found)),
    })
}

/// Refuses the `found` value in column `index` as a `want`, for the reason
/// the parser gave.
fn refused<E>(index: usize, want: SqlType, found: &'static str) -> impl FnOnce(E) -> RowError
where
    E: std::error::Error + Send + Sync + 'static,
{
    move |e| RowError::invalid_because(index, want, found, e)
}

/// The SQLite storage class of `v`, as a column holds it.
fn storage_class(v: ValueRef<'_>) -> &'static str {
    match v {
        ValueRef::Null => "NULL",
        ValueRef::Integer(_) => "INTEGER",
        ValueRef::Real(_) => "REAL",
        ValueRef::Text(_) => "TEXT",
        ValueRef::Blob(_) => "BLOB",
    }
}

struct SqliteRow(Vec<SqlValue>);

impl rupa_core::Row for SqliteRow {
    fn len(&self) -> usize {
        self.0.len()
    }
    fn get(&self, index: usize, ty: SqlType) -> Result<Value, RowError> {
        let v = self.0.get(index).ok_or(RowError::IndexOutOfRange {
            index,
            len: self.0.len(),
        })?;
        from_sql(v.into(), ty, index)
    }
}

pub(crate) struct SqliteRows {
    rows: std::vec::IntoIter<Vec<SqlValue>>,
    current: Option<SqliteRow>,
}

impl SqliteRows {
    pub(crate) fn new(rows: Vec<Vec<SqlValue>>) -> Self {
        Self {
            rows: rows.into_iter(),
            current: None,
        }
    }
}

impl RowCursor for SqliteRows {
    type Error = RowError;

    fn next_row(&mut self) -> Option<Result<&dyn rupa_core::Row, RowError>> {
        self.current = Some(SqliteRow(self.rows.next()?));
        self.current.as_ref().map(|r| Ok(r as &dyn rupa_core::Row))
    }
}
