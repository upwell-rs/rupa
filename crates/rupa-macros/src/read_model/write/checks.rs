//! The checks of what the write options and `#[id]` need of the model.

use proc_macro2::{Span, TokenStream};
use quote::quote_spanned;
use syn::Ident;
use syn::spanned::Spanned;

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
        let (ms, base) = (&self.ms, &self.base);
        let ids: Vec<_> = fields.iter().filter(|f| f.field.id.is_some()).collect();
        let Some(span) = ids.first().and_then(|f| f.field.id) else {
            return TokenStream::new();
        };
        let names = ids.iter().map(|f| f.name());
        let message = format!(
            "the `#[id]` fields of `{}` must be the id fields of the entity, all of them, in the \
             entity's order",
            self.ident
        );

        quote_spanned! {span=>
            const _: () = ::core::assert!(
                #ms::is_id_fields(<#base as #ms::Relation>::COLUMNS, &[#(#names),*]),
                #message
            );
        }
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
        let (ms, base) = (&self.ms, &self.base);
        let held = fields.iter().map(BaseField::name);
        let supplied = parent
            .iter()
            .map(|column| column.to_string().trim_start_matches("r#").to_owned());
        let provided = held.chain(supplied);
        let handles = parent.iter().map(|column| {
            quote_spanned! {column.span()=>
                const _: () = {
                    let _ = <#base as #ms::Handles>::FIELDS.#column;
                };
            }
        });

        quote_spanned! {span=>
            #(#handles)*

            const _: () = match #ms::missing_insert_field(<#base>::__RUPA_INSERT_REQUIRED, &[#(#provided),*]) {
                ::core::option::Option::Some(message) => ::core::panic!("{}", message),
                ::core::option::Option::None => {}
            };
        }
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
