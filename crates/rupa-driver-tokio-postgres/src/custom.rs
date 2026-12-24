//! Enum labels on the wire, and the type a domain is over.

use std::error::Error as StdError;

use bytes::BytesMut;
use postgres_types::{FromSql, IsNull, Kind, ToSql, Type};
use rupa_core::custom::EnumLabel;

/// The type a value of `ty` is written as: the one a domain is over, through
/// domains over domains, or `ty` itself. The server describes a parameter
/// that goes to a domain's column as the domain.
pub(crate) fn base_type(mut ty: &Type) -> &Type {
    while let Kind::Domain(base) = ty.kind() {
        ty = base;
    }

    ty
}

/// Writes `label` as a value of an enum type, or as text.
pub(crate) fn write_label(
    label: EnumLabel,
    ty: &Type,
    out: &mut BytesMut,
) -> Result<IsNull, Box<dyn StdError + Sync + Send>> {
    let label = label.as_str();

    if !matches!(ty.kind(), Kind::Enum(_)) {
        return label.to_sql_checked(ty, out);
    }

    out.extend_from_slice(label.as_bytes());

    Ok(IsNull::No)
}

/// A label read from a column of an enum type, or of text, borrowed from the
/// row.
pub(crate) struct LabelText<'a>(pub(crate) &'a str);

impl<'a> FromSql<'a> for LabelText<'a> {
    fn from_sql(ty: &Type, raw: &'a [u8]) -> Result<Self, Box<dyn StdError + Sync + Send>> {
        if matches!(ty.kind(), Kind::Enum(_)) {
            return Ok(Self(std::str::from_utf8(raw)?));
        }

        <&str>::from_sql(ty, raw).map(Self)
    }

    fn accepts(ty: &Type) -> bool {
        matches!(ty.kind(), Kind::Enum(_)) || <&str as FromSql>::accepts(ty)
    }
}
