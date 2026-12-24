//! The Rust type of a database type rupa knows.

use rupa_migrate::DatabaseColumnType;
use rupa_migrate::schema::ColumnType;

/// The field type of `ty`, if rupa has one, without the `Option` of a
/// nullable column. The types and crates are named through `__rupa`, the
/// alias `include_schema!` declares, so the application needs no dependency
/// of its own.
pub(super) fn field_type(ty: &DatabaseColumnType) -> Option<String> {
    match ty {
        DatabaseColumnType::Known(ty) => known(*ty),
        DatabaseColumnType::Array(element) => match element.as_ref() {
            DatabaseColumnType::Known(ty) => {
                known(*ty).map(|rust| format!("::std::vec::Vec<{rust}>"))
            }
            _ => None,
        },
        _ => None,
    }
}

/// A scalar column type's Rust type.
fn known(ty: ColumnType) -> Option<String> {
    const DEPS: &str = "__rupa::core::__deps";

    let rust = match ty {
        ColumnType::Bool => "bool".to_owned(),
        ColumnType::SmallInt => "i16".to_owned(),
        ColumnType::Int => "i32".to_owned(),
        ColumnType::BigInt => "i64".to_owned(),
        ColumnType::Real => "f32".to_owned(),
        ColumnType::Double => "f64".to_owned(),
        ColumnType::Decimal { precision, scale } => {
            format!("__rupa::Decimal<{precision}, {scale}>")
        }
        ColumnType::Text => "::std::string::String".to_owned(),
        ColumnType::VarChar(n) => format!("__rupa::VarChar<{n}>"),
        ColumnType::Bytes => format!("{DEPS}::bytes::Bytes"),
        ColumnType::VarBinary(n) => format!("__rupa::VarBinary<{n}>"),
        ColumnType::Binary(n) => format!("[u8; {n}]"),
        ColumnType::Uuid => format!("{DEPS}::uuid::Uuid"),
        ColumnType::Date => format!("{DEPS}::chrono::NaiveDate"),
        ColumnType::Time => format!("{DEPS}::chrono::NaiveTime"),
        ColumnType::Timestamp => format!("{DEPS}::chrono::NaiveDateTime"),
        ColumnType::TimestampTz => format!("{DEPS}::chrono::DateTime<{DEPS}::chrono::Utc>"),
        ColumnType::Json => {
            format!("__rupa::Json<{DEPS}::serde_json::Value>")
        }
        ColumnType::Kind(_) | ColumnType::Custom(_) => return None,
    };

    Some(rust)
}
