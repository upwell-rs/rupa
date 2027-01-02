//! A field's attributes: what it reads.

use syn::parse::ParseStream;
use syn::spanned::Spanned;
use syn::{Attribute, Ident, LitInt, Path, Token, Type};

use crate::query::JoinKind;

use super::FieldKind;
use super::join::field_join;
use super::loaded::loaded;

/// The aggregate attributes, each the function it calls.
const AGGREGATES: [&str; 6] = ["count", "count_distinct", "sum", "avg", "min", "max"];

/// What the field's attributes make it, and whether it is a grouping key.
pub(super) fn field_kind(
    ident: &Ident,
    attrs: &[Attribute],
    ty: &Type,
) -> syn::Result<(FieldKind, bool)> {
    let mut kind = None;

    for attr in attrs {
        let path = attr.path();
        let bare = matches!(attr.meta, syn::Meta::Path(_));
        let parsed = if path.is_ident("from") {
            (attr.parse_args_with(from)?, false)
        } else if path.is_ident("group_by") {
            (attr.parse_args_with(from)?, true)
        } else if path.is_ident("inner_join") {
            (field_join(attr, JoinKind::Inner)?, false)
        } else if path.is_ident("left_join") {
            (field_join(attr, JoinKind::Left)?, false)
        } else if path.is_ident("loaded") {
            (FieldKind::Loaded(Box::new(loaded(attr, ty)?)), false)
        } else if path.is_ident("count") && bare {
            let function = Ident::new("count_all", path.span());

            (
                FieldKind::Aggregate {
                    function,
                    arg: None,
                },
                false,
            )
        } else if let Some(name) = AGGREGATES.iter().find(|name| path.is_ident(name)) {
            if bare {
                return Err(syn::Error::new_spanned(
                    attr,
                    format!(
                        "name the column: `#[{name}(column)]` of the base, or `#[{name}(Table::column)]`"
                    ),
                ));
            }

            let function = Ident::new(name, path.span());
            let arg = Some(Box::new(attr.parse_args_with(from)?));

            (FieldKind::Aggregate { function, arg }, false)
        } else {
            continue;
        };

        if kind.is_some() {
            return Err(syn::Error::new_spanned(
                attr,
                "a field reads one thing: a column (`#[from(..)]`, `#[group_by(..)]`), an aggregate \
                 (`#[count]`, `#[sum(..)]`, ..), a join (`#[inner_join]`, `#[left_join]`) or \
                 related rows (`#[loaded]`)",
            ));
        }

        kind = Some(parsed);
    }

    Ok(kind.unwrap_or_else(|| {
        let column = ident.clone();

        (FieldKind::Base { column }, false)
    }))
}

/// `#[from(column)]` or `#[from(Table::column[, source = N])]`.
fn from(input: ParseStream) -> syn::Result<FieldKind> {
    let mut table = input.call(Path::parse_mod_style)?;
    let column = table
        .segments
        .pop()
        .expect("a parsed path has a segment")
        .into_value()
        .ident;
    let source = if input.peek(Token![,]) {
        input.parse::<Token![,]>()?;

        Some(parse_source(input)?)
    } else {
        None
    };

    table.segments.pop_punct();

    if table.segments.is_empty() {
        if let Some(source) = source {
            return Err(syn::Error::new(
                source.span(),
                "`source = N` picks a table that is joined more than once: `#[from(Table::column, source = N)]`",
            ));
        }

        return Ok(FieldKind::Base { column });
    }

    Ok(FieldKind::From {
        table,
        column,
        source,
    })
}

/// `source = N`: the source position, when the table is a source twice.
fn parse_source(input: ParseStream) -> syn::Result<LitInt> {
    let key: Ident = input.parse()?;

    if key != "source" {
        return Err(syn::Error::new(key.span(), "expected `source = N`"));
    }

    input.parse::<Token![=]>()?;

    input.parse()
}
