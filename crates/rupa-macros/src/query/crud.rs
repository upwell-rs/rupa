//! CRUD flags: `#[query(get)]`, `#[query(insert)]` and friends.

use std::collections::BTreeSet;

use super::Crud;
use super::Ctx;
use super::Fields;
use super::QueryAttr;
use super::Shape;
use super::Signature;
use super::check_all_used;
use super::shape_of;
use super::single_generic;
use super::value_type;
use super::{UpsertAction, UpsertTarget};
use crate::model::column_path;
use proc_macro2::TokenStream;
use quote::{quote, quote_spanned};
use syn::spanned::Spanned;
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

/// Whether `ty` is a path whose last segment is `name` with no arguments, so
/// `Upserted` and `rupa::Upserted` both match.
fn ends_with(ty: &Type, name: &str) -> bool {
    let Type::Path(p) = ty else {
        return false;
    };

    p.qself.is_none()
        && p.path
            .segments
            .last()
            .is_some_and(|s| s.ident == name && s.arguments.is_none())
}

/// Whether `ty` holds several values: `&[V]`, `Vec<V>`, `&Vec<V>`.
pub(crate) fn is_many(ty: &Type) -> bool {
    let inner = deref_type(ty).unwrap_or(ty);
    matches!(inner, Type::Slice(_)) || single_generic(inner, "Vec").is_some()
}

/// The type of one of the values `ty` holds: `V` of `&[V]`, `Vec<V>` or
/// `&Vec<V>`; `ty` itself, without its reference, for one value.
pub(crate) fn element_type(ty: &Type) -> &Type {
    match deref_type(ty).unwrap_or(ty) {
        Type::Slice(slice) => &slice.elem,
        other => single_generic(other, "Vec").unwrap_or(other),
    }
}

/// Why a count can't be the result of `insert, returning`.
pub(crate) const RETURNED_ROWS: &str =
    "`insert, returning` returns the stored row(s): `T` or `Vec<T>`";

/// The one parameter of a CRUD method that takes its value or its id.
pub(crate) fn value_param<'a>(
    attr: &QueryAttr,
    sig: &'a Signature,
) -> syn::Result<&'a (Ident, Type)> {
    let (crud, span) = attr.crud.expect("checked by caller");

    if let [param] = sig.params.as_slice() {
        return Ok(param);
    }

    let what = match crud {
        Crud::Get => "the id",
        Crud::Insert => "the value(s) to insert",
        Crud::Update => "the value describing the update",
        Crud::Delete if attr.entity.is_some() => "the id",
        Crud::Delete => "the value to delete (or name `entity` and take the id)",
        Crud::Upsert => "the value(s) to insert or update",
    };

    Err(syn::Error::new(
        span,
        format!("this method takes exactly one parameter: {what}"),
    ))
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
            slots: sig.slots,
            used: BTreeSet::new(),
            output: None,
            paths: false,
            params_refused: None,
        };
        let c = ctx.cond(filter)?;
        check_all_used(&ctx.used, sig)?;
        return Ok(
            quote_spanned!(sig.result_span=> #ms::delete::<#entity>().filter(#c).build::<#result>()),
        );
    }

    let (param, param_ty) = value_param(attr, sig)?;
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
            match sig.slots {
                true => quote_spanned!(span=> #ms::get_slots::<#entity>()),
                false => quote_spanned!(span=> #ms::get::<#entity>(#value)),
            }
        }
        Crud::Insert => {
            let rows = insert_rows(ms, sig, param_ty, &value, &quote_spanned!(span=> _), span);
            if attr.returning {
                if matches!(shape, Shape::U64 | Shape::Bool) {
                    return Err(syn::Error::new(sig.result_span, RETURNED_ROWS));
                }

                quote_spanned!(sig.result_span=> #rows.returning::<#result>())
            } else {
                if !matches!(shape, Shape::U64 | Shape::Bool) {
                    return Err(syn::Error::new(
                        sig.result_span,
                        "an `insert` returns `u64` or `bool`; add `returning` to get the stored row(s)",
                    ));
                }

                let entity = attr.entity_or_inferred(span);
                let rows = insert_rows(ms, sig, param_ty, &value, &entity, span);

                quote_spanned!(sig.result_span=> #rows.build::<#result>())
            }
        }
        Crud::Update => {
            if attr.returning {
                return Err(syn::Error::new(
                    span,
                    "`update, returning` reads a model back with more statements, which takes a \
                     `#[repository]` method; a `#[query]` function builds one",
                ));
            }

            if is_many(param_ty) {
                return Err(syn::Error::new_spanned(
                    param_ty,
                    "an `update` of several values runs a statement for each, which takes a \
                     `#[repository]` method; a `#[query]` function builds one",
                ));
            }

            if !matches!(shape, Shape::U64 | Shape::Bool) {
                return Err(syn::Error::new(
                    sig.result_span,
                    "an `update` returns `u64` (rows updated) or `bool` (any updated)",
                ));
            }

            let values = match sig.slots {
                true => {
                    let shape = value_type(param_ty);

                    quote_spanned!(span=> value_slots::<#shape>())
                }
                false => quote_spanned!(span=> values(#value)),
            };

            quote_spanned!(span=> #ms::update::<_>().#values.build::<#result>())
        }
        Crud::Delete => {
            if !matches!(shape, Shape::U64 | Shape::Bool) {
                return Err(syn::Error::new(
                    sig.result_span,
                    "a `delete` returns `u64` (rows deleted) or `bool` (any deleted)",
                ));
            }

            match (&attr.entity, sig.slots) {
                (Some(entity), true) => {
                    quote_spanned!(span=> #ms::delete::<#entity>().by_id_slots().build::<#result>())
                }
                (Some(entity), false) => {
                    quote_spanned!(span=> #ms::delete::<#entity>().by_id(#value).build::<#result>())
                }
                (None, true) => {
                    let entity = value_type(param_ty);

                    quote_spanned!(span=> #ms::delete::<#entity>().by_id_slots().build::<#result>())
                }
                (None, false) => {
                    quote_spanned!(span=> #ms::delete::<_>().one(#value).build::<#result>())
                }
            }
        }
    })
}

/// The rows of an insert into `entity` (`_` to infer it) of the parameter
/// `value` of type `ty`: one value, every value of a slice or `Vec`, or,
/// built once, a row of slots.
fn insert_rows(
    ms: &TokenStream,
    sig: &Signature,
    ty: &Type,
    value: &TokenStream,
    entity: &TokenStream,
    span: proc_macro2::Span,
) -> TokenStream {
    if sig.slots {
        let shape = value_type(ty);

        return quote_spanned!(span=> #ms::insert::<#entity>().value_slots::<#shape>());
    }

    quote_spanned!(span=> #ms::insert::<#entity>().values(#value))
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
    let (many, upserted) = (is_many(param_ty), ends_with(result, "Upserted"));
    if upserted && attr.returning {
        return Err(syn::Error::new(
            sig.result_span,
            "`upsert, returning` returns the stored row(s), not `Upserted`; drop `returning` to get the outcome",
        ));
    }

    if upserted && many {
        return Err(syn::Error::new(
            sig.result_span,
            "`Upserted` reports one row; return `u64` or `bool` for several",
        ));
    }

    let (entity, inferred) = match &attr.entity {
        Some(entity) => (entity, false),
        None => (element_type(param_ty), true),
    };
    let entity_tokens = quote!(#entity);
    let columns = |fields: &[Ident]| {
        let handles = fields.iter().map(|f| column_path(&entity_tokens, f));

        quote!((#(#handles,)*))
    };
    let check = inferred.then(|| quote_spanned!(entity.span()=> #ms::upsert_entity::<#entity>();));
    let rows = insert_rows(ms, sig, param_ty, value, &entity_tokens, crud_span);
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
    let upsert = quote!(({ #check #rows #conflict #action }));

    if attr.returning {
        if matches!(shape_of(result), Shape::U64 | Shape::Bool) {
            return Err(syn::Error::new(
                sig.result_span,
                "`upsert, returning` returns the stored row(s): `Option<T>` or `Vec<T>`",
            ));
        }

        return Ok(quote_spanned!(sig.result_span=> #upsert.returning::<#result>()));
    }

    if upserted {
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
