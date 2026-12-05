//! Statements built once: whether a `#[query]`'s statement depends only on
//! where its parameters go, never on their values, and the placeholders
//! that stand for the parameters when it does.

use proc_macro2::{Group, Literal, TokenStream, TokenTree};
use quote::{ToTokens, quote_spanned};
use syn::{Ident, Type};

use super::{Count, Crud, JoinOn, QueryAttr, Signature, deref_type, is_many, single_generic};
use crate::dsl::Expr;

/// `Placeholder::<A>::new(slot)` for parameter `p` of type `ty`.
pub(crate) fn placeholder(ms: &TokenStream, p: &Ident, ty: &Type, slot: usize) -> TokenStream {
    let argument = placeholder_type(ty).expect("checked by `built_once`");
    let slot = Literal::u16_unsuffixed(u16::try_from(slot).expect("checked by `built_once`"));

    quote_spanned!(p.span()=> #ms::Placeholder::<#argument>::new(#slot))
}

/// `ty` with every lifetime inferred (`'_`): the argument type a placeholder
/// names inside the statement's build function, where the method's
/// lifetimes are out of scope. `None` for a type it can't name there:
/// `impl Trait`, `Self`, or one inferred (`_`).
pub(crate) fn placeholder_type(ty: &Type) -> Option<TokenStream> {
    let mut tokens = TokenStream::new();

    erase_lifetimes(ty.to_token_stream(), &mut tokens).map(|_| tokens)
}

/// Copies `input` into `output` with each lifetime but `'static` as `'_`,
/// and counts them; `None` if it names what a build function can't.
fn erase_lifetimes(input: TokenStream, output: &mut TokenStream) -> Option<usize> {
    let (mut lifetime, mut erased) = (false, 0);

    for tree in input {
        match tree {
            TokenTree::Group(group) => {
                let mut inner = TokenStream::new();

                erased += erase_lifetimes(group.stream(), &mut inner)?;

                let mut copy = Group::new(group.delimiter(), inner);

                copy.set_span(group.span());
                output.extend([TokenTree::Group(copy)]);
            }
            TokenTree::Punct(punct) if punct.as_char() == '\'' => {
                lifetime = true;
                output.extend([TokenTree::Punct(punct)]);
            }
            TokenTree::Ident(ident) if std::mem::take(&mut lifetime) && ident != "static" => {
                erased += 1;
                output.extend([TokenTree::Ident(Ident::new("_", ident.span()))]);
            }
            TokenTree::Ident(ident) if ident == "impl" || ident == "Self" || ident == "_" => {
                return None;
            }
            other => output.extend([other]),
        }
    }

    Some(erased)
}

/// The type of a CRUD method's value parameter `ty` (`&V` or `V`) as its
/// statement's build function names it: `V` with its lifetimes inferred.
pub(crate) fn value_type(ty: &Type) -> TokenStream {
    placeholder_type(deref_type(ty).unwrap_or(ty)).expect("checked by `built_once`")
}

/// Whether a CRUD method's statement is the same for every call: a lookup,
/// a delete by condition, or a write of one value. A write of several rows
/// is built per call, as their count shapes it.
fn crud_once(attr: &QueryAttr, sig: &Signature) -> bool {
    match attr.crud {
        None | Some((Crud::Get, _)) => true,
        Some((Crud::Delete, _)) if attr.filter.is_some() => true,
        Some(_) => sig.params.iter().all(|(_, ty)| !is_many(ty)),
    }
}

/// Whether `ty` can be the result of a `static`: no lifetime but
/// `'static`, nothing a module can't name.
fn static_result(ty: &Type) -> bool {
    erase_lifetimes(ty.to_token_stream(), &mut TokenStream::new()) == Some(0)
}

/// Whether the statement `attr` declares for `sig` is the same for every
/// call, so it can be built once with a slot per parameter: every `$param`
/// stands where a value goes. One that shapes the statement (a limit, an
/// offset, a page, a cursor, an `in` list, a filter, a DSL function's
/// argument, which may be a constant) is built per call, as are writes of
/// several rows, streams and results that run more than one statement.
pub(crate) fn built_once(attr: &QueryAttr, sig: &Signature, generics: &syn::Generics) -> bool {
    let counted = |count: &Option<Count>| matches!(count, Some(Count::Param(_)));
    let several = ["Paged", "CursorPage"]
        .iter()
        .any(|name| single_generic(&sig.result, name).is_some());
    let shaping_condition = [&attr.filter, &attr.having]
        .into_iter()
        .flatten()
        .chain(attr.joins.iter().filter_map(|join| match &join.on {
            JoinOn::Expr(on) => Some(on),
            JoinOn::Via(_) | JoinOn::Inferred => None,
        }))
        .any(|condition| shapes(condition, true));
    let shaping_order = attr
        .order_by
        .iter()
        .filter_map(|key| key.call.as_ref())
        .any(|call| shapes(call, false));

    crud_once(attr, sig)
        && sig.streamed.is_none()
        && attr.batches.is_none()
        && attr.page.is_none()
        && attr.after.is_none()
        && !counted(&attr.limit)
        && !counted(&attr.offset)
        && !several
        && !shaping_condition
        && !shaping_order
        && generics.type_params().next().is_none()
        && generics.const_params().next().is_none()
        && u16::try_from(sig.params.len()).is_ok()
        && sig
            .params
            .iter()
            .all(|(_, ty)| placeholder_type(ty).is_some())
        && static_result(&sig.result)
}

/// Whether a `$param` in `e` shapes the statement: a whole condition
/// (a filter) where `condition`, an `in` list, or a DSL function's argument.
fn shapes(e: &Expr, condition: bool) -> bool {
    match e {
        Expr::Param(_) => condition,
        Expr::Or(a, b) | Expr::And(a, b) => shapes(a, true) || shapes(b, true),
        Expr::Not(inner, _) => shapes(inner, true),
        Expr::Cmp(_, a, b, _) | Expr::Like(a, b, _) => shapes(a, false) || shapes(b, false),
        Expr::In(a, list, _) => matches!(**list, Expr::Param(_)) || shapes(a, false),
        Expr::IsNull(inner, _) => shapes(inner, false),
        Expr::Call(_, args) => args
            .iter()
            .any(|arg| matches!(arg, Expr::Param(_)) || shapes(arg, false)),
        Expr::Field(_) | Expr::Qualified(..) | Expr::Lit(_) => false,
    }
}
