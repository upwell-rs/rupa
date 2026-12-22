//! The types rupa reads and writes on each engine, by how the engine spells
//! them.
//!
//! A type is here only if every driver of the engine reads and writes its
//! Rust type. Where an engine stores several Rust types in one of its own,
//! this picks one: SQLite's `INTEGER` is an `i64` even if it holds decimals.

use rupa_core::schema::ColumnType;

use crate::labels::{self, Labelled};
use crate::{DatabaseColumnType, Engine, EnumColumnKind};

#[cfg(test)]
mod tests;

/// The most digits `Decimal<P, S>` holds.
const DECIMAL_DIGITS: u32 = 28;

/// A type name in lower case with single spaces, and its arguments, wherever
/// in the name they stood: `timestamp(3) without time zone` is
/// `timestamp without time zone` with 3.
struct Spelling {
    name: String,
    arguments: Vec<u32>,
}

impl Spelling {
    /// Reads `declared`; `None` if an argument isn't a plain number.
    fn parse(declared: &str) -> Option<Self> {
        let (before, rest) = declared.split_once('(').unwrap_or((declared, ")"));
        let (arguments, after) = rest.split_once(')')?;
        let words: Vec<&str> = before
            .split_whitespace()
            .chain(after.split_whitespace())
            .collect();
        let arguments = match arguments.trim() {
            "" => Vec::new(),
            arguments => arguments
                .split(',')
                .map(|argument| argument.trim().parse().ok())
                .collect::<Option<_>>()?,
        };

        Some(Self {
            name: words.join(" ").to_ascii_lowercase(),
            arguments,
        })
    }
}

/// The type `engine` spells `declared`; `Unknown` if rupa has none for it.
pub(in crate::database::read) fn column_type(engine: Engine, declared: &str) -> DatabaseColumnType {
    let declared = declared.trim();

    if engine == Engine::Postgres
        && let Some(element) = declared.strip_suffix("[]")
    {
        return match column_type(engine, element) {
            DatabaseColumnType::Unknown => DatabaseColumnType::Unknown,
            element => DatabaseColumnType::Array(Box::new(element)),
        };
    }

    if engine == Engine::MySql
        && let Some(Labelled {
            kind,
            labels,
            rest: "",
        }) = labels::parse(declared)
    {
        return match kind {
            EnumColumnKind::Enum => DatabaseColumnType::Enum(labels),
            EnumColumnKind::Set => DatabaseColumnType::Set(labels),
        };
    }

    let known = Spelling::parse(declared).and_then(|spelling| {
        let name = spelling.name.as_str();
        let arguments = spelling.arguments.as_slice();

        match engine {
            Engine::Postgres => postgres(name, arguments),
            Engine::MySql => mysql(name, arguments),
            Engine::Sqlite => sqlite(name, arguments),
        }
    });

    known.map_or(DatabaseColumnType::Unknown, DatabaseColumnType::Known)
}

fn postgres(name: &str, arguments: &[u32]) -> Option<ColumnType> {
    let ty = match (name, arguments) {
        ("boolean", []) => ColumnType::Bool,
        ("smallint" | "smallserial", []) => ColumnType::SmallInt,
        ("integer" | "serial", []) => ColumnType::Int,
        ("bigint" | "bigserial", []) => ColumnType::BigInt,
        ("real", []) => ColumnType::Real,
        ("double precision", []) => ColumnType::Double,
        ("numeric", arguments) => return decimal(arguments),
        ("text" | "varchar" | "character varying", []) => ColumnType::Text,
        ("varchar" | "character varying", &[length]) => return varchar(length),
        ("bytea", []) => ColumnType::Bytes,
        ("uuid", []) => ColumnType::Uuid,
        ("date", []) => ColumnType::Date,
        ("time" | "time without time zone", [] | [_]) => ColumnType::Time,
        ("timestamp" | "timestamp without time zone", [] | [_]) => ColumnType::Timestamp,
        ("timestamptz" | "timestamp with time zone", [] | [_]) => ColumnType::TimestampTz,
        ("jsonb", []) => ColumnType::Json,
        _ => return None,
    };

    Some(ty)
}

fn mysql(name: &str, arguments: &[u32]) -> Option<ColumnType> {
    let ty = match (name, arguments) {
        ("boolean", []) | ("tinyint", [1]) => ColumnType::Bool,
        ("smallint", []) => ColumnType::SmallInt,
        ("int", []) => ColumnType::Int,
        ("bigint", []) => ColumnType::BigInt,
        ("float", []) => ColumnType::Real,
        ("double", []) => ColumnType::Double,
        ("decimal", arguments) => return decimal(arguments),
        ("tinytext" | "text" | "mediumtext" | "longtext", []) => ColumnType::Text,
        ("varchar" | "char", &[length]) => return varchar(length),
        ("tinyblob" | "blob" | "mediumblob" | "longblob", []) | ("varbinary", [_]) => {
            ColumnType::Bytes
        }
        ("date", []) => ColumnType::Date,
        ("time", [] | [_]) => ColumnType::Time,
        ("datetime", [] | [_]) => ColumnType::Timestamp,
        ("timestamp", [] | [_]) => ColumnType::TimestampTz,
        ("json", []) => ColumnType::Json,
        _ => return None,
    };

    Some(ty)
}

fn sqlite(name: &str, arguments: &[u32]) -> Option<ColumnType> {
    let ty = match (name, arguments) {
        ("boolean", []) => ColumnType::Bool,
        ("integer" | "int" | "bigint", []) => ColumnType::BigInt,
        ("real" | "double", []) => ColumnType::Double,
        ("text", []) => ColumnType::Text,
        ("varchar", &[length]) => return varchar(length),
        ("blob", []) => ColumnType::Bytes,
        ("date", []) => ColumnType::Date,
        ("time", []) => ColumnType::Time,
        ("datetime" | "timestamp", []) => ColumnType::Timestamp,
        ("json", []) => ColumnType::Json,
        _ => return None,
    };

    Some(ty)
}

/// Bounded text, if the bound leaves room for any.
fn varchar(length: u32) -> Option<ColumnType> {
    (length > 0).then_some(ColumnType::VarChar(length))
}

/// A decimal of `precision, scale`, or of `precision` alone, that
/// `Decimal<P, S>` holds.
fn decimal(arguments: &[u32]) -> Option<ColumnType> {
    let (precision, scale) = match *arguments {
        [precision] => (precision, 0),
        [precision, scale] => (precision, scale),
        _ => return None,
    };

    if !(1..=DECIMAL_DIGITS).contains(&precision) || scale > precision {
        return None;
    }

    Some(ColumnType::Decimal {
        precision: u8::try_from(precision).ok()?,
        scale: u8::try_from(scale).ok()?,
    })
}
