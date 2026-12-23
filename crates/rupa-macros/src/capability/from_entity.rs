//! A companion shape's entity, and its `From` conversion from it.

use proc_macro2::{Span, TokenStream};
use quote::{quote, quote_spanned};
use syn::spanned::Spanned;
use syn::{DeriveInput, Generics, Ident, Path};

use crate::column;
use crate::model::{self, Field, option_inner};

/// The companion entity of the write-shape derive `derive`, from
/// `#[<attr>(entity = E)]`. Without one the derive is on an entity, whose
/// own shape is its `#[entity(..)]` flag `flag` instead.
pub(super) fn shape_entity(
    input: &DeriveInput,
    derive: &str,
    attr: &str,
    flag: &str,
) -> syn::Result<(Path, Option<Ident>)> {
    let companion = model::companion(input, attr)?;

    if let Some(entity) = companion.entity {
        return Ok((entity, companion.from));
    }

    let message = match input.attrs.iter().any(|a| a.path().is_ident("entity")) {
        true => format!(
            "an entity is its own {flag} shape through the `{flag}` flag, not `#[derive({derive})]`: \
             write `#[entity(.., {flag})]` and drop `{derive}` from the derive"
        ),
        false => format!(
            "`#[derive({derive})]` needs the entity it writes: add `#[{attr}(entity = MyEntity)]`"
        ),
    };

    Err(syn::Error::new_spanned(&input.ident, message))
}

/// `From<&'a E> for Shape<'a>`, each field lent from the entity's
/// (`Lend`), for a shape with a lifetime; `From<E> for Shape`, each field
/// moved (`Take`), for one without. A patch's fields are each `Some`.
pub(super) fn from_entity(
    ms: &TokenStream,
    input: &DeriveInput,
    generics: &Generics,
    entity: &Path,
    from: &Ident,
    fields: &[Field],
    patch: bool,
) -> syn::Result<TokenStream> {
    let ident = &input.ident;
    let lifetimes: Vec<_> = input.generics.lifetimes().collect();
    let source = Ident::new("__rupa_entity", Span::mixed_site());
    let lifetime = match lifetimes.as_slice() {
        [] => None,
        [lifetime] => Some(&lifetime.lifetime),
        _ => {
            return Err(syn::Error::new_spanned(
                from,
                "`from` converts `&'a Entity` into a shape with one lifetime, or an owned entity \
                 into a shape with none; this shape has several",
            ));
        }
    };
    let from_ty = match lifetime {
        Some(lifetime) => quote!(&#lifetime #entity),
        None => quote!(#entity),
    };
    let params = model::type_params(&input.generics);
    let mut generics = generics.clone();
    let target = quote!(#entity);

    for f in fields {
        let ty = option_inner(&f.ty).filter(|_| patch && !f.id);
        let ty = ty.unwrap_or(&f.ty);

        if !model::mentions_param(ty, &params) {
            continue;
        }

        let projection = column::field_column(ms, &target, &f.ident);
        let bound = match lifetime {
            Some(lifetime) => quote!(#ty: #ms::Lend<#lifetime, #projection::Value>),
            None => quote!(#projection::Value: ::core::convert::Into<#ty>),
        };
        let bound = column::bound_at(ty.span(), bound);

        generics.make_where_clause().predicates.push(bound);
    }

    let (impl_generics, _, where_clause) = generics.split_for_impl();
    let ty_generics = input.generics.split_for_impl().1;
    let values = fields.iter().map(|f| {
        let (fi, ty) = (&f.ident, option_inner(&f.ty).filter(|_| patch && !f.id));
        let ty = ty.unwrap_or(&f.ty);
        let value = match lifetime {
            Some(_) => quote_spanned!(ty.span()=> <#ty as #ms::Lend<_>>::lend(&#source.#fi)),
            None if model::mentions_param(ty, &params) => {
                quote_spanned!(ty.span()=> ::core::convert::Into::<#ty>::into(#source.#fi))
            }
            None => quote_spanned!(ty.span()=> <#ty as #ms::Take<_>>::take(#source.#fi)),
        };

        match patch && !f.id {
            true => quote!(#fi: #ms::Option::Some(#value)),
            false => quote!(#fi: #value),
        }
    });

    Ok(quote! {
        #[automatically_derived]
        impl #impl_generics ::core::convert::From<#from_ty> for #ident #ty_generics #where_clause {
            fn from(#source: #from_ty) -> Self {
                Self { #(#values),* }
            }
        }
    })
}
