//! `#[query(insert)]` methods, and `#[query(update)]` ones that write a
//! model with nested rows. Whether a value has nested rows is up to its
//! type, so these methods call functions of `rupa-core` that choose by it:
//! a shape runs its one statement, a model a write of all its rows or none.

use proc_macro2::{Span, TokenStream};
use quote::{ToTokens, quote, quote_spanned};
use syn::spanned::Spanned;
use syn::{Ident, Type};

use super::Method;
use crate::query::{
    Crud, Shape, Signature, deref_type, is_many, respan, shape_of, single_generic, value_param,
    value_ref, value_type,
};

/// What a method writes, and what it returns of it.
pub(super) struct Written<'a> {
    write: Write,
    /// The entity, `_` to infer it from the value.
    entity: TokenStream,
    /// The parameter that holds what to write.
    param: &'a Ident,
    ty: &'a Type,
    result: &'a Type,
    /// The span of `insert` or `update`.
    span: Span,
}

/// How a [`Written`] method writes.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Write {
    /// One value, returning what the kind says.
    Insert(Kind),
    /// Several values, returning what the kind says.
    InsertAll(Kind),
    /// The row of one model.
    Update,
}

/// What an insert returns: the marker types of `rupa_core::repo`.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Affected,
    Returned,
    OneId,
    ManyIds,
}

impl Kind {
    /// The marker type.
    fn marker(self, ms: &TokenStream, span: Span) -> TokenStream {
        match self {
            Self::Affected => quote_spanned!(span=> #ms::Affected),
            Self::Returned => quote_spanned!(span=> #ms::Returned),
            Self::OneId => quote_spanned!(span=> #ms::OneId<_>),
            Self::ManyIds => quote_spanned!(span=> #ms::ManyIds<_>),
        }
    }
}

impl<'a> Written<'a> {
    /// How `m`, whose signature is `sig`, writes; `None` for a method that
    /// runs a query whatever its parameter's type is.
    pub(super) fn of(m: &Method, sig: &'a Signature) -> syn::Result<Option<Self>> {
        let (crud, span) = match m.attr.crud {
            Some((crud @ (Crud::Insert | Crud::Update), span)) => (crud, span),
            _ => return Ok(None),
        };
        let counts = matches!(shape_of(&sig.result), Shape::U64 | Shape::Bool);

        if crud == Crud::Update && counts && !m.attr.returning {
            return Ok(None);
        }

        let (param, ty) = value_param(&m.attr, sig)?;
        let write = match (crud, is_many(ty)) {
            (Crud::Update, _) => update(m.attr.returning, sig, ty)?,
            (_, false) => Write::Insert(insert_kind(m.attr.returning, counts, sig, ty)?),
            (_, true) => Write::InsertAll(insert_kind(m.attr.returning, counts, sig, ty)?),
        };

        Ok(Some(Self {
            write,
            entity: match &m.attr.entity {
                Some(entity) => quote!(#entity),
                None => quote_spanned!(span=> _),
            },
            param,
            ty,
            result: &sig.result,
            span,
        }))
    }

    /// The span of the value's type, without its reference.
    fn value_span(&self) -> Span {
        deref_type(self.ty).unwrap_or(self.ty).span()
    }

    /// The insert, if its statement is built once for a shape; `None` for a
    /// method that never does: one returning an id, or writing several values.
    pub(super) fn once(&self, ms: &TokenStream) -> Option<Once> {
        let Write::Insert(kind @ (Kind::Affected | Kind::Returned)) = self.write else {
            return None;
        };
        let (entity, result) = (&self.entity, self.result);
        let (value, shape) = (value_ref(self.param, self.ty), value_type(self.ty));
        let kind = kind.marker(ms, self.span);
        let span = self.value_span();
        let ms = respan(ms, span);

        Some(Once {
            query: quote_spanned! {span=>
                #ms::insert_query::<#entity, #shape, #kind, #result>()
            },
            call: quote_spanned!(span=> #ms::insert_once::<#entity, _, #kind, _>),
            value,
        })
    }

    /// The statement that makes `__query`, what a call runs, of its value.
    pub(super) fn begin(&self, ms: &TokenStream) -> TokenStream {
        let entity = &self.entity;
        let value = value_ref(self.param, self.ty);
        let insert = quote_spanned!(self.span=> #ms::insert::<#entity>());
        let span = self.value_span();
        let at = respan(ms, span);
        let method = match self.write {
            Write::Insert(kind) => {
                let kind = kind.marker(ms, self.span);

                quote_spanned!(span=> #at::insert_one::<#entity, _, #kind>(#insert, #value))
            }
            Write::InsertAll(kind) => {
                let kind = kind.marker(ms, self.span);

                quote_spanned!(span=> #at::insert_every::<#entity, _, _, #kind>(#insert, #value))
            }
            Write::Update => {
                let update = quote_spanned!(self.span=> #ms::update::<_>());

                quote_spanned!(span=> #at::update_one::<_, _>(#update, #value))
            }
        };

        begin(method, self.result, ms)
    }
}

/// The statements that make `__query` of `method`, which writes and returns a
/// `result`. A value that can't be written is an error at its type, where
/// `method` is spanned, and a result it can't give is one at `result`.
pub(super) fn begin(method: TokenStream, result: &Type, ms: &TokenStream) -> TokenStream {
    let ms = respan(ms, result.span());
    let begun = quote_spanned!(result.span()=> let __query = #ms::begin::<#result, _>(__query););

    quote! {
        let __query = #method;
        #begun
    }
}

/// An insert whose statement is built once if its value is a shape.
pub(super) struct Once {
    /// The `InsertQuery` that holds the statement.
    pub(super) query: TokenStream,
    /// The function that makes a call, of `value` and that query.
    pub(super) call: TokenStream,
    /// The value to insert, as a reference.
    pub(super) value: TokenStream,
}

/// What an insert of a `ty` returns, or why it can't be the declared result.
fn insert_kind(returning: bool, counts: bool, sig: &Signature, ty: &Type) -> syn::Result<Kind> {
    let several = single_generic(&sig.result, "Vec");
    let refuse = |message: &str| Err(syn::Error::new_spanned(&sig.result, message));

    match (returning, counts, is_many(ty)) {
        (true, true, _) => refuse("`insert, returning` returns the stored row(s): `T` or `Vec<T>`"),
        (true, false, _) => Ok(Kind::Returned),
        (false, true, _) => Ok(Kind::Affected),
        (false, false, false) if several.is_none() && !holds_rows(&sig.result, ty) => {
            Ok(Kind::OneId)
        }
        (false, false, false) => refuse(
            "an `insert` returns `u64`, `bool` or the row's id; add `returning` to get the stored row(s)",
        ),
        (false, false, true) if several.is_some_and(|row| !holds_rows(row, ty)) => {
            Ok(Kind::ManyIds)
        }
        (false, false, true) => refuse(
            "an `insert` of several values returns `u64`, `bool` or, for models with nested rows, \
             a `Vec` of their ids; add `returning` to get the stored row(s)",
        ),
    }
}

/// Whether `result` is no id for sure: an `Option`, or the type `ty` holds.
fn holds_rows(result: &Type, ty: &Type) -> bool {
    let inner = deref_type(ty).unwrap_or(ty);
    let row = match inner {
        Type::Slice(slice) => &*slice.elem,
        other => single_generic(other, "Vec").unwrap_or(other),
    };

    single_generic(result, "Option").is_some()
        || result.to_token_stream().to_string() == row.to_token_stream().to_string()
}

/// The update of a model with nested rows, or why the declared result or the
/// parameter's type `ty` can't be right.
fn update(returning: bool, sig: &Signature, ty: &Type) -> syn::Result<Write> {
    let nothing = matches!(&sig.result, Type::Tuple(tuple) if tuple.elems.is_empty());
    let counts = matches!(shape_of(&sig.result), Shape::U64 | Shape::Bool);
    let refuse = |message: &str| Err(syn::Error::new_spanned(&sig.result, message));

    if is_many(ty) {
        return Err(syn::Error::new_spanned(ty, "an `update` takes one value"));
    }

    match returning {
        true if nothing || counts => {
            refuse("`update, returning` returns the stored model, read back with its nested rows")
        }
        false if !nothing => refuse(
            "an `update` returns `u64` (rows updated) or `bool` (any updated), or `()` for a model \
             with nested rows; add `returning` to get that model back",
        ),
        _ => Ok(Write::Update),
    }
}
