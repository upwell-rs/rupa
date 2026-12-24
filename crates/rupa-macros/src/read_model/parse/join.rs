//! A field's join, and the aliases of the global joins.

use syn::parse::ParseStream;
use syn::{Attribute, Ident, LitInt, Path, Token};

use crate::dsl;
use crate::query::{JoinKind, JoinOn, JoinSpec};

use super::FieldKind;

/// `#[from(alias::column)]`, in a column field or an aggregate's column:
/// the global join of that alias, as `#[from(Table::column, source = N)]`
/// names it. A path that is no alias is a table.
pub(super) fn aliased(kind: &mut FieldKind, joins: &[JoinSpec]) -> syn::Result<()> {
    let (table, source) = match kind {
        FieldKind::From { table, source, .. } => (table, source),
        FieldKind::Aggregate { arg: Some(arg), .. } => return aliased(arg, joins),
        _ => return Ok(()),
    };
    let Some(alias) = table.get_ident() else {
        return Ok(());
    };
    let Some((n, join)) = joins
        .iter()
        .enumerate()
        .find(|(_, join)| join.alias.as_ref() == Some(alias))
    else {
        return Ok(());
    };

    if let Some(source) = source {
        return Err(syn::Error::new(
            source.span(),
            format!("`{alias}` names one source already; drop `source = N`"),
        ));
    }

    *source = Some(LitInt::new(&(n + 1).to_string(), alias.span()));
    *table = join.entity.clone();

    Ok(())
}

/// `#[inner_join]`, `#[left_join]`, with `(via = Entity::relation)` or
/// `(on = <condition>)`.
pub(super) fn field_join(attr: &Attribute, kind: JoinKind) -> syn::Result<FieldKind> {
    let mut on = JoinOn::Inferred;

    if !matches!(attr.meta, syn::Meta::Path(_)) {
        let parser = |input: ParseStream| {
            while !input.is_empty() {
                let key: Ident = input.parse()?;

                input.parse::<Token![=]>()?;

                let given = match key.to_string().as_str() {
                    "via" => JoinOn::Via(input.call(Path::parse_mod_style)?),
                    "on" => JoinOn::Expr(dsl::parse_expr(input)?),
                    _ => {
                        return Err(syn::Error::new(
                            key.span(),
                            "expected `via = Entity::relation` or `on = <condition>`",
                        ));
                    }
                };

                if !matches!(on, JoinOn::Inferred) {
                    return Err(syn::Error::new(
                        key.span(),
                        "a field joins `via = Entity::relation` or `on = <condition>`, not both",
                    ));
                }

                on = given;

                if input.peek(Token![,]) {
                    input.parse::<Token![,]>()?;
                }
            }

            Ok(())
        };

        attr.parse_args_with(parser)?;
    }

    Ok(FieldKind::Join { kind, on })
}
