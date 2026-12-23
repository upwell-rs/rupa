//! The Rust types a migration creates, which live in its plan only: the ones
//! an application uses are generated from the schema.

use proc_macro2::TokenStream;
use quote::quote;
use rupa_schema_syntax::{Body, CreateType, Created, Known, Step, Written};
use syn::Ident;

use super::checks;
use super::names::Paths;

/// The enums and structs `body` creates.
pub fn items(body: &Body, paths: &Paths) -> Vec<TokenStream> {
    body.steps
        .iter()
        .filter_map(|step| match step {
            Step::CreateType(ty) => Some(item(ty, body, paths)),
            _ => None,
        })
        .collect()
}

fn item(ty: &CreateType, body: &Body, paths: &Paths) -> TokenStream {
    let root = &paths.root;
    let item = &ty.item;
    let derives = match &ty.created {
        Created::Enum(_) if is_set(&item.ident, body) => quote! {
            #root::EnumValue, ::enumset::EnumSetType, ::core::fmt::Debug, ::core::hash::Hash
        },
        Created::Enum(_) => quote! {
            #root::EnumValue, ::core::fmt::Debug, ::core::clone::Clone, ::core::marker::Copy,
            ::core::cmp::PartialEq, ::core::cmp::Eq, ::core::hash::Hash
        },
        _ => quote! {
            #root::Composite, ::core::fmt::Debug, ::core::clone::Clone, ::core::cmp::PartialEq
        },
    };

    quote! {
        #[derive(#derives)]
        #[rupa(crate = #root)]
        #[allow(dead_code)]
        #item
    }
}

/// Whether a column of `body` is a set of the enum `ident`.
fn is_set(ident: &Ident, body: &Body) -> bool {
    body.steps.iter().flat_map(checks::types).any(|ty| {
        matches!(
            &ty.written,
            Written::Rust { known: Known::EnumSet(of), .. } if of == ident
        )
    })
}
