//! [`Backend`] for [`sqlx::Postgres`]: values bound with their own types,
//! integers read at any width, composites checked against the catalog.

use rupa_core::{RowError, SqlType, Value};
use sqlx::postgres::{PgArguments, PgRow};
use sqlx::{Arguments as _, Column as _, Row as _, TypeInfo as _};

use super::{array, composite, custom, set};
use crate::backend::BoxDynError;
use crate::backend::sealed::Sealed;
use crate::composites::Composites;
use crate::rows::{driver, int};
use crate::{Backend, SqlxError};

crate::backend::sqlx_lazy!(sqlx::Postgres, sqlx::postgres::PgRow);

impl Sealed for sqlx::Postgres {}

impl Backend for sqlx::Postgres {
    type Dialect = rupa_core::Postgres;
    #[cfg(feature = "migrations")]
    type Migration = rupa_migrate::protocol::postgres::State;
    const DRIVER: &'static str = "sqlx-postgres";
    const SCHEMES: &'static [&'static str] = &["postgres", "postgresql"];

    fn bind(
        args: &mut PgArguments,
        value: &Value,
        composites: &Composites,
    ) -> Result<(), BoxDynError> {
        match value {
            Value::Null(ty) => null(args, *ty, composites),
            Value::Bool(v) => args.add(*v),
            Value::I16(v) => args.add(*v),
            Value::I32(v) => args.add(*v),
            Value::I64(v) => args.add(*v),
            Value::F32(v) => args.add(*v),
            Value::F64(v) => args.add(*v),
            Value::Text(v) => args.add(v.as_str()),
            Value::Enum(v) => custom::bind(args, v.ty(), Some(v.as_str())),
            Value::Composite(value) => args.add(composite::Record { value, composites }),
            Value::Array(value) => args.add(array::Param {
                ty: value.ty(),
                value: Some(value),
                composites,
            }),
            Value::Set(value) => args.add(set::Param(Some(value.bits()))),
            Value::Bytes(v) => args.add(&v[..]),
            #[cfg(feature = "uuid")]
            Value::Uuid(v) => args.add(*v),
            #[cfg(feature = "chrono")]
            Value::Date(v) => args.add(*v),
            #[cfg(feature = "chrono")]
            Value::Time(v) => args.add(*v),
            #[cfg(feature = "chrono")]
            Value::Timestamp(v) => args.add(*v),
            #[cfg(feature = "chrono")]
            Value::TimestampTz(v) => args.add(*v),
            Value::Json(v) => args.add(sqlx::types::Json(v)),
            #[cfg(feature = "decimal")]
            Value::Decimal(v) => args.add(*v),
            other => Err(format!("unsupported parameter value {other:?}").into()),
        }
    }

    fn read(row: &PgRow, index: usize, want: SqlType) -> Result<Value, RowError> {
        let column_type = row.column(index).type_info().name();
        let mismatch = || RowError::mismatch(index, want, column_type.to_owned());
        macro_rules! get {
            ($t:ty) => {
                row.try_get::<Option<$t>, _>(index)
                    .map_err(driver(index, want))?
            };
        }
        let null = Value::Null(want);
        Ok(match want {
            SqlType::Bool => get!(bool).map_or(null, Value::Bool),
            SqlType::I16 | SqlType::I32 | SqlType::I64 => {
                let n = match column_type {
                    "INT2" => get!(i16).map(i64::from),
                    "INT4" => get!(i32).map(i64::from),
                    "INT8" => get!(i64),
                    _ => return Err(mismatch()),
                };
                match n {
                    None => null,
                    Some(n) => int(n, want, index)?,
                }
            }
            SqlType::F32 => get!(f32).map_or(null, Value::F32),
            SqlType::F64 => match column_type {
                "FLOAT4" => get!(f32).map_or(null, |v| Value::F64(f64::from(v))),
                _ => get!(f64).map_or(null, Value::F64),
            },
            SqlType::Text => get!(String).map_or(null, Value::Text),
            SqlType::Bytes => get!(Vec<u8>).map_or(null, |b| Value::Bytes(b.into())),
            #[cfg(feature = "uuid")]
            SqlType::Uuid => get!(uuid::Uuid).map_or(null, Value::Uuid),
            #[cfg(feature = "chrono")]
            SqlType::Date => get!(chrono::NaiveDate).map_or(null, Value::Date),
            #[cfg(feature = "chrono")]
            SqlType::Time => get!(chrono::NaiveTime).map_or(null, Value::Time),
            #[cfg(feature = "chrono")]
            SqlType::Timestamp => get!(chrono::NaiveDateTime).map_or(null, Value::Timestamp),
            #[cfg(feature = "chrono")]
            SqlType::TimestampTz => {
                get!(chrono::DateTime<chrono::Utc>).map_or(null, Value::TimestampTz)
            }
            SqlType::Json => get!(serde_json::Value).map_or(null, Value::Json),
            SqlType::Custom(ty) if ty.is_array() => array::read(row, index, ty)?,
            SqlType::Custom(ty) if ty.is_set() => {
                get!(set::Bits).map_or(null, |bits| Value::I64(bits.0.cast_signed()))
            }
            SqlType::Custom(ty) if ty.is_composite() => match get!(composite::Decoded) {
                None => null,
                Some(decoded) => {
                    composite::convert(ty, decoded).map_err(|e| match e.into_fields() {
                        Ok(fields) => RowError::fields(index, fields),
                        Err(e) => RowError::read(index, want, e),
                    })?
                }
            },
            SqlType::Custom(ty) => {
                get!(custom::Label<'_>).map_or(null, |label| ty.read_text(label.text))
            }
            #[cfg(feature = "decimal")]
            SqlType::Decimal => get!(rust_decimal::Decimal).map_or(null, Value::Decimal),
            #[cfg(not(all(feature = "chrono", feature = "uuid", feature = "decimal")))]
            other => return Err(RowError::not_enabled(other)),
        })
    }

    async fn resolve(
        conn: &mut sqlx::PgConnection,
        composites: &mut Composites,
        values: &[Value],
    ) -> Result<(), SqlxError> {
        composite::resolve(conn, composites, values).await
    }

    crate::backend::sqlx_io!(sqlx::Postgres);

    /// The simple-query protocol runs several statements in one round trip.
    async fn script(conn: &mut sqlx::PgConnection, sql: &str) -> Result<(), SqlxError> {
        sqlx::raw_sql(sqlx::AssertSqlSafe(sql))
            .execute(&mut *conn)
            .await
            .map(drop)
            .map_err(SqlxError::from)
    }
}

/// A `NULL` of the Postgres type matching `ty`.
fn null(args: &mut PgArguments, ty: SqlType, composites: &Composites) -> Result<(), BoxDynError> {
    match ty {
        SqlType::Bool => args.add(None::<bool>),
        SqlType::I16 => args.add(None::<i16>),
        SqlType::I32 => args.add(None::<i32>),
        SqlType::I64 => args.add(None::<i64>),
        SqlType::F32 => args.add(None::<f32>),
        SqlType::F64 => args.add(None::<f64>),
        SqlType::Text => args.add(None::<&str>),
        SqlType::Bytes => args.add(None::<&[u8]>),
        #[cfg(feature = "uuid")]
        SqlType::Uuid => args.add(None::<uuid::Uuid>),
        #[cfg(feature = "chrono")]
        SqlType::Date => args.add(None::<chrono::NaiveDate>),
        #[cfg(feature = "chrono")]
        SqlType::Time => args.add(None::<chrono::NaiveTime>),
        #[cfg(feature = "chrono")]
        SqlType::Timestamp => args.add(None::<chrono::NaiveDateTime>),
        #[cfg(feature = "chrono")]
        SqlType::TimestampTz => args.add(None::<chrono::DateTime<chrono::Utc>>),
        SqlType::Custom(ty) if ty.is_array() => args.add(array::Param {
            ty,
            value: None,
            composites,
        }),
        SqlType::Custom(ty) if ty.is_set() => args.add(set::Param(None)),
        SqlType::Custom(ty) => custom::bind(args, ty, None),
        SqlType::Json => args.add(None::<sqlx::types::Json<serde_json::Value>>),
        #[cfg(feature = "decimal")]
        SqlType::Decimal => args.add(None::<rust_decimal::Decimal>),
        #[cfg(not(all(feature = "chrono", feature = "uuid", feature = "decimal")))]
        other => Err(RowError::not_enabled(other).into()),
    }
}
