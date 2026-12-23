//! The oids of the built-in types: what a value is written and read as. A
//! type of one's own has an oid of the database's choosing, which is none of
//! these.

/// A built-in type of PostgreSQL, by its oid.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u32)]
pub(super) enum Oid {
    Bool = 16,
    Bytea = 17,
    Name = 19,
    Int8 = 20,
    Int2 = 21,
    Int4 = 23,
    Text = 25,
    Json = 114,
    Float4 = 700,
    Float8 = 701,
    BoolArray = 1000,
    ByteaArray = 1001,
    Int2Array = 1005,
    Int4Array = 1007,
    TextArray = 1009,
    VarcharArray = 1015,
    Int8Array = 1016,
    Float4Array = 1021,
    Float8Array = 1022,
    Bpchar = 1042,
    Varchar = 1043,
    Date = 1082,
    Time = 1083,
    Timestamp = 1114,
    TimestampArray = 1115,
    DateArray = 1182,
    TimeArray = 1183,
    Timestamptz = 1184,
    TimestamptzArray = 1185,
    NumericArray = 1231,
    Bit = 1560,
    Varbit = 1562,
    Numeric = 1700,
    Uuid = 2950,
    UuidArray = 2951,
    Jsonb = 3802,
    JsonbArray = 3807,
}

impl Oid {
    /// Every variant, for [`TryFrom`] to search.
    const ALL: [Oid; 37] = [
        Oid::Bool,
        Oid::Bytea,
        Oid::Name,
        Oid::Int8,
        Oid::Int2,
        Oid::Int4,
        Oid::Text,
        Oid::Json,
        Oid::Float4,
        Oid::Float8,
        Oid::BoolArray,
        Oid::ByteaArray,
        Oid::Int2Array,
        Oid::Int4Array,
        Oid::TextArray,
        Oid::VarcharArray,
        Oid::Int8Array,
        Oid::Float4Array,
        Oid::Float8Array,
        Oid::Bpchar,
        Oid::Varchar,
        Oid::Date,
        Oid::Time,
        Oid::Timestamp,
        Oid::TimestampArray,
        Oid::DateArray,
        Oid::TimeArray,
        Oid::Timestamptz,
        Oid::TimestamptzArray,
        Oid::NumericArray,
        Oid::Bit,
        Oid::Varbit,
        Oid::Numeric,
        Oid::Uuid,
        Oid::UuidArray,
        Oid::Jsonb,
        Oid::JsonbArray,
    ];

    /// The built-in type of `oid`, `None` for any other type.
    pub(super) fn of(oid: u32) -> Option<Self> {
        Self::try_from(oid).ok()
    }

    /// Whether text is written to this type as it is.
    pub(super) fn is_text(self) -> bool {
        matches!(self, Oid::Text | Oid::Varchar | Oid::Bpchar | Oid::Name)
    }
}

/// An oid that is not one of the built-in types'.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("no built-in type has the oid {0}")]
pub(super) struct UnknownOid(pub(super) u32);

impl TryFrom<u32> for Oid {
    type Error = UnknownOid;

    fn try_from(oid: u32) -> Result<Self, UnknownOid> {
        Oid::ALL
            .into_iter()
            .find(|known| *known as u32 == oid)
            .ok_or(UnknownOid(oid))
    }
}
