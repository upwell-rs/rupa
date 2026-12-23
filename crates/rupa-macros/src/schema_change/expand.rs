//! The migration's type and its `PlannedMigration`.

use proc_macro2::TokenStream;
use quote::quote;
use rupa_schema_syntax::{Body, SchemaChange};

use super::names::Paths;
use super::{attributes, checks, created, steps};

/// The migration `input` holds.
pub fn expand(input: TokenStream) -> syn::Result<TokenStream> {
    let change: SchemaChange = syn::parse2(input)?;
    let paths = Paths::new(change.krate.as_ref());
    let SchemaChange {
        docs, vis, ident, ..
    } = &change;
    let migrate = &paths.migrate;
    let attributes = attributes::list(&change.up.attributes, &paths)?;
    let up = plan(&change.up, &paths)?;
    let down = change
        .down
        .as_ref()
        .map(|down| plan(down, &paths))
        .transpose()?
        .map(|down| {
            quote! {
                fn down(&self) -> ::core::option::Option<#migrate::Plan> {
                    ::core::option::Option::Some({ #down })
                }
            }
        });

    Ok(quote! {
        #(#docs)*
        #[derive(
            ::core::fmt::Debug, ::core::clone::Clone, ::core::marker::Copy
        )]
        #vis struct #ident;

        impl #ident {
            /// What the migration says of the generated entities, fields and
            /// types, for `MigrationInfo::entity_attributes`.
            pub const ENTITY_ATTRIBUTES: &'static [#migrate::EntityAttributes] = #attributes;
        }

        impl #migrate::PlannedMigration for #ident {
            fn plan(&self) -> #migrate::Plan {
                #up
            }

            #down
        }
    })
}

/// The plan of `body`, after the types it creates and the checks of the types
/// it names, which are all of its own scope.
fn plan(body: &Body, paths: &Paths) -> syn::Result<TokenStream> {
    let migrate = &paths.migrate;
    let types = created::items(body, paths);
    let checks = checks::all(body, paths)?;
    let steps = body
        .steps
        .iter()
        .map(|step| steps::call(step, paths))
        .collect::<syn::Result<Vec<_>>>()?;

    Ok(quote! {
        #(#types)*
        #(#checks)*

        #migrate::Plan::new() #(#steps)*
    })
}
