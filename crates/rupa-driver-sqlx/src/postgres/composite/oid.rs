//! The built-in types a field's value is written and read as.

pub(super) const BOOL: u32 = 16;
pub(super) const BYTEA: u32 = 17;
pub(super) const NAME: u32 = 19;
pub(super) const INT8: u32 = 20;
pub(super) const INT2: u32 = 21;
pub(super) const INT4: u32 = 23;
pub(super) const TEXT: u32 = 25;
pub(super) const JSON: u32 = 114;
pub(super) const FLOAT4: u32 = 700;
pub(super) const FLOAT8: u32 = 701;
pub(super) const BPCHAR: u32 = 1042;
pub(super) const VARCHAR: u32 = 1043;
#[cfg(feature = "chrono")]
pub(super) const DATE: u32 = 1082;
#[cfg(feature = "chrono")]
pub(super) const TIME: u32 = 1083;
#[cfg(feature = "chrono")]
pub(super) const TIMESTAMP: u32 = 1114;
#[cfg(feature = "chrono")]
pub(super) const TIMESTAMPTZ: u32 = 1184;
pub(super) const BIT: u32 = 1560;
pub(super) const VARBIT: u32 = 1562;
#[cfg(feature = "decimal")]
pub(super) const NUMERIC: u32 = 1700;
#[cfg(feature = "uuid")]
pub(super) const UUID: u32 = 2950;
pub(super) const JSONB: u32 = 3802;

/// Whether `base` is a type text is written to as it is.
pub(super) fn is_text(base: u32) -> bool {
    matches!(base, TEXT | VARCHAR | BPCHAR | NAME)
}
