//! Enum labels as values of the PostgreSQL type an enum names.
//!
//! PostgreSQL has no implicit cast from text to an enum, and sqlx declares
//! each parameter's type. So a label, and a `NULL`, carries the name of its
//! type, which sqlx looks up once per connection.

use rupa_core::custom::{CustomType, TypeName};
use sqlx::Arguments as _;
use sqlx::encode::IsNull;
use sqlx::postgres::{PgArgumentBuffer, PgArguments, PgTypeInfo, PgTypeKind, PgValueRef};
use sqlx::{Decode, Encode, Postgres, Type};

use crate::backend::BoxDynError;

/// A label of the type `name`, or a `NULL` of it.
struct Named {
    name: TypeName,
    label: Option<&'static str>,
}

impl Type<Postgres> for Named {
    fn type_info() -> PgTypeInfo {
        <str as Type<Postgres>>::type_info()
    }
}

impl Encode<'_, Postgres> for Named {
    fn encode_by_ref(&self, out: &mut PgArgumentBuffer) -> Result<IsNull, BoxDynError> {
        match self.label {
            Some(label) => <&str as Encode<Postgres>>::encode_by_ref(&label, out),
            None => Ok(IsNull::Yes),
        }
    }

    fn produces(&self) -> Option<PgTypeInfo> {
        Some(PgTypeInfo::with_name(self.name.quoted()))
    }
}

/// Binds `label`, or `NULL`, as the type `ty` names, or as text when it names
/// none.
pub(super) fn bind(
    args: &mut PgArguments,
    ty: &CustomType,
    label: Option<&'static str>,
) -> Result<(), BoxDynError> {
    match ty.name {
        Some(name) => args.add(Named { name, label }),
        None => args.add(label),
    }
}

/// A label read from a column of an enum type, or of text, borrowed from the
/// row.
pub(super) struct Label<'r> {
    pub(super) text: &'r str,
}

impl Type<Postgres> for Label<'_> {
    fn type_info() -> PgTypeInfo {
        <str as Type<Postgres>>::type_info()
    }

    fn compatible(ty: &PgTypeInfo) -> bool {
        matches!(ty.kind(), PgTypeKind::Enum(_)) || <str as Type<Postgres>>::compatible(ty)
    }
}

impl<'r> Decode<'r, Postgres> for Label<'r> {
    fn decode(value: PgValueRef<'r>) -> Result<Self, BoxDynError> {
        value.as_str().map(|text| Self { text })
    }
}
