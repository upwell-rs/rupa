//! An entity as its own write shape.

use proc_macro2::{Span, TokenStream};
use quote::{quote, quote_spanned};
use syn::Ident;

use super::write::{column_name, own_value, write_key};
use crate::model::Field;

/// `#[entity(insert)]`: the entity inserts itself, whole rows; generated
/// columns are left to the database.
pub(super) fn own_insertable(
    ms: &TokenStream,
    ident: &Ident,
    span: Span,
    fields: &[Field],
) -> TokenStream {
    let me = quote!(#ident);
    let written: Vec<_> = fields.iter().filter(|f| !f.generated).collect();
    let count = written.len();
    let names = written.iter().map(|f| column_name(&me, f));
    let values = written.iter().map(|f| {
        let fi = &f.ident;

        own_value(&me, f, quote!(&self.#fi))
    });

    quote_spanned! {span=>
        impl #ms::Insertable<#ident> for #ident {
            const INSERT_COLUMNS: &'static [&'static str] = &[#(#names),*];

            fn insert_values(&self) -> impl ::core::iter::Iterator<Item = #ms::ValueRef<'_>> {
                let values: [#ms::ValueRef<'_>; #count] = [#(#values),*];

                values.into_iter()
            }
        }
    }
}

/// `#[entity(update)]`: the entity writes itself back by id, every column
/// but the id and generated ones.
pub(super) fn own_updatable(
    ms: &TokenStream,
    ident: &Ident,
    span: Span,
    fields: &[Field],
) -> TokenStream {
    let me = quote!(#ident);
    let written: Vec<_> = fields.iter().filter(|f| !f.id && !f.generated).collect();
    let count = written.len();
    let names = written.iter().map(|f| column_name(&me, f));
    let values = written.iter().map(|f| {
        let fi = &f.ident;
        let value = own_value(&me, f, quote!(&self.#fi));

        quote!(#ms::Option::Some(#value))
    });
    let key = write_key(ms, &me, fields);

    quote_spanned! {span=>
        impl #ms::Updatable<#ident> for #ident {
            const SET_COLUMNS: &'static [&'static str] = &[#(#names),*];

            type Key = #ms::Keyed<<#ident as #ms::Entity>::Id>;

            #key

            fn update_values(
                &self,
            ) -> impl ::core::iter::Iterator<Item = #ms::Option<#ms::ValueRef<'_>>> {
                let values: [#ms::Option<#ms::ValueRef<'_>>; #count] = [#(#values),*];

                values.into_iter()
            }
        }
    }
}
