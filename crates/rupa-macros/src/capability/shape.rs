//! The `Insertable` and `Updatable` derives, on companion structs.

use proc_macro2::TokenStream;
use quote::quote;
use syn::DeriveInput;

use super::from_entity::{from_entity, shape_entity};
use super::write::{bounded, checked_value, column_name, field_check, write_key};
use crate::model::{self, option_inner};

/// An insert shape for the entity named by `#[insertable(entity = E)]`.
pub fn insertable(input: DeriveInput) -> syn::Result<TokenStream> {
    let (entity, from) = shape_entity(&input, "Insertable", "insertable", "insert")?;
    let ms = model::support_path(&input)?;
    let fields = model::fields(&input, "Insertable")?;
    let ident = &input.ident;
    let generics = bounded(&ms, &input.generics, &entity, &fields, false);
    let (impl_generics, _, where_clause) = generics.split_for_impl();
    let ty_generics = input.generics.split_for_impl().1;

    model::reject_column_attrs(&fields, "Insertable")?;
    if let Some(f) = fields.iter().find(|f| f.id) {
        return Err(syn::Error::new(
            f.ident.span(),
            "`#[id]` has no meaning on an Insertable struct; include the id field like any other, or leave it out if generated",
        ));
    }

    let target = quote!(#entity);
    let count = fields.len();
    let columns = fields.iter().map(|f| column_name(&target, f));
    let values = fields.iter().map(|f| {
        let fi = &f.ident;
        checked_value(&ms, &target, f, &f.ty, quote!(&self.#fi))
    });
    let names = fields.iter().map(|f| &f.name);
    let from = match &from {
        Some(from) => Some(from_entity(
            &ms, &input, &generics, &entity, from, &fields, false,
        )?),
        None => None,
    };

    Ok(quote! {
        #from

        impl #impl_generics #ms::Insertable<#entity> for #ident #ty_generics #where_clause {
            const INSERT_COLUMNS: &'static [&'static str] = &[#(#columns),*];

            fn insert_values(&self) -> impl ::core::iter::Iterator<Item = #ms::ValueRef<'_>> {
                let values: [#ms::ValueRef<'_>; #count] = [#(#values),*];

                values.into_iter()
            }
        }

        const _: () = match #ms::missing_insert_field(<#entity>::__RUPA_INSERT_REQUIRED, &[#(#names),*]) {
            ::core::option::Option::Some(message) => ::core::panic!("{}", message),
            ::core::option::Option::None => {}
        };
    })
}

/// A patch for the entity named by `#[updatable(entity = E)]`.
pub fn updatable(input: DeriveInput) -> syn::Result<TokenStream> {
    let (entity, from) = shape_entity(&input, "Updatable", "updatable", "update")?;
    let ms = model::support_path(&input)?;
    let fields = model::fields(&input, "Updatable")?;
    let ident = &input.ident;
    let generics = bounded(&ms, &input.generics, &entity, &fields, true);
    let (impl_generics, _, where_clause) = generics.split_for_impl();
    let ty_generics = input.generics.split_for_impl().1;

    model::reject_column_attrs(&fields, "Updatable")?;
    let target = quote!(#entity);
    let mut checks = Vec::new();
    let mut columns = Vec::new();
    let mut values = Vec::new();
    let mut ids = Vec::new();
    for f in &fields {
        let fi = &f.ident;
        if f.id {
            checks.push(field_check(&ms, &entity, f, &f.ty));
            ids.push(f);
            continue;
        }

        let Some(inner) = option_inner(&f.ty) else {
            return Err(syn::Error::new(
                f.span(),
                "patch fields must be `Option<_>`: `None` leaves the column unchanged, `Some(v)` sets it \
                 (for a nullable column use `Option<Option<_>>`)",
            ));
        };
        let value = checked_value(&ms, &target, f, inner, quote!(value));
        columns.push(column_name(&target, f));
        values.push(quote! {
            match &self.#fi {
                #ms::Option::Some(value) => #ms::Option::Some(#value),
                #ms::Option::None => #ms::Option::None,
            }
        });
    }

    let count = values.len();
    let (key_ty, key, id_assert) = if ids.is_empty() {
        (quote!(#ms::NoKey), quote!(), quote!())
    } else {
        let names: Vec<_> = ids.iter().map(|f| &f.name).collect();
        let message = match names.as_slice() {
            [name] => format!(
                "the `#[id]` field `{name}` of `{ident}` must have the same name as the id field of the entity"
            ),
            _ => format!(
                "the `#[id]` fields of `{ident}` must be the id fields of the entity, all of them, in the entity's order"
            ),
        };
        (
            quote!(#ms::Keyed<<#entity as #ms::Entity>::Id>),
            write_key(&ms, &target, &fields),
            quote!(if !#ms::is_id_fields(<#entity as #ms::Relation>::COLUMNS, &[#(#names),*]) { ::core::panic!(#message) }),
        )
    };

    let from = match &from {
        Some(from) => Some(from_entity(
            &ms, &input, &generics, &entity, from, &fields, true,
        )?),
        None => None,
    };

    Ok(quote! {
        #from

        impl #impl_generics #ms::Updatable<#entity> for #ident #ty_generics #where_clause {
            const SET_COLUMNS: &'static [&'static str] = &[#(#columns),*];

            type Key = #key_ty;

            #key

            fn update_values(
                &self,
            ) -> impl ::core::iter::Iterator<Item = #ms::Option<#ms::ValueRef<'_>>> {
                let values: [#ms::Option<#ms::ValueRef<'_>>; #count] = [#(#values),*];

                values.into_iter()
            }
        }

        const _: () = {
            #[allow(dead_code)]
            fn __rupa_check_fields #impl_generics () #where_clause {
                #(#checks)*
            }
            #id_assert
        };
    })
}
