//! The code of each write option the model gives.

use proc_macro2::TokenStream;
use quote::quote;

use crate::read_model::parse::{ReadModel, WriteOption};

use super::checks::written_once;
use super::field::BaseField;
use super::flat::InsertAs;

impl ReadModel {
    /// What the write options and `#[id]` add to the model's code: nothing
    /// for a model without either.
    pub(in crate::read_model) fn expand_writes(&self) -> syn::Result<TokenStream> {
        let fields: Vec<_> = self
            .fields
            .iter()
            .filter_map(|field| {
                let column = self.base_column(&field.kind)?;

                Some(BaseField { field, column })
            })
            .collect();
        let mut code = self.id_check(&fields);

        self.options_run()?;

        if self.keyed_model(&fields) {
            code.extend(self.graph_keyed(&fields));
        }

        if self.writes.iter().next().is_some() {
            code.extend(self.foreign_check());
        }

        for (option, span) in self.writes.iter() {
            self.writes_rows(option, span)?;
            written_once(&fields)?;

            code.extend(match option {
                WriteOption::Insert { parent } => {
                    let checks = self.insert_checks(&fields, parent, span);
                    let inserted = match parent.is_empty() {
                        true => InsertAs::Own,
                        false => InsertAs::Nested,
                    };
                    let impls = self.inserts(&fields, inserted, &checks.inline, span);
                    let items = checks.items;

                    quote!(#items #impls)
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
}

#[cfg(test)]
mod tests;
