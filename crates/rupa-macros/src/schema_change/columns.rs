//! Columns and their types.

use proc_macro2::TokenStream;
use quote::{quote, quote_spanned};
use rupa_schema_syntax::{Column, ColumnDefault, ColumnType, Written};
use syn::spanned::Spanned as _;

use super::names::{Paths, unknown};

/// The `ColumnDef` of `column`, without its keys.
pub fn def(column: &Column, paths: &Paths) -> syn::Result<TokenStream> {
    let schema = &paths.schema;
    let name = &column.name;
    let of_type = match rust(&column.ty, paths) {
        Some(ty) => quote_spanned!(ty.span()=> #schema::ColumnDef::typed::<#ty>(#name)),
        None => {
            let ty = column_type(&column.ty, paths)?;
            let nullable = column.ty.nullable.then(|| quote!(.nullable()));

            quote!(#schema::ColumnDef::new(#name, #ty) #nullable)
        }
    };
    let identity = column
        .key
        .as_ref()
        .is_some_and(|key| key.generated)
        .then(|| quote!(.identity()));
    let default = column
        .default
        .as_ref()
        .map(|default| match default {
            ColumnDefault::Sql(sql) => Ok(quote!(.default(#schema::ColumnDefault::Sql(#sql)))),
            ColumnDefault::Now(now) => {
                Ok(quote_spanned!(now.span()=> .default(#schema::ColumnDefault::Now)))
            }
            ColumnDefault::Verbatim(sql) => {
                Ok(quote!(.default(#schema::ColumnDefault::Verbatim(#sql))))
            }
            _ => Err(unknown("column default")),
        })
        .transpose()?;
    let comment = column
        .comment
        .as_ref()
        .map(|comment| quote!(.comment(#comment)));

    Ok(quote!(#of_type #identity #default #comment))
}

/// The core `ColumnType` of `ty`.
pub fn column_type(ty: &ColumnType, paths: &Paths) -> syn::Result<TokenStream> {
    let Paths { root, schema, .. } = paths;

    if let Some(ty) = rust(ty, paths) {
        return Ok(quote_spanned! {ty.span()=>
            <#ty as #root::__macro_support::ScalarColumn>::COLUMN_TYPE
        });
    }

    let custom = quote!(#root::__macro_support::CustomType);
    let ty = match &ty.written {
        Written::Named(name) => {
            let name = paths.type_name(name);

            quote!(#custom::by_name(#name))
        }
        Written::Set(name) => {
            let name = paths.type_name(name);

            quote!(#custom::set(const { &#custom::by_name(#name) }))
        }
        _ => return Err(unknown("column type")),
    };

    Ok(quote!(#schema::ColumnType::Custom(const { &#ty })))
}

/// The Rust type of a column of `ty`, `Option` included, if it has one.
fn rust(ty: &ColumnType, paths: &Paths) -> Option<TokenStream> {
    let root = &paths.root;

    match &ty.written {
        Written::Rust { ty, .. } => Some(quote!(#ty)),
        Written::Json(document) => {
            let json = quote_spanned!(document.span()=> #root::Json<#document>);

            Some(match ty.nullable {
                true => quote_spanned!(document.span()=> ::core::option::Option<#json>),
                false => json,
            })
        }
        _ => None,
    }
}
