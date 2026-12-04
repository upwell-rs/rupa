//! Joined queries: the join builder and condition closures.

use std::collections::BTreeSet;

use super::Ctx;
use super::Fields;
use super::JoinKind;
use super::JoinOn;
use super::KnownSource;
use super::QueryAttr;
use super::Scope;
use super::Shape;
use super::Signature;
use super::check_all_used;
use super::count;
use super::cursor_check;
use super::finish;
use super::order_key;
use super::paged;
use super::path_key;
use super::signature::single_generic;
use proc_macro2::{Span, TokenStream};
use quote::{quote, quote_spanned};
use syn::{Ident, Type};

/// `|sources| -> Expr<bool, _> { cond }`: a condition over a join's sources,
/// as `on!` and joined `#[query]`s write it. Its scope is inferred, so the
/// join checks it.
///
/// `$name` clones its value, which may be `Copy`.
pub fn condition_closure(ms: &TokenStream, sources: &Ident, cond: &TokenStream) -> TokenStream {
    quote! {
        |#sources| -> #ms::Expr<bool, _> {
            let _ = &#sources;
            #[allow(clippy::clone_on_copy)]
            let condition = #cond;
            condition
        }
    }
}

/// The body of a `#[query]` with joins: the join builder, with every
/// condition and sort key a closure over the sources.
pub(crate) fn join_body(
    ms: &TokenStream,
    attr: &QueryAttr,
    sig: &Signature,
    shape: &Shape,
    result: &Type,
) -> syn::Result<TokenStream> {
    let row = match shape {
        Shape::Rows { entity } => Some(&**entity),
        Shape::Bool => None,
        Shape::U64 => {
            return Err(syn::Error::new(
                sig.result_span,
                "`u64` (affected rows) is for raw `sql` statements; joins return rows or `bool`",
            ));
        }
    };
    let tuple = match row {
        Some(Type::Tuple(t)) => Some(t),
        _ => None,
    };
    let base = match (&attr.entity, tuple) {
        (Some(e), _) => quote!(#e),
        (None, Some(t)) if !t.elems.is_empty() => {
            let first = &t.elems[0];
            quote!(#first)
        }
        _ => {
            return Err(syn::Error::new(
                sig.result_span,
                "name the first source with `entity = Type` (the rows aren't a tuple starting with it); a `#[derive(Model)]` declares its own joins, so its query names none",
            ));
        }
    };

    let sources = Ident::new("__rupa_sources", Span::mixed_site());
    let mut known = vec![KnownSource {
        key: path_key(&base),
        entity: base.clone(),
        alias: attr.entity_alias.clone(),
    }];
    for join in &attr.joins {
        let entity = &join.entity;
        known.push(KnownSource {
            entity: quote!(#entity),
            key: path_key(&quote!(#entity)),
            alias: join.alias.clone(),
        });
    }

    let mut aliases = BTreeSet::new();
    for alias in known.iter().filter_map(|s| s.alias.as_ref()) {
        if !aliases.insert(alias.to_string()) || known.iter().any(|s| *alias == s.key) {
            return Err(syn::Error::new(
                alias.span(),
                format!("alias `{alias}` is used twice, or is also an entity's name"),
            ));
        }
    }

    let mut ctx = Ctx {
        ms,
        fields: Fields::Known(sources.clone(), known),
        params: Some(&sig.params),
        used: BTreeSet::new(),
        output: None,
        paths: false,
    };
    let mut b = quote!(#ms::select::<#base>());
    for join in &attr.joins {
        let entity = &join.entity;
        let (on_method, finish, via) = match join.kind {
            JoinKind::Inner => (quote!(inner_join_on), quote!(inner), quote!(inner_via)),
            JoinKind::Left => (quote!(left_join_on), quote!(left), quote!(left_via)),
        };
        b = match &join.on {
            JoinOn::Expr(e) => {
                let closure = condition_closure(ms, &sources, &ctx.cond(e)?);
                quote!(#b.#on_method::<#entity>(#closure))
            }
            JoinOn::Via(rel) => quote!(#b.join::<#entity>().#via(#rel())),
            JoinOn::Inferred => quote!(#b.join::<#entity>().#finish()),
        };
    }

    if let Some(f) = &attr.filter {
        let closure = condition_closure(ms, &sources, &ctx.cond(f)?);
        b = quote!(#b.filter(#closure));
    }

    let row = row.filter(|_| attr.count.is_none());
    let struct_row = row
        .filter(|_| tuple.is_none() || attr.having.is_some())
        .map(|row| quote!(#row));
    ctx.output = Some(match (&struct_row, tuple) {
        (Some(row), None) => row.clone(),
        _ => base.clone(),
    });

    let having = match (&attr.having, &struct_row) {
        (Some(_), Some(row)) => {
            b = quote!(#b.aggregate::<#row>());
            quote!(having_with)
        }
        (None, Some(row)) => {
            b = quote!(<#row as #ms::RowsOf<_, _>>::rows(#b));
            quote!(having)
        }
        (_, None) => quote!(having),
    };

    if let Some(h) = &attr.having {
        let closure = condition_closure(ms, &sources, &ctx.cond(h)?);
        b = quote!(#b.#having(#closure));
    }

    if let Some(span) = attr.count {
        check_all_used(&ctx.used, sig)?;
        return Ok(quote_spanned!(span=> #b.count()));
    }

    for key in &attr.order_by {
        if key.entity.is_none() && key.call.is_none() && (struct_row.is_none() || tuple.is_some()) {
            return Err(syn::Error::new(
                key.field.span(),
                format!("name the field's entity: `Entity::{}`", key.field),
            ));
        }

        let column = order_key(&mut ctx, key)?;
        let dir = if key.desc { quote!(desc) } else { quote!(asc) };
        b = quote_spanned!(key.field.span()=> #ms::SortBy::sort_by(#b, |#sources| {
            let _ = &#sources;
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

    let paged = paged(attr, sig)?;
    let check = |kind: TokenStream| {
        let Fields::Known(_, known) = &ctx.fields else {
            return TokenStream::new();
        };

        cursor_check(
            ms,
            &Scope::Joined(known),
            &attr.joins,
            &kind,
            &attr.order_by,
            sig.result_span,
        )
    };

    Ok(match (shape, struct_row) {
        (Shape::Bool, _) => quote!(#b.exists()),
        (_, Some(row)) if cursor_page => {
            let check = match tuple {
                Some(_) => TokenStream::new(),
                None => check(quote!(<#row as #ms::FromRow>::ROW_KIND)),
            };

            quote_spanned! {sig.result_span=>
                {
                    #check
                    let query: #ms::Query<#result> = #ms::FinishRows::<#row, _>::finish_cursor(#b);
                    query
                }
            }
        }
        (_, Some(row)) => finish(ms, &row, sig, &b, paged),
        (_, None) if cursor_page => {
            let check = check(quote!(#ms::RowKind::Sources));

            quote_spanned! {sig.result_span=>
                {
                    #check
                    #b.cursor_page()
                }
            }
        }
        (_, None) if paged => quote_spanned!(sig.result_span=> #b.paged()),
        (_, None) => quote_spanned!(sig.result_span=> #b.build::<#result>()),
    })
}
