//! `#[query(..)]`: turns a declared signature into a sans-IO `Query<R>` built
//! with the typed builder. Nothing is inferred from names: the attribute
//! gives the filter, ordering and paging; the signature gives the parameter
//! types and the result type `R`.
//!
//! ```text
//! #[query(filter = <expr>, order_by = field [asc|desc], .., limit = n|$p, offset = n|$p)]
//! #[query(order_by = .., page = $page)]               // Page: limit and offset
//! #[query(order_by = .., after = $cursor, limit = n)]  // -> CursorPage<T>
//! #[query(order_by = .., page = $page)]                // -> Paged<T>: the page and its total
//! #[query(sql = "SELECT .. WHERE email = $email")]
//! #[query(entity = Type, filter = ..)]        // when R does not name the entity (bool)
//! #[query(left_join = Order on Order::user_id == User::id, filter = User::active)]
//! #[query(inner_join = Order, inner_join = Line via Line::order)]  // declared relations
//! ```
//!
//! Joins (`inner_join` / `left_join`, repeatable, in order) take a condition
//! (`on <expr>`), a relation (`via Entity::relation`), or neither: then the one
//! declared relation to an earlier source. With joins, every field is written
//! `Entity::field`, and the result is a tuple (`Vec<(User, Option<Order>)>`,
//! whose first element is the first source). A `#[derive(Model)]` declares
//! its own joins: its query names none, nor `entity =`.
//!
//! Result types: `Vec<T>`, `Option<T>`, `T` (rows of entity `T`),
//! `CursorPage<T>` (with `after`), `Paged<T>` (of rows or, grouped, of groups), `bool`
//! (whether any row matches; needs `entity`). Raw SQL also takes `u64` and
//! `bool` as affected-row results.

mod attr;
mod crud;
mod ctx;
mod cursor;
mod join;
mod raw;
mod signature;
#[cfg(test)]
mod tests;

use std::collections::BTreeSet;

use proc_macro2::TokenStream;
use quote::{quote, quote_spanned};
use syn::ReturnType;

use crate::dsl::Expr;

pub(crate) use attr::*;
pub(crate) use crud::*;
pub(crate) use ctx::*;
pub(crate) use cursor::*;
pub(crate) use join::*;
pub(crate) use raw::*;
pub(crate) use signature::*;

pub(crate) fn count(ctx: &mut Ctx, c: &Count) -> syn::Result<TokenStream> {
    match c {
        Count::Param(p) => ctx.param(p),
        Count::Lit(l) => Ok(quote!(#l)),
    }
}

/// Whether the declared result is a `Paged<T>`, refusing `count`, whose
/// one number is not a page of rows. A grouped query pages its groups, and
/// one without a limit has every row from its offset on.
pub(crate) fn paged(attr: &QueryAttr, sig: &Signature) -> syn::Result<bool> {
    if single_generic(&sig.result, "Paged").is_none() {
        return Ok(false);
    }

    if attr.count.is_some() {
        return Err(syn::Error::new(
            sig.result_span,
            "a `count` query returns one `i64`, not a `Paged<T>`; page the rows themselves without `count`",
        ));
    }

    Ok(true)
}

/// The expression building `Query<R>` for a declared query: a streamed one
/// (`Query<Rows<X>>`) when the signature returns `impl Iterator` or
/// `impl Stream`.
pub fn query_body(ms: &TokenStream, attr: &QueryAttr, sig: &Signature) -> syn::Result<TokenStream> {
    match &sig.streamed {
        Some(streamed) => stream_body(ms, attr, sig, streamed),
        None => match &attr.batches {
            Some((_, span)) => Err(syn::Error::new(
                *span,
                "`batches` sizes a streamed result's batches; declare `-> impl Iterator<Item = Vec<T>>` \
                 or `-> impl Stream<Item = Vec<T>>`",
            )),
            None => buffered_body(ms, attr, sig),
        },
    }
}

/// A streamed query: the `Vec<T>` query, then `streamed`, `batches` or
/// `batched` for the items' grouping.
fn stream_body(
    ms: &TokenStream,
    attr: &QueryAttr,
    sig: &Signature,
    streamed: &Streamed,
) -> syn::Result<TokenStream> {
    if let Some((_, span)) = &attr.crud {
        return Err(syn::Error::new(
            *span,
            "`get`, `insert`, `update`, `delete` and `upsert` return one result; \
             a streamed result is for selects and `sql` queries",
        ));
    }

    let query = buffered_body(ms, attr, sig)?;
    let span = streamed.span;

    match (&streamed.grouping, &attr.batches) {
        (Grouping::Row, None) => Ok(quote_spanned!(span=> (#query).streamed())),
        (Grouping::Fixed(n), None) => Ok(quote_spanned!(span=> (#query).batched::<#n>())),
        (Grouping::Runtime, Some((Count::Param(p), _))) => {
            if !sig.params.iter().any(|(name, _)| name == p) {
                return Err(syn::Error::new(
                    p.span(),
                    format!("unknown parameter `${p}`: it must be an argument of this function"),
                ));
            }

            Ok(quote_spanned!(span=> (#query).batches(#p)))
        }
        (Grouping::Runtime, Some((Count::Lit(n), _))) => {
            if n.base10_parse::<usize>()? == 0 {
                return Err(syn::Error::new(
                    n.span(),
                    "`batches = 0` holds no rows; it must be at least 1",
                ));
            }

            Ok(quote_spanned!(span=> (#query).batches(const {
                match ::core::num::NonZeroUsize::new(#n) {
                    ::core::option::Option::Some(n) => n,
                    ::core::option::Option::None => ::core::unreachable!(),
                }
            })))
        }
        (Grouping::Runtime, None) => Err(syn::Error::new(
            span,
            "`Vec<T>` items are batches of a size given at run time: add `batches = $param` \
             (a `NonZeroUsize` argument) or `batches = n`; for a fixed size use `Batch<N, T>`",
        )),
        (Grouping::Row | Grouping::Fixed(_), Some((_, key))) => Err(syn::Error::new(
            *key,
            "`batches` sizes `Vec<T>` items; this result's items are rows or `Batch<N, T>`",
        )),
    }
}

/// The expression building a buffered `Query<R>`.
fn buffered_body(ms: &TokenStream, attr: &QueryAttr, sig: &Signature) -> syn::Result<TokenStream> {
    if attr.crud.is_some() {
        return crud_body(ms, attr, sig);
    }

    let result = &sig.result;
    let shape = shape_of(result);

    let body = if let Some(sql) = &attr.sql {
        raw_body(ms, sql, sig, &shape)?
    } else {
        let entity = match (&attr.entity, &shape) {
            (Some(e), _) => e.clone(),
            (None, _) if attr.count.is_some() => {
                return Err(syn::Error::new(
                    sig.result_span,
                    "a query with `count` names the entity it reads with `entity = Type`",
                ));
            }
            (None, Shape::Rows { entity }) => (**entity).clone(),
            (None, Shape::Bool) => {
                return Err(syn::Error::new(
                    sig.result_span,
                    "a `bool` query checks whether rows exist; name the entity with `entity = Type`",
                ));
            }
            (None, Shape::U64) => {
                return Err(syn::Error::new(
                    sig.result_span,
                    "`u64` (affected rows) is for raw `sql` statements; filter queries return rows or `bool`",
                ));
            }
        };
        if !attr.joins.is_empty() {
            return join_body(ms, attr, sig, &shape, result);
        }

        let paged = paged(attr, sig)?;

        let mut ctx = Ctx {
            ms,
            fields: Fields::Entity(&entity),
            params: Some(&sig.params),
            used: BTreeSet::new(),
            output: None,
            paths: attr.entity.is_none(),
        };
        let mut b = quote!(#ms::select::<#entity>());
        let rows_named = attr.entity.is_none();

        if let Some(f) = &attr.filter {
            let c = ctx.cond(f)?;

            b = match rows_named {
                true => quote!(#ms::QueryFilter::query_filter(#b, #c)),
                false => quote!(#b.filter(#c)),
            };
        }

        let row = match &shape {
            Shape::Rows { entity: row } if attr.count.is_none() => quote!(#row),
            _ => quote!(#entity),
        };
        ctx.output = Some(row.clone());
        let grouped = matches!(shape, Shape::Rows { .. }) && attr.count.is_none();

        b = match (&attr.having, grouped) {
            (Some(_), true) if !rows_named => quote!(#b.aggregate::<#row>()),
            (_, true) => quote!(<#row as #ms::RowsOf<_, _>>::rows(#b)),
            (_, false) => b,
        };

        if let Some(h) = &attr.having {
            let c = ctx.cond(h)?;

            b = match rows_named {
                true => quote_spanned!(h.span()=> #ms::QueryHaving::query_having(#b, #c)),
                false => quote!(#b.having(#c)),
            };
        }

        if let Some(span) = attr.count {
            check_all_used(&ctx.used, sig)?;
            return Ok(quote_spanned!(span=> #b.count()));
        }

        for key in &attr.order_by {
            let column = order_key(&mut ctx, key)?;
            let dir = if key.desc { quote!(desc) } else { quote!(asc) };
            b = quote_spanned!(key.field.span()=> #ms::SortRows::sort_rows(#b, {
                #[allow(unused_imports)]
                use #ms::ExprOps as _;
                #column.#dir()
            }));
        }

        if let Some(l) = &attr.limit {
            let l = count(&mut ctx, l)?;
            b = quote!(#b.limit(#l));
        }

        if let Some(o) = &attr.offset {
            let o = count(&mut ctx, o)?;
            b = quote!(#b.offset(#o));
        }

        if let Some(p) = &attr.page {
            let p = ctx.param(p)?;
            b = quote!(#b.page(#p));
        }

        let cursor_page = single_generic(result, "CursorPage").is_some();

        if let Some(after) = &attr.after {
            if !cursor_page {
                return Err(syn::Error::new(
                    sig.result_span,
                    "a query with `after` returns one page: `CursorPage<T>`",
                ));
            }

            let c = ctx.param(after)?;
            b = quote!(#b.after(#c));
        }

        check_all_used(&ctx.used, sig)?;
        match shape {
            Shape::Bool => quote!(#b.exists()),
            _ if cursor_page => cursor_page_body(ms, &row, &entity, attr, sig, &b),
            _ => finish(ms, &row, sig, &b, paged),
        }
    };
    Ok(body)
}

/// Finishes `builder`, the builder `RowsOf` gave for `row`, into the
/// declared result: rows, or a `Paged` of them.
pub(crate) fn finish(
    ms: &TokenStream,
    row: &TokenStream,
    sig: &Signature,
    builder: &TokenStream,
    paged: bool,
) -> TokenStream {
    let result = &sig.result;
    let method = if paged {
        quote!(finish_paged)
    } else {
        quote!(finish)
    };

    quote_spanned! {sig.result_span=>
        {
            let query: #ms::Query<#result> = #ms::FinishRows::<#row, _>::#method(#builder);
            query
        }
    }
}

/// Finishes `builder`, the builder `RowsOf` gave for `row`, as a cursor
/// page. Rows of the entity are asserted at compile time to sort by keys
/// that hold one of its unique keys, and groups by keys that fix every
/// grouping key. Rows the return type names without `entity =` are an
/// entity, checked by its own keys, or a model, whose sort keys its select
/// checks before the query runs.
fn cursor_page_body(
    ms: &TokenStream,
    row: &TokenStream,
    entity: &syn::Type,
    attr: &QueryAttr,
    sig: &Signature,
    builder: &TokenStream,
) -> TokenStream {
    let fields = attr.order_by.iter().map(|k| k.field.to_string());
    let result = &sig.result;
    let groups = match attr.entity {
        Some(_) => cursor_check(
            ms,
            &Scope::One(entity),
            &[],
            &quote!(<#row as #ms::FromRow>::ROW_KIND),
            &attr.order_by,
            sig.result_span,
        ),
        None => TokenStream::new(),
    };

    quote_spanned! {sig.result_span=>
        {
            const _: () = ::core::assert!(
                match <#row as #ms::CursorRows>::KEYS {
                    #ms::Option::Some(keys) => keys.unique_fields(&[#(#fields),*]),
                    #ms::Option::None => true,
                },
                "a cursor page needs `order_by` keys that hold the primary key or a unique key of NOT NULL columns",
            );
            #groups

            let query: #ms::Query<#result> = #ms::FinishRows::<#row, _>::finish_cursor(#builder);
            query
        }
    }
}

/// A sort key: a field (of the rows: the entity, or an aggregate struct),
/// `Entity::field`, or a call, such as an aggregate.
pub(crate) fn order_key(ctx: &mut Ctx, key: &OrderKey) -> syn::Result<TokenStream> {
    match (&key.call, &key.entity) {
        (Some(call), _) => ctx.lower(call).map(|generated| match generated {
            Gen::Cond(t) | Gen::Column(t) | Gen::Json(t) | Gen::Value(t) => t,
        }),
        (None, None) => ctx.column(&key.field),
        (None, Some(entity)) => ctx.qualified(entity, &key.field),
    }
}

pub(crate) fn check_all_used(used: &BTreeSet<String>, sig: &Signature) -> syn::Result<()> {
    match sig
        .params
        .iter()
        .find(|(name, _)| !used.contains(&name.to_string()) && sig.batches.as_ref() != Some(name))
    {
        Some((name, _)) => Err(syn::Error::new(
            name.span(),
            format!("parameter `{name}` is not used by the query; reference it as `${name}`"),
        )),
        None => Ok(()),
    }
}

/// `#[query]` on a free function: `fn f(args) -> R;` becomes
/// `fn f(args) -> Query<R> { .. }`.
///
/// Parameters are cloned so each may be used more than once. Generated code
/// names `::rupa`, or the attribute's `crate = path`.
pub fn query_fn(attr: TokenStream, item: TokenStream) -> syn::Result<TokenStream> {
    let attr: QueryAttr = syn::parse2(attr)?;
    let ms = crate::model::macro_support(attr.krate.as_ref());
    let item: syn::ForeignItemFn = syn::parse2(item).map_err(|e| {
        syn::Error::new(
            e.span(),
            "`#[query]` applies to a function declaration without a body: `fn name(args) -> R;`",
        )
    })?;
    refuse_opened(&item.sig.output)?;

    let sig_info = Signature::from_sig(&item.sig, &attr)?;
    let body = query_body(&ms, &attr, &sig_info)?;
    let syn::ForeignItemFn {
        attrs,
        vis,
        mut sig,
        ..
    } = item;
    let result = match &sig.output {
        ReturnType::Type(_, ret) if sig_info.streamed.is_some() => {
            single_generic(ret, "Query").unwrap_or(ret).clone()
        }
        _ => sig_info.result.clone(),
    };
    sig.output = syn::parse_quote!(-> #ms::Query<#result>);
    Ok(quote! {
        #(#attrs)*
        #[allow(clippy::clone_on_copy)]
        #vis #sig {
            #body
        }
    })
}

/// Refuses a free query function returning `Result<impl Iterator, E>` or
/// `Result<impl Stream, E>`: it builds a `Query` and runs nothing, so it
/// has no result to open.
fn refuse_opened(output: &ReturnType) -> syn::Result<()> {
    let ReturnType::Type(_, ret) = output else {
        return Ok(());
    };
    let Some((items, _)) = crate::repository::result_parts(ret) else {
        return Ok(());
    };
    let Some((reader, _)) = streamed_return(&items) else {
        return Ok(());
    };

    Err(syn::Error::new_spanned(
        ret,
        format!(
            "a `#[query]` function builds a `Query` and runs nothing, so it has no result \
             to open: return the bare `impl {}`, or open it from a repository method",
            reader.name()
        ),
    ))
}

/// The DSL function paths called in `attr`, for availability bounds.
pub fn called_functions(attr: &QueryAttr) -> Vec<syn::Path> {
    fn walk(e: &Expr, out: &mut Vec<syn::Path>) {
        match e {
            Expr::Or(a, b) | Expr::And(a, b) => {
                walk(a, out);
                walk(b, out);
            }
            Expr::Cmp(_, a, b, _) | Expr::In(a, b, _) | Expr::Like(a, b, _) => {
                walk(a, out);
                walk(b, out);
            }
            Expr::Not(a, _) | Expr::IsNull(a, _) => walk(a, out),
            Expr::Call(p, args) => {
                if !out
                    .iter()
                    .any(|q| quote!(#q).to_string() == quote!(#p).to_string())
                {
                    out.push(p.clone());
                }

                for a in args {
                    walk(a, out);
                }
            }
            Expr::Field(_) | Expr::Qualified(..) | Expr::Param(_) | Expr::Lit(_) => {}
        }
    }
    let mut out = Vec::new();
    for join in &attr.joins {
        if let JoinOn::Expr(e) = &join.on {
            walk(e, &mut out);
        }
    }

    if let Some(f) = &attr.filter {
        walk(f, &mut out);
    }

    if let Some(h) = &attr.having {
        walk(h, &mut out);
    }

    for call in attr.order_by.iter().filter_map(|k| k.call.as_ref()) {
        walk(call, &mut out);
    }

    out.retain(|path| !is_aggregate(path));
    out
}
