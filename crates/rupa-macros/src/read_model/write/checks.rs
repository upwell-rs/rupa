//! The checks of what the write options and `#[id]` need of the model.

use proc_macro2::{Span, TokenStream};
use quote::{quote, quote_spanned};
use syn::Ident;
use syn::spanned::Spanned;

use crate::capability::{id_check, ids_message, required_check};
use crate::model::{field_name, mentions_param};
use crate::read_model::parse::{FieldKind, ReadModel, WriteOption};

use super::field::{BaseField, may_be_base};

impl ReadModel {
    /// The const checks, each reported at the table's path, that the
    /// `#[from(Table::column)]` fields a write leaves out belong to joined
    /// tables. Only the compiler can tell that an alias or a longer path is
    /// the base, whose columns are all written.
    pub(super) fn foreign_check(&self) -> TokenStream {
        self.fields
            .iter()
            .filter(|field| self.base_column(&field.kind).is_none())
            .filter_map(|field| match &field.kind {
                FieldKind::From {
                    table,
                    column,
                    source,
                } if may_be_base(source.as_ref()) => Some((field, table, column, source)),
                _ => None,
            })
            .map(|(field, table, column, source)| {
                let found = self.source_of(table, source.as_ref(), &self.admits(field));
                let message = format!(
                    "`{column}` is a column of the model's own table, named through another path \
                     than `entity`'s: write `#[from({column})]`, so that it is written too"
                );

                quote_spanned! {table.span()=>
                    const _: () = ::core::assert!(#found != 0, #message);
                }
            })
            .collect()
    }

    /// Refuses `option` on a model whose rows are groups of the base's.
    pub(super) fn writes_rows(&self, option: &WriteOption, span: Span) -> syn::Result<()> {
        let grouped = self.fields.iter().find_map(|field| match field.kind {
            FieldKind::Aggregate { .. } => Some((field, "an aggregate")),
            _ if field.group => Some((field, "a `#[group_by]` key")),
            _ => None,
        });

        match grouped {
            None => Ok(()),
            Some((field, what)) => Err(syn::Error::new(
                span,
                format!(
                    "`{}` writes rows of the table, but `{}` is {what}: the model's rows are \
                     groups, which no table row stands for",
                    option.keyword(),
                    field.ident,
                ),
            )),
        }
    }

    /// The const check that the `#[id]` fields are the base's key, reported
    /// at the first of them.
    pub(super) fn id_check(&self, fields: &[BaseField<'_>]) -> TokenStream {
        let mut ids = fields.iter().filter(|f| f.field.id.is_some()).peekable();
        let Some(span) = ids.peek().and_then(|f| f.field.id) else {
            return TokenStream::new();
        };
        let names = ids.map(BaseField::name);
        let check = id_check(&self.ms, &self.base, names, &ids_message(&self.ident), span);

        quote!(const _: () = { #check };)
    }

    /// The const checks, each reported at the field's type, that the `#[id]`
    /// fields can be inserted: only a generated key may be an `Option`. An
    /// insert shape needs none, since its values and bounds say the same; the
    /// types a generic model gets are known to an impl only.
    pub(super) fn insert_keys_check(&self, fields: &[BaseField<'_>]) -> TokenStream {
        let (ms, base) = (&self.ms, &self.base);

        fields
            .iter()
            .filter(|f| f.field.id.is_some() && !mentions_param(&f.field.ty, &self.params))
            .map(|f| {
                let ty = &f.field.ty;
                let handle = self.handle(&quote!(#base), f.column);
                let generated = self.generated(f);

                quote_spanned! {ty.span()=>
                    const _: () = #ms::assert_insert_key::<#ty, { #generated }, _>(&#handle);
                }
            })
            .collect()
    }

    /// The const check, reported at the `insert` option, that `fields` and
    /// the columns `parent` supplies are all an insert needs; and that the
    /// base has those columns, reported at each.
    pub(super) fn required_check(
        &self,
        fields: &[BaseField<'_>],
        parent: &[Ident],
        span: Span,
    ) -> TokenStream {
        let base = &self.base;
        let supplied = parent.iter().map(field_name);
        let provided = fields.iter().map(BaseField::name).chain(supplied);
        let required = required_check(&self.ms, base, provided, span);
        let handles = parent.iter().map(|column| {
            let handle = self.handle(&quote!(#base), column);

            quote_spanned!(column.span()=> const _: () = { let _ = #handle; };)
        });

        quote!(#(#handles)* #required)
    }
}

/// Refuses two fields of one column: a statement names a column once, and
/// the fields may hold different values.
pub(super) fn written_once(fields: &[BaseField<'_>]) -> syn::Result<()> {
    for (n, f) in fields.iter().enumerate() {
        if let Some(earlier) = fields[..n].iter().find(|e| e.name() == f.name()) {
            return Err(syn::Error::new(
                f.column.span(),
                format!(
                    "`{}` and `{}` both hold the column `{}`, so a write has two values for it; \
                     keep one",
                    earlier.field.ident,
                    f.field.ident,
                    f.name(),
                ),
            ));
        }
    }

    Ok(())
}

#[cfg(test)]
mod tests;
