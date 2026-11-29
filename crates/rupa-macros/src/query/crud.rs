//! CRUD flags: `#[query(get)]`, `#[query(insert)]` and friends.

use std::collections::BTreeSet;

use super::Crud;
use super::Ctx;
use super::Fields;
use super::QueryAttr;
use super::Shape;
use super::Signature;
use super::check_all_used;
use super::is_ident;
use super::shape_of;
use super::single_generic;
use super::{UpsertAction, UpsertTarget};
use crate::model::const_ident;
use proc_macro2::TokenStream;
use quote::{quote, quote_spanned};
use syn::{Ident, Type};

/// `Some(T)` if `ty` is `&T`.
pub(crate) fn deref_type(ty: &Type) -> Option<&Type> {
    match ty {
        Type::Reference(r) => Some(&r.elem),
        _ => None,
    }
}

/// A single value parameter of a CRUD method, as a reference expression.
pub(crate) fn value_ref(ident: &Ident, ty: &Type) -> TokenStream {
    if deref_type(ty).is_some() {
        quote!(#ident)
    } else {
        quote!(&#ident)
    }
}

/// Whether `ty` holds several values: `&[V]`, `Vec<V>`, `&Vec<V>`.
pub(crate) fn is_many(ty: &Type) -> bool {
    let inner = deref_type(ty).unwrap_or(ty);
    matches!(inner, Type::Slice(_)) || single_generic(inner, "Vec").is_some()
}

pub(crate) fn crud_body(
    ms: &TokenStream,
    attr: &QueryAttr,
    sig: &Signature,
) -> syn::Result<TokenStream> {
    let (crud, span) = attr.crud.expect("checked by caller");
    let result = &sig.result;
    let shape = shape_of(result);

    if let (Crud::Delete, Some(filter)) = (crud, &attr.filter) {
        let entity = attr.entity.as_ref().expect("validated");
        if !matches!(shape, Shape::U64 | Shape::Bool) {
            return Err(syn::Error::new(
                sig.result_span,
                "a `delete` returns `u64` (rows deleted) or `bool` (any deleted)",
            ));
        }

        let mut ctx = Ctx {
            ms,
            fields: Fields::Entity(entity),
            params: Some(&sig.params),
            used: BTreeSet::new(),
        };
        let c = ctx.cond(filter)?;
        check_all_used(&ctx.used, sig)?;
        return Ok(
            quote_spanned!(sig.result_span=> #ms::delete::<#entity>().filter(#c).build::<#result>()),
        );
    }

    let [(param, param_ty)] = sig.params.as_slice() else {
        let what = match crud {
            Crud::Get => "the id",
            Crud::Insert => "the value(s) to insert",
            Crud::Update => "the value describing the update",
            Crud::Delete if attr.entity.is_some() => "the id",
            Crud::Delete => "the value to delete (or name `entity` and take the id)",
            Crud::Upsert => "the value(s) to insert or update",
        };
        return Err(syn::Error::new(
            span,
            format!("this method takes exactly one parameter: {what}"),
        ));
    };
    let value = value_ref(param, param_ty);

    Ok(match crud {
        Crud::Upsert => upsert(ms, attr, sig, param_ty, &value)?,
        Crud::Get => {
            let Some(entity) = single_generic(result, "Option") else {
                return Err(syn::Error::new(
                    sig.result_span,
                    "a `get` returns `Option<T>`",
                ));
            };
            quote_spanned!(span=> #ms::get::<#entity>(#value))
        }
        Crud::Insert => {
            let rows = if is_many(param_ty) {
                quote_spanned!(span=> #ms::insert::<_>().values(#value))
            } else {
                quote_spanned!(span=> #ms::insert::<_>().value(#value))
            };
            if attr.returning {
                if matches!(shape, Shape::U64 | Shape::Bool) {
                    return Err(syn::Error::new(
                        sig.result_span,
                        "`insert, returning` returns the stored row(s): `T` or `Vec<T>`",
                    ));
                }

                quote_spanned!(sig.result_span=> #rows.returning::<#result>())
            } else {
                if !matches!(shape, Shape::U64 | Shape::Bool) {
                    return Err(syn::Error::new(
                        sig.result_span,
                        "an `insert` returns `u64` or `bool`; add `returning` to get the stored row(s)",
                    ));
                }

                let entity = attr
                    .entity
                    .as_ref()
                    .map(|e| quote!(#e))
                    .unwrap_or(quote!(_));
                let rows = if is_many(param_ty) {
                    quote_spanned!(span=> #ms::insert::<#entity>().values(#value))
                } else {
                    quote_spanned!(span=> #ms::insert::<#entity>().value(#value))
                };
                quote_spanned!(sig.result_span=> #rows.build::<#result>())
            }
        }
        Crud::Update => {
            if !matches!(shape, Shape::U64 | Shape::Bool) {
                return Err(syn::Error::new(
                    sig.result_span,
                    "an `update` returns `u64` (rows updated) or `bool` (any updated)",
                ));
            }

            quote_spanned!(span=> #ms::update::<_>().one(#value).build::<#result>())
        }
        Crud::Delete => {
            if !matches!(shape, Shape::U64 | Shape::Bool) {
                return Err(syn::Error::new(
                    sig.result_span,
                    "a `delete` returns `u64` (rows deleted) or `bool` (any deleted)",
                ));
            }

            match &attr.entity {
                Some(entity) => {
                    quote_spanned!(span=> #ms::delete::<#entity>().by_id(#value).build::<#result>())
                }
                None => quote_spanned!(span=> #ms::delete::<_>().one(#value).build::<#result>()),
            }
        }
    })
}

/// `#[query(upsert, on = .., update = .. | do_nothing)]`: the entity is
/// `entity = T`, or the parameter's type when it is the entity itself.
fn upsert(
    ms: &TokenStream,
    attr: &QueryAttr,
    sig: &Signature,
    param_ty: &Type,
    value: &TokenStream,
) -> syn::Result<TokenStream> {
    let (crud_span, result) = (attr.crud.expect("checked by caller").1, &sig.result);
    let (target, target_span) = attr.upsert_target.as_ref().expect("validated");
    let (action, action_span) = attr.upsert_action.as_ref().expect("validated");
    let entity = match &attr.entity {
        Some(entity) => entity,
        None => {
            let inner = deref_type(param_ty).unwrap_or(param_ty);
            match inner {
                Type::Slice(s) => &*s.elem,
                other => single_generic(other, "Vec").unwrap_or(other),
            }
        }
    };
    let columns = |fields: &[Ident]| {
        let handles = fields.iter().map(|f| {
            let handle = const_ident(f);
            quote_spanned!(f.span()=> <#entity>::#handle)
        });

        quote!((#(#handles,)*))
    };
    let rows = if is_many(param_ty) {
        quote_spanned!(crud_span=> #ms::insert::<#entity>().values(#value))
    } else {
        quote_spanned!(crud_span=> #ms::insert::<#entity>().value(#value))
    };
    let conflict = match target {
        UpsertTarget::Fields(fields) => {
            let columns = columns(fields);
            quote_spanned!(*target_span=> .on_conflict(#columns))
        }
        UpsertTarget::Constraint(name) => quote_spanned!(*target_span=> .on_constraint(#name)),
    };
    let action = match action {
        UpsertAction::Update(fields) => {
            let columns = columns(fields);
            quote_spanned!(*action_span=> .do_update(#columns))
        }
        UpsertAction::Nothing => quote_spanned!(*action_span=> .do_nothing()),
    };
    let upsert = quote!(#rows #conflict #action);

    if attr.returning {
        if matches!(shape_of(result), Shape::U64 | Shape::Bool) {
            return Err(syn::Error::new(
                sig.result_span,
                "`upsert, returning` returns the stored row(s): `Option<T>` or `Vec<T>`",
            ));
        }

        return Ok(quote_spanned!(sig.result_span=> #upsert.returning::<#result>()));
    }

    if is_ident(result, "Upserted") {
        return Ok(quote_spanned!(sig.result_span=> #upsert.outcome()));
    }

    if !matches!(shape_of(result), Shape::U64 | Shape::Bool) {
        return Err(syn::Error::new(
            sig.result_span,
            "an `upsert` returns `u64`, `bool` or `Upserted`; add `returning` to get the stored row(s)",
        ));
    }

    Ok(quote_spanned!(sig.result_span=> #upsert.build::<#result>()))
}
