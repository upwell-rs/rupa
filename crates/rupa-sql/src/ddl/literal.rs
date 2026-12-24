//! Checked literals: the only way data is written into DDL.

use std::fmt::Write as _;

use rupa_core::{DialectId, Value};

/// The type PostgreSQL binds `value` as, when its bare literal would read as
/// another type: `2` is an `integer` and `2.0` a `numeric`. An expression
/// writes such a literal cast to this type, so an index over it matches, and
/// computes like, the same expression with a bound parameter. MySQL needs no
/// cast: its floats are written in exponent form (see [`write`]).
pub(crate) fn bound_type(value: &Value, dialect: DialectId) -> Option<&'static str> {
    match (dialect, value) {
        (DialectId::Postgres, Value::I16(_)) => Some("SMALLINT"),
        (DialectId::Postgres, Value::I64(_)) => Some("BIGINT"),
        (DialectId::Postgres, Value::F32(_)) => Some("REAL"),
        (DialectId::Postgres, Value::F64(_)) => Some("DOUBLE PRECISION"),
        _ => None,
    }
}

/// Writes `value` as a literal of `dialect` into `out`, or returns `None`
/// when it has no safe literal form there.
///
/// Nothing is written when `None` is returned.
///
/// Booleans, integers, finite floats, text, enum labels and JSON are
/// supported. Floats are always written with a decimal point or an exponent (`2.0`, not `2`), so a
/// float never turns into an integer literal and changes the meaning of the
/// expression around it. An `f32` is written widened to `f64`, the value
/// drivers bind and engines compare (`0.1_f32` is `0.10000000149011612`), so a
/// literal matches the rows a bound parameter would. MySQL floats are
/// written in exponent form (`2e0`), which MySQL reads as `DOUBLE` where a
/// plain `2.0` would be an exact `DECIMAL`; a `CAST(.. AS DOUBLE)` would need
/// MySQL 8.0.17. Text is
/// quoted with doubled quotes. A backslash is refused on MySQL, where its
/// meaning depends on the server's SQL mode, and written as an `E'..'` escape
/// string on PostgreSQL, which means the same whatever
/// `standard_conforming_strings` is.
pub(crate) fn write(value: &Value, dialect: DialectId, out: &mut String) -> Option<()> {
    match value {
        Value::Bool(b) if dialect == DialectId::Sqlite => out.push(if *b { '1' } else { '0' }),
        Value::Bool(b) => out.push_str(if *b { "TRUE" } else { "FALSE" }),
        Value::I16(n) => _ = write!(out, "{n}"),
        Value::I32(n) => _ = write!(out, "{n}"),
        Value::I64(n) => _ = write!(out, "{n}"),
        Value::F32(n) if n.is_finite() => float(f64::from(*n), dialect, out),
        Value::F64(n) if n.is_finite() => float(*n, dialect, out),
        Value::Text(text) => quoted(text, dialect, out)?,
        Value::Enum(label) => quoted(label.as_str(), dialect, out)?,
        Value::Json(json) => quoted(&json.to_string(), dialect, out)?,
        _ => return None,
    }

    Some(())
}

fn float(n: f64, dialect: DialectId, out: &mut String) {
    if dialect == DialectId::MySql {
        _ = write!(out, "{n:e}");
    } else {
        _ = write!(out, "{n:?}");
    }
}

/// Writes `text` as a quoted string literal of `dialect` into `out`, or
/// returns `None`, writing nothing, when it has no safe form there: see
/// [`write`].
pub(super) fn quoted(text: &str, dialect: DialectId, out: &mut String) -> Option<()> {
    if text.contains('\0') || (dialect == DialectId::MySql && text.contains('\\')) {
        return None;
    }

    let escape = dialect == DialectId::Postgres && text.contains('\\');

    if escape {
        out.push('E');
    }

    out.push('\'');

    for c in text.chars() {
        match c {
            '\'' => out.push_str("''"),
            '\\' if escape => out.push_str("\\\\"),
            c => out.push(c),
        }
    }

    out.push('\'');

    Some(())
}
