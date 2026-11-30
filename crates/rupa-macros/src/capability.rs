//! Capability derives. Each emits exactly one trait impl (plus, on companion
//! structs, compile-time checks against the entity's fields).
//!
//! On an entity (`#[derive(Entity, Insertable)] struct User`), the impl is
//! `Insertable<User> for User`. On a companion struct
//! (`#[insertable(entity = User)] struct NewUser`) it is
//! `Insertable<User> for NewUser`, and every field is checked to exist on
//! `User` with the same type.

use proc_macro2::TokenStream;
use quote::{quote, quote_spanned};
use syn::{DeriveInput, Path};

use crate::model::{self, Field, column_path, option_inner};

/// A field's `(column name, encoded value)` pair, for entity `entity`.
fn assignment(entity: &TokenStream, f: &Field, value: TokenStream) -> TokenStream {
    let c = column_path(entity, &f.ident);
    quote!({ let column = #c; (column.name(), column.encode(#value)) })
}

/// Like [`assignment`], for a companion struct: the value is checked to have
/// the entity field's type (with a targeted diagnostic) before encoding.
fn checked_assignment(
    ms: &TokenStream,
    entity: &TokenStream,
    f: &Field,
    ty: &syn::Type,
    value: TokenStream,
) -> TokenStream {
    let c = column_path(entity, &f.ident);
    // `T` is given explicitly so a mismatch fails the `FieldIs` bound
    // (our diagnostic) instead of being inferred from the column's type.
    let checked = quote_spanned!(f.span()=> #ms::as_field::<#ty, _>(&#c, #value));
    quote!({ let column = #c; (column.name(), column.encode(#checked)) })
}

/// Compile-time check that `f` (of type `ty`) is a field of `entity` with that type.
fn field_check(ms: &TokenStream, entity: &Path, f: &Field, ty: &syn::Type) -> TokenStream {
    let c = column_path(&quote!(#entity), &f.ident);
    quote_spanned!(f.span()=> #ms::assert_field_type::<#ty, _>(&#c);)
}

pub fn gettable(input: DeriveInput) -> syn::Result<TokenStream> {
    model::reject_generics(&input, "Gettable")?;
    let ms = model::support_path(&input)?;
    if let Some(p) = model::companion_entity(&input, "gettable")? {
        return Err(syn::Error::new_spanned(
            p,
            "Gettable projections (`entity = ..`) are not supported yet",
        ));
    }

    let ident = &input.ident;
    Ok(quote!(impl #ms::Gettable<#ident> for #ident {}))
}

pub fn deletable(input: DeriveInput) -> syn::Result<TokenStream> {
    model::reject_generics(&input, "Deletable")?;
    let ms = model::support_path(&input)?;
    if let Some(p) = model::companion_entity(&input, "deletable")? {
        return Err(syn::Error::new_spanned(
            p,
            "Deletable on companion structs (`entity = ..`) is not supported yet",
        ));
    }

    let ident = &input.ident;
    Ok(quote! {
        impl #ms::Deletable<#ident> for #ident {
            fn delete_key(&self) -> #ms::Vec<#ms::Value> {
                #ms::key_of(self)
            }
        }
    })
}

/// The entity inserts itself; generated columns are left to the database.
pub fn insertable(input: DeriveInput) -> syn::Result<TokenStream> {
    model::reject_generics(&input, "Insertable")?;
    let ms = model::support_path(&input)?;
    let fields = model::fields(&input, "Insertable")?;
    let ident = &input.ident;

    let Some(entity) = model::companion_entity(&input, "insertable")? else {
        let me = quote!(#ident);
        let pairs = fields.iter().filter(|f| !f.generated).map(|f| {
            let fi = &f.ident;
            assignment(&me, f, quote!(&self.#fi))
        });
        return Ok(quote! {
            impl #ms::Insertable<#ident> for #ident {
                fn insert_values(&self) -> #ms::Vec<(&'static str, #ms::Value)> {
                    ::std::vec![#(#pairs),*]
                }
            }
        });
    };

    model::reject_column_attrs(&fields, "Insertable")?;
    if let Some(f) = fields.iter().find(|f| f.id) {
        return Err(syn::Error::new(
            f.ident.span(),
            "`#[id]` has no meaning on an Insertable struct; include the id field like any other, or leave it out if generated",
        ));
    }

    let target = quote!(#entity);
    let pairs = fields.iter().map(|f| {
        let fi = &f.ident;
        checked_assignment(&ms, &target, f, &f.ty, quote!(&self.#fi))
    });
    let names = fields.iter().map(|f| &f.name);

    Ok(quote! {
        impl #ms::Insertable<#entity> for #ident {
            fn insert_values(&self) -> #ms::Vec<(&'static str, #ms::Value)> {
                ::std::vec![#(#pairs),*]
            }
        }

        const _: () = match #ms::missing_insert_field(<#entity>::__RUPA_INSERT_REQUIRED, &[#(#names),*]) {
            ::core::option::Option::Some(message) => ::core::panic!("{}", message),
            ::core::option::Option::None => {}
        };
    })
}

/// `Keyed(id)` of a value with the `#[id]` fields among `fields`: the field
/// for a single one, a tuple in field order for several. An update value owns
/// its key, so each part is cloned.
fn key_clone(ms: &TokenStream, fields: &[Field]) -> TokenStream {
    let parts: Vec<_> = fields
        .iter()
        .filter(|f| f.id)
        .map(|f| {
            let fi = &f.ident;
            quote!(#ms::Clone::clone(&self.#fi))
        })
        .collect();

    match parts.as_slice() {
        [part] => quote!(#ms::Keyed(#part)),
        parts => quote!(#ms::Keyed((#(#parts,)*))),
    }
}

/// Full update by id: every column except the id and generated ones.
pub fn updatable(input: DeriveInput) -> syn::Result<TokenStream> {
    model::reject_generics(&input, "Updatable")?;
    let ms = model::support_path(&input)?;
    let fields = model::fields(&input, "Updatable")?;
    let ident = &input.ident;

    let Some(entity) = model::companion_entity(&input, "updatable")? else {
        if !fields.iter().any(|f| f.id) {
            return Err(syn::Error::new_spanned(
                ident,
                "Updatable on an entity needs its `#[id]` field",
            ));
        }

        let key = key_clone(&ms, &fields);
        let me = quote!(#ident);
        let pairs = fields.iter().filter(|f| !f.id && !f.generated).map(|f| {
            let fi = &f.ident;
            assignment(&me, f, quote!(&self.#fi))
        });
        return Ok(quote! {
            impl #ms::Updatable<#ident> for #ident {
                type Key = #ms::Keyed<<#ident as #ms::Entity>::Id>;

                fn key(&self) -> Self::Key {
                    #key
                }

                fn update_values(&self) -> #ms::Vec<(&'static str, #ms::Value)> {
                    ::std::vec![#(#pairs),*]
                }
            }
        });
    };

    model::reject_column_attrs(&fields, "Updatable")?;
    let target = quote!(#entity);
    let mut checks = Vec::new();
    let mut pushes = Vec::new();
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
        let pair = checked_assignment(&ms, &target, f, inner, quote!(value));
        pushes.push(quote! {
            if let #ms::Option::Some(value) = &self.#fi {
                values.push(#pair);
            }
        });
    }

    let (key_ty, key_fn, id_assert) = if ids.is_empty() {
        (quote!(#ms::NoKey), quote!(#ms::NoKey), quote!())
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
            key_clone(&ms, &fields),
            quote!(if !#ms::is_id_fields(<#entity as #ms::Relation>::COLUMNS, &[#(#names),*]) { ::core::panic!(#message) }),
        )
    };

    Ok(quote! {
        impl #ms::Updatable<#entity> for #ident {
            type Key = #key_ty;

            fn key(&self) -> Self::Key {
                #key_fn
            }

            fn update_values(&self) -> #ms::Vec<(&'static str, #ms::Value)> {
                let mut values = #ms::Vec::new();
                #(#pushes)*
                values
            }
        }

        const _: () = {
            #[allow(dead_code)]
            fn __rupa_check_fields() {
                #(#checks)*
            }
            #id_assert
        };
    })
}
