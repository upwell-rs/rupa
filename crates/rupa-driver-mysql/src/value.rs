//! Conversions between rupa [`Value`]s and MySQL protocol values.
//!
//! UUIDs, JSON and decimals travel as text; `DateTime<Utc>` is stored as a
//! UTC `DATETIME(6)`; `bool` as `TINYINT(1)`.

#[cfg(feature = "chrono")]
use chrono::{Datelike, NaiveDate, NaiveDateTime, NaiveTime, Timelike};
use rupa_core::{RowCursor, RowError, SqlType, Value};

use crate::MySqlError;

#[cfg(test)]
mod tests;

/// A MySQL `DATETIME` value.
#[cfg(feature = "chrono")]
fn datetime(t: &NaiveDateTime) -> mysql::Value {
    mysql::Value::Date(
        t.year() as u16,
        t.month() as u8,
        t.day() as u8,
        t.hour() as u8,
        t.minute() as u8,
        t.second() as u8,
        t.nanosecond() / 1000,
    )
}

/// `values` as positional parameters.
pub(crate) fn params(values: &[Value]) -> Result<mysql::Params, MySqlError> {
    if values.is_empty() {
        return Ok(mysql::Params::Empty);
    }

    let positional = values.iter().map(to_mysql).collect::<Result<_, _>>()?;

    Ok(mysql::Params::Positional(positional))
}

pub(crate) fn to_mysql(v: &Value) -> Result<mysql::Value, MySqlError> {
    use mysql::Value as M;

    Ok(match v {
        Value::Null(_) => M::NULL,
        Value::Bool(b) => M::Int(i64::from(*b)),
        Value::I16(n) => M::Int(i64::from(*n)),
        Value::I32(n) => M::Int(i64::from(*n)),
        Value::I64(n) => M::Int(*n),
        Value::F32(n) => M::Float(*n),
        Value::F64(n) => M::Double(*n),
        Value::Text(s) => M::Bytes(s.clone().into_bytes()),
        Value::Enum(label) => M::Bytes(label.as_str().into()),
        Value::Set(set) => M::Int(set.labels().cast_signed()),
        Value::Bytes(b) => M::Bytes(b.to_vec()),
        #[cfg(feature = "uuid")]
        Value::Uuid(u) => M::Bytes(u.hyphenated().to_string().into_bytes()),
        #[cfg(feature = "chrono")]
        Value::Date(d) => M::Date(d.year() as u16, d.month() as u8, d.day() as u8, 0, 0, 0, 0),
        #[cfg(feature = "chrono")]
        Value::Time(t) => M::Time(
            false,
            0,
            t.hour() as u8,
            t.minute() as u8,
            t.second() as u8,
            t.nanosecond() / 1000,
        ),
        #[cfg(feature = "chrono")]
        Value::Timestamp(t) => datetime(t),
        #[cfg(feature = "chrono")]
        Value::TimestampTz(t) => datetime(&t.naive_utc()),
        Value::Json(j) => M::Bytes(j.to_string().into_bytes()),
        #[cfg(feature = "decimal")]
        Value::Decimal(d) => M::Bytes(d.to_string().into_bytes()),
        other => {
            return Err(MySqlError::Bind(format!(
                "{other:?}: enable the driver's matching feature"
            )));
        }
    })
}

/// Reads `v`, the value of column `index`, as `want`.
pub(crate) fn from_mysql(v: &mysql::Value, want: SqlType, index: usize) -> Result<Value, RowError> {
    use mysql::Value as M;
    let column = Column {
        index,
        want,
        found: kind(v),
    };

    Ok(match (want, v) {
        (_, M::NULL) => Value::Null(want),
        (SqlType::Bool, v) => Value::Bool(column.int(v)? != 0),
        (SqlType::I16, v) => Value::I16(column.narrow(column.int(v)?)?),
        (SqlType::I32, v) => Value::I32(column.narrow(column.int(v)?)?),
        (SqlType::I64, v) => Value::I64(column.int(v)?),
        (SqlType::F32 | SqlType::F64, M::Double(f)) => Value::F64(*f),
        (SqlType::F32 | SqlType::F64, M::Float(f)) => Value::F64(f64::from(*f)),
        (SqlType::Text, M::Bytes(b)) => Value::Text(column.utf8(b)?.to_owned()),
        (SqlType::Custom(ty), M::Bytes(b)) => ty.read_text(column.utf8(b)?),
        (SqlType::Bytes, M::Bytes(b)) => Value::Bytes(b.clone().into()),
        #[cfg(feature = "uuid")]
        (SqlType::Uuid, M::Bytes(b)) => {
            Value::Uuid(column.utf8(b)?.parse().map_err(column.refused())?)
        }
        #[cfg(feature = "chrono")]
        (SqlType::Date, v) => Value::Date(column.datetime(v)?.date()),
        #[cfg(feature = "chrono")]
        (SqlType::Time, M::Time(_, _, h, m, s, us)) => Value::Time(
            NaiveTime::from_hms_micro_opt(u32::from(*h), u32::from(*m), u32::from(*s), *us)
                .ok_or_else(|| column.invalid())?,
        ),
        #[cfg(feature = "chrono")]
        (SqlType::Timestamp, v) => Value::Timestamp(column.datetime(v)?),
        #[cfg(feature = "chrono")]
        (SqlType::TimestampTz, v) => Value::TimestampTz(column.datetime(v)?.and_utc()),
        (SqlType::Json, M::Bytes(b)) => {
            Value::Json(serde_json::from_slice(b).map_err(column.refused())?)
        }
        #[cfg(feature = "decimal")]
        (SqlType::Decimal, M::Bytes(b)) => Value::Decimal(
            rupa_core::decimal::parse_digits(column.utf8(b)?).map_err(column.refused())?,
        ),
        #[cfg(feature = "decimal")]
        (SqlType::Decimal, v @ (M::Int(_) | M::UInt(_))) => Value::Decimal(column.int(v)?.into()),
        _ => return Err(column.mismatch()),
    })
}

/// The kind of protocol value `v` is, for an error that refuses it.
fn kind(v: &mysql::Value) -> &'static str {
    use mysql::Value as M;

    match v {
        M::NULL => "NULL",
        M::Bytes(_) => "bytes",
        M::Int(_) => "integer",
        M::UInt(_) => "unsigned integer",
        M::Float(_) => "float",
        M::Double(_) => "double",
        M::Date(..) => "date",
        M::Time(..) => "time",
    }
}

/// The column a value is read from, and the errors that refuse it.
#[derive(Clone, Copy)]
struct Column {
    index: usize,
    want: SqlType,
    found: &'static str,
}

impl Column {
    /// The value's kind is never read as `want`.
    fn mismatch(self) -> RowError {
        RowError::mismatch(self.index, self.want, self.found)
    }

    /// The value is not a valid `want`, for no reason the parser gave.
    #[cfg(feature = "chrono")]
    fn invalid(self) -> RowError {
        RowError::invalid(self.index, self.want, self.found)
    }

    /// The value is not a valid `want`, for the reason the parser gave.
    fn refused<E>(self) -> impl FnOnce(E) -> RowError
    where
        E: std::error::Error + Send + Sync + 'static,
    {
        move |e| RowError::invalid_because(self.index, self.want, self.found, e)
    }

    /// Text, borrowed from the value.
    fn utf8(self, b: &[u8]) -> Result<&str, RowError> {
        std::str::from_utf8(b).map_err(self.refused())
    }

    /// An integer, from an integer or its digits.
    fn int(self, v: &mysql::Value) -> Result<i64, RowError> {
        match v {
            mysql::Value::Int(n) => Ok(*n),
            mysql::Value::UInt(n) => {
                i64::try_from(*n).map_err(|_| RowError::out_of_range(self.index, self.want, *n))
            }
            mysql::Value::Bytes(b) => self.utf8(b)?.parse().map_err(self.refused()),
            _ => Err(self.mismatch()),
        }
    }

    /// `n` as the narrower integer `T`, if it fits.
    fn narrow<T: TryFrom<i64>>(self, n: i64) -> Result<T, RowError> {
        T::try_from(n).map_err(|_| RowError::out_of_range(self.index, self.want, n))
    }

    /// A date and time, which MySQL sends for `DATE` and `DATETIME`.
    #[cfg(feature = "chrono")]
    fn datetime(self, v: &mysql::Value) -> Result<NaiveDateTime, RowError> {
        let mysql::Value::Date(y, mo, d, h, mi, s, us) = v else {
            return Err(self.mismatch());
        };

        NaiveDate::from_ymd_opt(i32::from(*y), u32::from(*mo), u32::from(*d))
            .and_then(|d| d.and_hms_micro_opt(u32::from(*h), u32::from(*mi), u32::from(*s), *us))
            .ok_or_else(|| self.invalid())
    }
}

struct MyRow(Vec<mysql::Value>);

impl rupa_core::Row for MyRow {
    fn len(&self) -> usize {
        self.0.len()
    }
    fn get(&self, index: usize, ty: SqlType) -> Result<Value, RowError> {
        from_mysql(
            self.0.get(index).ok_or(RowError::IndexOutOfRange {
                index,
                len: self.0.len(),
            })?,
            ty,
            index,
        )
    }
}

pub(crate) struct MyRows(std::vec::IntoIter<Vec<mysql::Value>>, Option<MyRow>);

impl MyRows {
    pub(crate) fn new(rows: Vec<Vec<mysql::Value>>) -> Self {
        Self(rows.into_iter(), None)
    }
}

impl RowCursor for MyRows {
    type Error = RowError;

    fn next_row(&mut self) -> Option<Result<&dyn rupa_core::Row, RowError>> {
        self.1 = Some(MyRow(self.0.next()?));
        self.1.as_ref().map(|r| Ok(r as &dyn rupa_core::Row))
    }
}
