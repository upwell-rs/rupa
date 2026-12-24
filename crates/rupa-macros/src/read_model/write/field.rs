//! The fields of a model that hold a column of its base.

use quote::ToTokens;
use syn::{Ident, LitInt};

use crate::read_model::parse::{FieldKind, ModelField, ReadModel};

/// A field of the model that holds a column of its base.
pub(super) struct BaseField<'m> {
    pub(super) field: &'m ModelField,
    /// The entity field it reads and writes.
    pub(super) column: &'m Ident,
}

impl BaseField<'_> {
    /// The entity field's name, without a raw-identifier prefix.
    pub(super) fn name(&self) -> String {
        self.column.to_string().trim_start_matches("r#").to_owned()
    }
}

impl ReadModel {
    /// The column of the base that `kind` reads. `#[from(Base::column)]`
    /// names one too, with the base spelled as in `entity = Base`; another
    /// spelling is left to [`foreign_check`](Self::foreign_check).
    pub(super) fn base_column<'k>(&self, kind: &'k FieldKind) -> Option<&'k Ident> {
        match kind {
            FieldKind::Base { column } => Some(column),
            FieldKind::From {
                table,
                column,
                source,
            } => (may_be_base(source.as_ref())
                && table.to_token_stream().to_string() == self.base.to_token_stream().to_string())
            .then_some(column),
            FieldKind::Join { .. } | FieldKind::Aggregate { .. } | FieldKind::Loaded(_) => None,
        }
    }
}

/// Whether a `#[from(Table::column)]` with this `source = N` can read the
/// base, source `0`. Without one the table is a source only once.
pub(super) fn may_be_base(source: Option<&LitInt>) -> bool {
    source.is_none_or(|n| n.base10_parse::<u16>().is_ok_and(|n| n == 0))
}
