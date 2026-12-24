//! A field's join, and the aliases of the global joins.

use syn::parse::ParseStream;
use syn::{Attribute, Ident, LitInt, Path, Token};

use crate::dsl;
use crate::query::{JoinKind, JoinOn, JoinSpec};

use super::FieldKind;
use super::flags::FieldWrites;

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

/// `#[inner_join]`, `#[left_join]`, with `(via = Entity::relation, insert,
/// update)` or `(on = <condition>)`.
pub(super) fn field_join(attr: &Attribute, kind: JoinKind) -> syn::Result<FieldKind> {
    let mut on = JoinOn::Inferred;
    let mut writes = FieldWrites::default();

    if !matches!(attr.meta, syn::Meta::Path(_)) {
        attr.parse_args_with(|input: ParseStream| {
            while !input.is_empty() {
                let key: Ident = input.parse()?;

                if !writes.parse(&key, input)? {
                    condition(&mut on, &key, input)?;
                }

                if input.peek(Token![,]) {
                    input.parse::<Token![,]>()?;
                }
            }

            Ok(())
        })?;
    }

    if let Some(delete) = writes.delete {
        return Err(syn::Error::new(
            delete,
            "a joined row is not deleted with the row that refers to it, since others may refer to \
             it too: delete it on its own",
        ));
    }

    if let (JoinOn::Expr(_), Some(option)) = (&on, writes.span()) {
        return Err(syn::Error::new(
            option,
            "a joined row is written through a declared relation, whose columns refer to it: join \
             it with `via = Entity::relation` instead of `on = <condition>`, or drop the option",
        ));
    }

    Ok(FieldKind::Join { kind, on, writes })
}

/// Reads the `= value` of the argument `key`, which says what `on` is.
fn condition(on: &mut JoinOn, key: &Ident, input: ParseStream) -> syn::Result<()> {
    if key != "via" && key != "on" {
        return Err(syn::Error::new(
            key.span(),
            "expected `via = Entity::relation`, `on = <condition>`, `insert` or `update`",
        ));
    }

    input.parse::<Token![=]>()?;

    let given = match key == "via" {
        true => JoinOn::Via(input.call(Path::parse_mod_style)?),
        false => JoinOn::Expr(dsl::parse_expr(input)?),
    };

    if !matches!(on, JoinOn::Inferred) {
        return Err(syn::Error::new(
            key.span(),
            "a field joins `via = Entity::relation` or `on = <condition>`, not both",
        ));
    }

    *on = given;

    Ok(())
}
