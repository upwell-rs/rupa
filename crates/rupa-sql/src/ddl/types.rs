//! Per-dialect column types and default literals.
//!
//! Types match what each driver binds and decodes for the corresponding
//! `SqlType`, and the conformance schemas: MySQL stores UUIDs as `CHAR(36)`
//! and both timestamp kinds as `DATETIME(6)` (UTC); SQLite stores
//! everything without a native type as `TEXT`. Unbounded text and bytes use
//! MySQL's `LONGTEXT`/`LONGBLOB`, matching PostgreSQL's capacity. Bounded and
//! fixed-length bytes are `VARBINARY(n)` on MySQL, `BYTEA` on PostgreSQL and
//! `BLOB` on SQLite. A bound the type does not enforce gets a length `CHECK`
//! ([`length_check`]): bytes on PostgreSQL, whose `VARCHAR` is bounded
//! already, bytes and text on SQLite, and a fixed length on MySQL.
//!
//! SQLite has no exact decimal: `NUMERIC(P, S)` is stored as a scaled
//! `INTEGER` (the value times `10^S`), which compares, sorts, sums and
//! indexes numerically and exactly. A 64-bit integer holds every 18-digit
//! mantissa, so SQLite refuses a larger precision.

use rupa_core::DialectId;
use rupa_core::schema::{ColumnDef, ColumnDefault, ColumnSpec, ColumnType, TypeSupport};

use super::custom::CurrentTypes;
use super::{SchemaError, custom, literal, now};

/// The most digits of a decimal SQLite stores exactly, as an `i64`.
const SQLITE_DECIMAL_DIGITS: u8 = 18;

/// The type name of `column` on `dialect`, once the types are `current`.
pub(super) fn type_name(
    column: &ColumnDef,
    dialect: DialectId,
    current: CurrentTypes<'_>,
) -> Result<String, SchemaError> {
    let invalid = || SchemaError::InvalidType {
        column: column.name,
        ty: column.ty,
    };
    let name = match (column.ty, dialect) {
        (ColumnType::Kind(spec), _) => return kind_name(column, *spec, dialect),
        (ColumnType::Custom(ty), _) => return custom::type_name(column, ty, dialect, current),
        (ColumnType::VarChar(0) | ColumnType::VarBinary(0) | ColumnType::Binary(0), _) => {
            return Err(invalid());
        }
        (ColumnType::VarBinary(n) | ColumnType::Binary(n), DialectId::MySql) => {
            return mysql_varbinary(column, n);
        }
        (ColumnType::Decimal { precision: 0, .. }, _) => {
            return Err(SchemaError::UndeclaredDecimal {
                column: column.name,
            });
        }
        (ColumnType::Decimal { precision, scale }, _) if precision > 65 || scale > precision => {
            return Err(invalid());
        }
        (ColumnType::Decimal { precision, scale }, DialectId::Postgres) => {
            return Ok(format!("NUMERIC({precision}, {scale})"));
        }
        (ColumnType::Decimal { precision, scale }, DialectId::MySql) => {
            return Ok(format!("DECIMAL({precision}, {scale})"));
        }
        (ColumnType::Decimal { precision, scale }, DialectId::Sqlite)
            if precision > SQLITE_DECIMAL_DIGITS =>
        {
            return Err(SchemaError::DecimalPrecision {
                column: column.name,
                precision,
                scale,
                dialect,
                max: SQLITE_DECIMAL_DIGITS,
            });
        }
        (ColumnType::VarChar(n), DialectId::Postgres | DialectId::MySql) => {
            return Ok(format!("VARCHAR({n})"));
        }
        (ty, DialectId::Postgres) => postgres(ty),
        (ty, DialectId::MySql) => mysql(ty),
        (ty, _) => sqlite(ty),
    };

    Ok(name.to_owned())
}

/// The longest MySQL `VARBINARY`, in bytes. The server also limits a row to
/// 65,535 bytes in all, which it checks itself.
const MYSQL_VARBINARY_MAX: u32 = 65_535;

/// MySQL's `VARBINARY(n)`, if `n` is at most [`MYSQL_VARBINARY_MAX`] bytes.
///
/// A fixed length is `VARBINARY(n)` too, with an exact length check: MySQL
/// pads a shorter value written to `BINARY(n)` with zero bytes before any
/// `CHECK` sees it, so `BINARY(n)` cannot refuse one.
fn mysql_varbinary(column: &ColumnDef, n: u32) -> Result<String, SchemaError> {
    if n > MYSQL_VARBINARY_MAX {
        return Err(SchemaError::TypeLength {
            column: column.name,
            ty: column.ty,
            dialect: DialectId::MySql,
            max: MYSQL_VARBINARY_MAX,
        });
    }

    Ok(format!("VARBINARY({n})"))
}

/// The column `CHECK (<open>column<close> <op> n)` that bounds a value whose
/// type on the dialect does not enforce it: `BYTEA` on PostgreSQL, `BLOB`
/// and `TEXT` on SQLite, and a fixed length in MySQL's `VARBINARY(n)`.
#[derive(Debug, Clone, Copy)]
pub(super) struct LengthCheck {
    pub(super) open: &'static str,
    pub(super) close: &'static str,
    pub(super) op: &'static str,
    pub(super) n: u32,
}

/// SQLite's byte length of a value of any storage class.
const BLOB_LENGTH: (&str, &str) = ("length(CAST(", " AS BLOB))");

/// The length check of a `ty` column on `dialect`, if it needs one.
///
/// SQLite stores any value in any column, and its `length()` counts
/// characters of `TEXT` but bytes of a `BLOB`. A byte bound therefore casts
/// to `BLOB` first, which counts the bytes of either storage class. A
/// `VarChar` bound counts the characters of `TEXT`; a `BLOB` stored there
/// is held to `N` bytes, which never admits more than `N` characters.
pub(super) fn length_check(ty: ColumnType, dialect: DialectId) -> Option<LengthCheck> {
    let ((open, close), (op, n)) = match (ty, dialect) {
        (ColumnType::VarChar(n), DialectId::Sqlite) => (("length(", ")"), ("<=", n)),
        (ColumnType::VarBinary(n), DialectId::Postgres) => (("octet_length(", ")"), ("<=", n)),
        (ColumnType::Binary(n), DialectId::Postgres) => (("octet_length(", ")"), ("=", n)),
        (ColumnType::VarBinary(n), DialectId::Sqlite) => (BLOB_LENGTH, ("<=", n)),
        (ColumnType::Binary(n), DialectId::Sqlite) => (BLOB_LENGTH, ("=", n)),
        (ColumnType::Binary(n), DialectId::MySql) => (("length(", ")"), ("=", n)),
        _ => return None,
    };

    Some(LengthCheck { open, close, op, n })
}

/// A kind's type on `dialect`: `name(arg, ..)`, or `name` without arguments.
fn kind_name(
    column: &ColumnDef,
    spec: ColumnSpec,
    dialect: DialectId,
) -> Result<String, SchemaError> {
    let (name, args) = match spec.support(dialect) {
        TypeSupport::Named { name, args } => (name, args),
        TypeSupport::Unsupported(reason) => {
            return Err(SchemaError::UnsupportedType {
                column: column.name,
                kind: spec.name,
                dialect,
                reason,
            });
        }
    };
    let args = args.iter().map(u32::to_string).collect::<Vec<_>>();

    if args.is_empty() {
        return Ok(name.to_owned());
    }

    Ok(format!("{name}({})", args.join(", ")))
}

fn postgres(ty: ColumnType) -> &'static str {
    match ty {
        ColumnType::Bool => "BOOLEAN",
        ColumnType::SmallInt => "SMALLINT",
        ColumnType::Int => "INTEGER",
        ColumnType::BigInt => "BIGINT",
        ColumnType::Real => "REAL",
        ColumnType::Double => "DOUBLE PRECISION",
        ColumnType::Text => "TEXT",
        ColumnType::Bytes | ColumnType::VarBinary(_) | ColumnType::Binary(_) => "BYTEA",
        ColumnType::Uuid => "UUID",
        ColumnType::Date => "DATE",
        ColumnType::Time => "TIME",
        ColumnType::Timestamp => "TIMESTAMP",
        ColumnType::TimestampTz => "TIMESTAMPTZ",
        ColumnType::Json => "JSONB",
        ColumnType::Decimal { .. }
        | ColumnType::VarChar(_)
        | ColumnType::Kind(_)
        | ColumnType::Custom(_) => {
            unreachable!("handled by type_name")
        }
    }
}

fn mysql(ty: ColumnType) -> &'static str {
    match ty {
        ColumnType::Bool => "BOOLEAN",
        ColumnType::SmallInt => "SMALLINT",
        ColumnType::Int => "INT",
        ColumnType::BigInt => "BIGINT",
        ColumnType::Real => "FLOAT",
        ColumnType::Double => "DOUBLE",
        ColumnType::Text => "LONGTEXT",
        ColumnType::Bytes => "LONGBLOB",
        ColumnType::Uuid => "CHAR(36)",
        ColumnType::Date => "DATE",
        ColumnType::Time => "TIME(6)",
        ColumnType::Timestamp | ColumnType::TimestampTz => "DATETIME(6)",
        ColumnType::Json => "JSON",
        ColumnType::Decimal { .. }
        | ColumnType::VarChar(_)
        | ColumnType::VarBinary(_)
        | ColumnType::Binary(_)
        | ColumnType::Kind(_)
        | ColumnType::Custom(_) => {
            unreachable!("handled by type_name")
        }
    }
}

fn sqlite(ty: ColumnType) -> &'static str {
    match ty {
        ColumnType::Bool
        | ColumnType::SmallInt
        | ColumnType::Int
        | ColumnType::BigInt
        | ColumnType::Decimal { .. } => "INTEGER",
        ColumnType::Real | ColumnType::Double => "REAL",
        ColumnType::Bytes | ColumnType::VarBinary(_) | ColumnType::Binary(_) => "BLOB",
        ColumnType::Text
        | ColumnType::VarChar(_)
        | ColumnType::Uuid
        | ColumnType::Date
        | ColumnType::Time
        | ColumnType::Timestamp
        | ColumnType::TimestampTz
        | ColumnType::Json => "TEXT",
        ColumnType::Kind(_) | ColumnType::Custom(_) => unreachable!("handled by type_name"),
    }
}

/// Whether `ty` is an integer type, as identity columns require.
pub(super) fn is_integer(ty: ColumnType) -> bool {
    matches!(
        ty,
        ColumnType::SmallInt | ColumnType::Int | ColumnType::BigInt
    )
}

/// MySQL cannot key or index these without a prefix length, and needs an
/// expression (parenthesized) default for them.
pub(super) fn mysql_unbounded(ty: ColumnType) -> bool {
    match ty {
        ColumnType::Kind(spec) => !spec.bounded,
        ty => matches!(ty, ColumnType::Text | ColumnType::Bytes | ColumnType::Json),
    }
}

/// The `DEFAULT` clause value of `column`.
///
/// Expressions are parenthesized, the form every dialect accepts for any
/// type. Values are written as checked [`literal`]s, and the current time as
/// [`now`] has it. SQLite refuses the raw one.
pub(super) fn default(
    column: &ColumnDef,
    default: &ColumnDefault,
    dialect: DialectId,
) -> Result<String, SchemaError> {
    let refused = || SchemaError::Default {
        column: column.name,
        dialect,
    };
    let mut out = String::new();
    let value = match default {
        ColumnDefault::Sql(sql) if dialect == DialectId::Sqlite && now::is_raw(column.ty, sql) => {
            return Err(SchemaError::RawNowDefault {
                column: column.name,
                sql,
                dialect,
            });
        }
        ColumnDefault::Sql(sql) | ColumnDefault::Verbatim(sql) => return Ok(format!("({sql})")),
        ColumnDefault::Now => {
            return now::default(column.ty, dialect).map(str::to_owned).ok_or(
                SchemaError::NowDefault {
                    column: column.name,
                    ty: column.ty,
                },
            );
        }
        ColumnDefault::Value(value) => value,
    };

    literal::write(value, dialect, &mut out).ok_or_else(refused)?;

    if dialect == DialectId::MySql && mysql_unbounded(column.ty) {
        return Ok(format!("({out})"));
    }

    Ok(out)
}
