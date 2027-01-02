//! A field's `#[loaded(..)]` attribute.

use proc_macro2::Span;
use syn::parse::ParseStream;
use syn::spanned::Spanned;
use syn::{Attribute, Ident, Path, Token, Type};

use crate::dsl;
use crate::model::option_inner;
use crate::query::{parse_order_key, single_generic};

use super::Loaded;

/// What a `#[loaded]` field writes of its rows: each option given, with its
/// span.
#[derive(Debug, Default)]
pub(in crate::read_model) struct LoadedWrites {
    pub(in crate::read_model) insert: Option<Span>,
    pub(in crate::read_model) update: Option<Span>,
    pub(in crate::read_model) delete: Option<Span>,
}

impl LoadedWrites {
    /// Whether the field's rows are written at all.
    pub(in crate::read_model) fn any(&self) -> bool {
        self.insert.is_some() || self.update.is_some() || self.delete.is_some()
    }

    /// Records the option `key` is, if it is a write option; `false` leaves
    /// it to the caller.
    fn parse(&mut self, key: &Ident, input: ParseStream) -> syn::Result<bool> {
        let option = match key.to_string().as_str() {
            "insert" => &mut self.insert,
            "update" => &mut self.update,
            "delete" => &mut self.delete,
            _ => return Ok(false),
        };

        if option.replace(key.span()).is_some() {
            return Err(twice(key));
        }

        if !input.is_empty() && !input.peek(Token![,]) {
            return Err(syn::Error::new(
                key.span(),
                format!("`{key}` is a flag and takes no value"),
            ));
        }

        Ok(true)
    }
}

/// `#[loaded]`, with `(via = Child::relation, filter = <condition>,
/// order_by = key [asc|desc], limit = n, insert, update, delete)`, on a
/// `Vec<M>` or `Option<M>`.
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
        writes: LoadedWrites::default(),
        child,
        one,
    };

    if matches!(attr.meta, syn::Meta::Path(_)) {
        return Ok(spec);
    }

    attr.parse_args_with(|input: ParseStream| {
        while !input.is_empty() {
            let key: Ident = input.parse()?;

            if !spec.writes.parse(&key, input)? {
                argument(&mut spec, &key, input)?;
            }

            if !input.is_empty() {
                input.parse::<Token![,]>()?;
            }
        }

        Ok(())
    })?;

    if let (Some(delete), Some(_)) = (spec.writes.delete, &spec.limit) {
        return Err(syn::Error::new(
            delete,
            "`delete` can't go with `limit`: rows beyond the limit are never loaded, so saving the \
             list would delete them",
        ));
    }

    Ok(spec)
}

/// Reads the `= value` of the argument `key` into `spec`.
fn argument(spec: &mut Loaded, key: &Ident, input: ParseStream) -> syn::Result<()> {
    if !["via", "filter", "order_by", "limit"]
        .iter()
        .any(|name| key == name)
    {
        return Err(syn::Error::new(
            key.span(),
            "expected `via = Child::relation`, `filter = <condition>`, `order_by = key`, \
             `limit = n`, `insert`, `update` or `delete`",
        ));
    }

    input.parse::<Token![=]>()?;

    let given = match key.to_string().as_str() {
        "via" => spec
            .via
            .replace(input.call(Path::parse_mod_style)?)
            .is_some(),
        "filter" => spec.filter.replace(dsl::parse_expr(input)?).is_some(),
        "order_by" => {
            spec.order_by.push(parse_order_key(input)?);

            false
        }
        _ => spec.limit.replace(input.parse()?).is_some(),
    };

    match given {
        true => Err(twice(key)),
        false => Ok(()),
    }
}

/// The error of an argument given a second time.
fn twice(key: &Ident) -> syn::Error {
    syn::Error::new(key.span(), format!("`{key}` given twice"))
}
