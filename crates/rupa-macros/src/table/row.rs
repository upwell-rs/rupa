//! The `as Row` form of `table!`: a row struct with the entity derives
//! expanded in place, and the marker name as an alias of it.
//!
//! The derives are expanded here rather than emitted as `#[derive(..)]`, so
//! the form needs no path to the derive macros: `#[rupa(crate = rupa::core)]`
//! works although `rupa-core` does not export them.

use proc_macro2::TokenStream;
use quote::quote;
use syn::{Attribute, DeriveInput, Ident, LitStr, Visibility};

use crate::{capability, entity, model};

/// The parts of the `as Row` form: a row struct carrying the derives, and the
/// marker name as an alias of it, so there is one type and one set of handles.
pub(super) struct RowForm<'a> {
    pub(super) rupa_attr: Option<TokenStream>,
    pub(super) docs: &'a [Attribute],
    pub(super) derives: &'a [Attribute],
    pub(super) vis: &'a Visibility,
    pub(super) marker: &'a Ident,
    pub(super) row: &'a Ident,
    pub(super) schema: Option<&'a LitStr>,
    pub(super) name: &'a LitStr,
    pub(super) fields: &'a [model::Field],
    pub(super) raw: Vec<Vec<Attribute>>,
}

/// The derives every row type carries: the entity, with every entity
/// capability, and itself as a whole-row insert and update shape.
const DERIVES: [fn(DeriveInput) -> syn::Result<TokenStream>; 3] = [
    entity::derive,
    capability::insertable,
    capability::updatable,
];

impl RowForm<'_> {
    pub(super) fn expand(self) -> syn::Result<TokenStream> {
        let Self {
            rupa_attr,
            docs,
            derives,
            vis,
            marker,
            row,
            schema,
            name,
            fields,
            raw,
        } = self;
        let entity_attr = match schema {
            Some(schema) => quote!(
                #[entity(table = #name, schema = #schema, get, insert, update_columns, delete)]
            ),
            None => quote!(#[entity(table = #name, get, insert, update_columns, delete)]),
        };
        let members: Vec<TokenStream> = fields
            .iter()
            .zip(&raw)
            .map(|(f, attrs)| {
                let (ident, ty) = (&f.ident, &f.ty);

                quote!(#(#attrs)* #vis #ident: #ty)
            })
            .collect();
        let input: DeriveInput = syn::parse2(quote! {
            #entity_attr
            #rupa_attr
            #vis struct #row {
                #(#members,)*
            }
        })?;
        let expanded = DERIVES
            .iter()
            .map(|derive| derive(input.clone()))
            .collect::<syn::Result<Vec<_>>>()?;
        let plain = fields.iter().zip(&raw).map(|(f, attrs)| {
            let (ident, ty) = (&f.ident, &f.ty);
            let docs = attrs.iter().filter(|a| a.path().is_ident("doc"));

            quote!(#(#docs)* #vis #ident: #ty)
        });

        Ok(quote! {
            #(#docs)*
            #(#derives)*
            #vis struct #row {
                #(#plain,)*
            }

            #(#expanded)*

            #[doc = "The table, as the row type declared beside it."]
            #vis type #marker = #row;
        })
    }
}
