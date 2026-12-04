//! `on!(..)`: a join condition in the `#[query]` expression grammar, with
//! fields written `Entity::field`.
//!
//! It expands to a closure over the join's tuple of source handles, the same
//! closure `inner_join_on`, `left_join_on`, `filter` and `order_by`-style
//! methods take. Each `Entity::field` resolves to that entity's source by
//! type (`rupa::join::Has`), so an entity that is a source twice (a self-join)
//! is a compile error: use the handles there. `$name` binds any variable in
//! scope as a parameter.

use std::collections::BTreeSet;

use proc_macro2::{Span, TokenStream};
use syn::parse::{ParseStream, Parser};
use syn::{Attribute, Ident};

use crate::dsl::parse_expr;
use crate::model;
use crate::query::{Ctx, Fields, condition_closure};

/// Expands `on!`. A leading `#[rupa(crate = path)]` names the crate root, as
/// on the derives and `table!`.
///
/// Mixed-site hygiene: the user's `$name` variables can't shadow it.
pub fn on(input: TokenStream) -> syn::Result<TokenStream> {
    let mut krate = None;
    let expr = (|input: ParseStream| {
        for attr in input.call(Attribute::parse_outer)? {
            if !attr.path().is_ident("rupa") {
                return Err(syn::Error::new_spanned(
                    attr,
                    "`on!` takes only `#[rupa(crate = path)]` before the condition",
                ));
            }

            model::crate_attr(&attr, &mut krate)?;
        }

        let e = parse_expr(input)?;
        if !input.is_empty() {
            return Err(input.error("unexpected tokens after the condition"));
        }

        Ok(e)
    })
    .parse2(input)?;
    let ms = model::macro_support(krate.as_ref());
    let sources = Ident::new("__rupa_sources", Span::mixed_site());
    let mut ctx = Ctx {
        ms: &ms,
        fields: Fields::Sources(sources.clone()),
        params: None,
        slots: false,
        used: BTreeSet::new(),
        output: None,
        paths: false,
        params_refused: None,
    };
    let cond = ctx.cond(&expr)?;
    Ok(condition_closure(&ms, &sources, &cond))
}
