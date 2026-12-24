//! `#[derive(Model)]` output for `insert` and `update`: the model as a write
//! shape of its base, and the checks of what the options need.
//!
//! A shape is only emitted for a model it writes whole. One inserted under a
//! parent (`insert(parent = ..)`) is no `Insertable`: a value inserted on its
//! own would lack the parent's columns. A model with nested written fields is
//! to get neither shape for the same reason.

mod flat;

use proc_macro2::{Span, TokenStream};
use quote::{ToTokens, quote, quote_spanned};
use syn::spanned::Spanned;
use syn::{Ident, LitInt};

use super::parse::{FieldKind, ModelField, ReadModel, WriteOption};

/// A field of the model that holds a column of its base.
struct BaseField<'m> {
    field: &'m ModelField,
    /// The entity field it reads and writes.
    column: &'m Ident,
}

impl BaseField<'_> {
    /// The entity field's name, without a raw-identifier prefix.
    fn name(&self) -> String {
        self.column.to_string().trim_start_matches("r#").to_owned()
    }
}

impl ReadModel {
    /// What the write options and `#[id]` add to the model's code: nothing
    /// for a model without either.
    pub(super) fn expand_writes(&self) -> syn::Result<TokenStream> {
        let fields: Vec<_> = self
            .fields
            .iter()
            .filter_map(|field| {
                let column = self.base_column(&field.kind)?;

                Some(BaseField { field, column })
            })
            .collect();
        let mut code = self.id_check(&fields);

        if self.writes.iter().next().is_some() {
            code.extend(self.foreign_check());
        }

        for (option, span) in self.writes.iter() {
            self.writes_rows(option, span)?;
            written_once(&fields)?;

            code.extend(match option {
                WriteOption::Insert { parent } => {
                    let check = self.required_check(&fields, parent, span);
                    let shape = parent.is_empty().then(|| self.insertable(&fields));

                    quote!(#check #shape)
                }
                WriteOption::Update if fields.iter().all(|f| f.field.id.is_none()) => {
                    return Err(syn::Error::new(
                        span,
                        "`update` writes the row the model's key names: mark each key field with \
                         `#[id]`",
                    ));
                }
                WriteOption::Update => self.updatable(&fields, span),
            });
        }

        Ok(code)
    }

    /// The column of the base that `kind` reads. `#[from(Base::column)]`
    /// names one too, with the base spelled as in `entity = Base`; another
    /// spelling is left to [`foreign_check`](Self::foreign_check).
    fn base_column<'k>(&self, kind: &'k FieldKind) -> Option<&'k Ident> {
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

    /// The const checks, each reported at the table's path, that the
    /// `#[from(Table::column)]` fields a write leaves out belong to joined
    /// tables. Only the compiler can tell that an alias or a longer path is
    /// the base, whose columns are all written.
    fn foreign_check(&self) -> TokenStream {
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
    fn writes_rows(&self, option: &WriteOption, span: Span) -> syn::Result<()> {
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
    fn id_check(&self, fields: &[BaseField<'_>]) -> TokenStream {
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
    fn required_check(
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

/// Whether a `#[from(Table::column)]` with this `source = N` can read the
/// base, source `0`. Without one the table is a source only once.
fn may_be_base(source: Option<&LitInt>) -> bool {
    source.is_none_or(|n| n.base10_parse::<u16>().is_ok_and(|n| n == 0))
}

/// Refuses two fields of one column: a statement names a column once, and
/// the fields may hold different values.
fn written_once(fields: &[BaseField<'_>]) -> syn::Result<()> {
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
