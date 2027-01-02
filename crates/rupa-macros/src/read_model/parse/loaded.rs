//! A field's `#[loaded(..)]` attribute.

use syn::parse::ParseStream;
use syn::spanned::Spanned;
use syn::{Attribute, Ident, Path, Token, Type};

use crate::dsl;
use crate::model::option_inner;
use crate::query::{parse_order_key, single_generic};

use super::Loaded;

/// `#[loaded]`, with `(via = Child::relation, filter = <condition>,
/// order_by = key [asc|desc], limit = n)`, on a `Vec<M>` or `Option<M>`.
pub(super) fn loaded(attr: &Attribute, ty: &Type) -> syn::Result<Loaded> {
    let (child, one) = match (single_generic(ty, "Vec"), option_inner(ty)) {
        (Some(child), _) => (child.clone(), false),
        (None, Some(child)) => (child.clone(), true),
        (None, None) => {
            return Err(syn::Error::new_spanned(
                ty,
                "a `#[loaded]` field holds the rows that refer to this one: `Vec<M>`, or \
                 `Option<M>` when at most one does",
            ));
        }
    };
    let mut spec = Loaded {
        span: attr.path().span(),
        via: None,
        filter: None,
        order_by: Vec::new(),
        limit: None,
        child,
        one,
    };

    if matches!(attr.meta, syn::Meta::Path(_)) {
        return Ok(spec);
    }

    attr.parse_args_with(|input: ParseStream| {
        while !input.is_empty() {
            let key: Ident = input.parse()?;

            input.parse::<Token![=]>()?;

            let twice = match key.to_string().as_str() {
                "via" => spec
                    .via
                    .replace(input.call(Path::parse_mod_style)?)
                    .is_some(),
                "filter" => spec.filter.replace(dsl::parse_expr(input)?).is_some(),
                "order_by" => {
                    spec.order_by.push(parse_order_key(input)?);

                    false
                }
                "limit" => spec.limit.replace(input.parse()?).is_some(),
                _ => {
                    return Err(syn::Error::new(
                        key.span(),
                        "expected `via = Child::relation`, `filter = <condition>`, \
                         `order_by = key` or `limit = n`",
                    ));
                }
            };

            if twice {
                return Err(syn::Error::new(key.span(), format!("`{key}` given twice")));
            }

            if !input.is_empty() {
                input.parse::<Token![,]>()?;
            }
        }

        Ok(())
    })?;

    Ok(spec)
}
