//! Conversions: casts, and JSON paths.

use rupa_core::ir::PathSeg;
use rupa_core::{SqlType, Value};

use super::compare::{Num, num};
use crate::MemoryError;

/// `->` / `->>`: a missing key or index, or a path through a non-container,
/// is SQL NULL. With `->>`, JSON `null` is SQL NULL too.
///
/// Numbers and booleans print the same in serde_json and Postgres.
/// Objects and arrays do not (jsonb normalizes key order and spacing).
pub(super) fn json_path(
    value: Value,
    path: &[PathSeg],
    as_text: bool,
) -> Result<Value, MemoryError> {
    let null = Value::Null(if as_text {
        SqlType::Text
    } else {
        SqlType::Json
    });

    let mut cur = match value {
        Value::Json(j) => j,
        Value::Null(_) => return Ok(null),
        other => {
            return Err(MemoryError::Type(format!(
                "JSON path on non-JSON value {other:?}"
            )));
        }
    };

    for seg in path {
        let next = match (seg, &mut cur) {
            (PathSeg::Key(k), serde_json::Value::Object(m)) => m.remove(*k),
            (PathSeg::Index(i), serde_json::Value::Array(a)) => {
                let i = *i as usize;
                (i < a.len()).then(|| a.swap_remove(i))
            }
            _ => None,
        };

        match next {
            Some(v) => cur = v,
            None => return Ok(null),
        }
    }

    Ok(match (as_text, cur) {
        (false, j) => Value::Json(j),
        (true, serde_json::Value::Null) => null,
        (true, serde_json::Value::String(s)) => Value::Text(s),
        (true, j @ (serde_json::Value::Number(_) | serde_json::Value::Bool(_))) => {
            Value::Text(j.to_string())
        }
        (true, _) => {
            return Err(MemoryError::Unsupported(
                "->> on a JSON object or array".into(),
            ));
        }
    })
}

/// Text kept to its first `len` characters, as PostgreSQL's cast to
/// `varchar(len)` keeps it. Text that fits is returned as it is.
pub(super) fn varchar_cast(v: Value, len: u32) -> Result<Value, MemoryError> {
    match v {
        Value::Text(mut text) => {
            if let Some((end, _)) = text.char_indices().nth(len as usize) {
                text.truncate(end);
            }

            Ok(Value::Text(text))
        }
        Value::Null(_) => Ok(Value::Null(SqlType::Text)),
        other => Err(MemoryError::Type(format!(
            "cannot cast {other:?} to text of at most {len} characters"
        ))),
    }
}

pub(super) fn cast(v: Value, ty: SqlType) -> Result<Value, MemoryError> {
    let fail = |v: &Value| MemoryError::Type(format!("cannot cast {v:?} to {ty:?}"));
    if v.is_null() {
        return Ok(Value::Null(ty));
    }

    let v = match v {
        Value::Array(array) if SqlType::Custom(array.ty()) == ty => {
            return Ok(Value::Array(array));
        }
        v => v,
    };

    let int = |v: &Value| -> Option<i128> {
        match num(v)? {
            Num::Int(i) => Some(i),
            Num::Float(_) => None,
        }
    };
    let text = match &v {
        Value::Text(s) => Some(s.trim()),
        _ => None,
    };

    let out = match ty {
        SqlType::Bool => match (&v, text) {
            (Value::Bool(b), _) => Some(Value::Bool(*b)),
            (_, Some(t)) => match t.to_ascii_lowercase().as_str() {
                "t" | "true" | "y" | "yes" | "on" | "1" => Some(Value::Bool(true)),
                "f" | "false" | "n" | "no" | "off" | "0" => Some(Value::Bool(false)),
                _ => None,
            },
            _ => None,
        },
        SqlType::I16 => text
            .and_then(|t| t.parse().ok())
            .or_else(|| int(&v)?.try_into().ok())
            .map(Value::I16),
        SqlType::I32 => text
            .and_then(|t| t.parse().ok())
            .or_else(|| int(&v)?.try_into().ok())
            .map(Value::I32),
        SqlType::I64 => text
            .and_then(|t| t.parse().ok())
            .or_else(|| int(&v)?.try_into().ok())
            .map(Value::I64),
        SqlType::F64 => text
            .and_then(|t| t.parse().ok())
            .or(match num(&v) {
                Some(Num::Int(i)) => Some(i as f64),
                Some(Num::Float(f)) => Some(f),
                None => None,
            })
            .map(Value::F64),
        SqlType::Text => match &v {
            Value::Text(s) => Some(Value::Text(s.clone())),
            Value::Bool(b) => Some(Value::Text(b.to_string())),
            other => int(other).map(|i| Value::Text(i.to_string())),
        },
        SqlType::Custom(ty) => match &v {
            Value::Enum(label) if label.ty() == ty => Some(Value::Enum(*label)),
            Value::Set(set) if set.ty() == ty => Some(Value::Set(*set)),
            Value::Text(label) => Some(ty.read_text(label)),
            _ => None,
        },
        SqlType::Json => match (&v, text) {
            (Value::Json(j), _) => Some(Value::Json(j.clone())),
            (_, Some(t)) => serde_json::from_str(t).ok().map(Value::Json),
            _ => None,
        },
        #[cfg(feature = "uuid")]
        SqlType::Uuid => text.and_then(|t| t.parse().ok()).map(Value::Uuid),
        #[cfg(feature = "decimal")]
        SqlType::Decimal => match &v {
            Value::Decimal(d) => Some(Value::Decimal(*d)),
            other => text
                .and_then(|t| rupa_core::decimal::parse_digits(t).ok())
                .or_else(|| {
                    rupa_core::decimal::rust_decimal::Decimal::try_from_i128_with_scale(
                        int(other)?,
                        0,
                    )
                    .ok()
                })
                .map(Value::Decimal),
        },
        _ => return Err(MemoryError::Unsupported(format!("cast to {ty:?}"))),
    };

    out.ok_or_else(|| fail(&v))
}
