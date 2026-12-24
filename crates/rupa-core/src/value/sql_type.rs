//! [`SqlType`], the type tag of a value.

use crate::custom::CustomType;

/// SQL-level type tag. Used for typed nulls, casts and as a decode hint for drivers.
/// Deliberately exhaustive so every renderer and driver must map new variants.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SqlType {
    /// `boolean`.
    Bool,
    /// `smallint`.
    I16,
    /// `integer`.
    I32,
    /// `bigint`.
    I64,
    /// `real`.
    F32,
    /// `double precision`.
    F64,
    /// `text`.
    Text,
    /// `bytea` / `BLOB`.
    Bytes,
    /// `uuid` (text in dialects without one).
    Uuid,
    /// `date`.
    Date,
    /// `time` (without time zone).
    Time,
    /// `timestamp` (without time zone).
    Timestamp,
    /// `timestamptz`: an instant, stored in UTC.
    TimestampTz,
    /// `jsonb` / `JSON` / JSON text.
    Json,
    /// `numeric` / `DECIMAL`: an exact decimal (a scaled `INTEGER` in
    /// SQLite).
    Decimal,
    /// A type of one's own, such as an enum column's.
    Custom(&'static CustomType),
}

impl SqlType {
    /// The cargo feature values of this type need (`"chrono"`, `"uuid"`), if
    /// any.
    pub const fn feature(self) -> Option<&'static str> {
        match self {
            SqlType::Uuid => Some("uuid"),
            SqlType::Date | SqlType::Time | SqlType::Timestamp | SqlType::TimestampTz => {
                Some("chrono")
            }
            SqlType::Decimal => Some("decimal"),
            _ => None,
        }
    }

    /// `self == other`, usable in constants.
    pub(crate) const fn same(self, other: Self) -> bool {
        match (self, other) {
            (SqlType::Custom(ty), SqlType::Custom(other)) => ty.same(other),
            _ => self.tag() == other.tag(),
        }
    }

    /// A number for the variant, whatever it holds: a part of a statement
    /// cache's key. Not public API.
    #[doc(hidden)]
    pub const fn tag(self) -> u8 {
        match self {
            SqlType::Bool => 0,
            SqlType::I16 => 1,
            SqlType::I32 => 2,
            SqlType::I64 => 3,
            SqlType::F32 => 4,
            SqlType::F64 => 5,
            SqlType::Text => 6,
            SqlType::Bytes => 7,
            SqlType::Uuid => 8,
            SqlType::Date => 9,
            SqlType::Time => 10,
            SqlType::Timestamp => 11,
            SqlType::TimestampTz => 12,
            SqlType::Json => 13,
            SqlType::Decimal => 14,
            SqlType::Custom(_) => 15,
        }
    }
}
