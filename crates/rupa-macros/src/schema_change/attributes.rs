//! What a migration says of the generated code, as a constant.

use proc_macro2::TokenStream;
use quote::{ToTokens as _, quote};
use rupa_schema_syntax::{EntityAttributes, Target, text};

use super::names::{Paths, unknown};

/// The `&[EntityAttributes]` of `attributes`.
pub fn list(attributes: &[EntityAttributes], paths: &Paths) -> syn::Result<TokenStream> {
    let list = attributes
        .iter()
        .map(|given| one(given, paths))
        .collect::<syn::Result<Vec<_>>>()?;

    Ok(quote!(&[#(#list),*]))
}

fn one(given: &EntityAttributes, paths: &Paths) -> syn::Result<TokenStream> {
    let migrate = &paths.migrate;
    let after = given.after;
    let target = match &given.target {
        Target::Table(table) => {
            let table = paths.table(table);

            quote!(Table(#table))
        }
        Target::Column { table, column, .. } => {
            let table = paths.table(table);

            quote!(Column { table: #table, column: #column })
        }
        Target::Type(ty) => {
            let ty = paths.ty(ty);

            quote!(Type(#ty))
        }
        Target::Member { ty, member, .. } => {
            let ty = paths.ty(ty);

            quote!(Member { ty: #ty, member: #member })
        }
        _ => return Err(unknown("place for an attribute")),
    };
    let docs = given.docs.as_ref().map(|docs| quote!(.docs(#docs)));
    let texts: Vec<String> = given
        .attributes
        .iter()
        .map(|attribute| text(attribute.to_token_stream()))
        .collect();
    let copied = (!texts.is_empty()).then(|| quote!(.attributes(&[#(#texts),*])));

    Ok(quote! {
        #migrate::EntityAttributes::new(#after, #migrate::AttributeTarget::#target) #docs #copied
    })
}
