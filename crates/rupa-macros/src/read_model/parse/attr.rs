//! The options of `#[model(..)]`.

use syn::parse::ParseStream;
use syn::{Attribute, DeriveInput, Ident, LitBool, Path, Token};

use crate::query::{JoinKind, JoinSpec};

use super::write::WriteOptions;

/// What `#[model(..)]` says about the model as a whole.
pub(super) struct ModelAttr {
    pub(super) base: Path,
    pub(super) joins: Vec<JoinSpec>,
    pub(super) snapshot: Option<LitBool>,
    pub(super) writes: WriteOptions,
}

/// `#[model(entity = Base, inner_join = .., left_join = .., snapshot = ..,
/// insert, insert(parent = column | (a, b)), update)]`.
pub(super) fn model_attr(input: &DeriveInput) -> syn::Result<ModelAttr> {
    let mut base = None;
    let mut joins = Vec::new();
    let mut snapshot = None;
    let mut writes = WriteOptions::default();
    let attrs: Vec<&Attribute> = input
        .attrs
        .iter()
        .filter(|a| a.path().is_ident("model"))
        .collect();

    for attr in &attrs {
        attr.parse_args_with(|input: ParseStream| {
            while !input.is_empty() {
                let key: Ident = input.parse()?;

                if !writes.parse(&key, input)? {
                    match key.to_string().as_str() {
                        "entity" if base.is_some() => {
                            return Err(syn::Error::new(key.span(), "`entity` given twice"));
                        }
                        "entity" => base = Some(value(input)?.call(Path::parse_mod_style)?),
                        "inner_join" => {
                            joins.push(JoinSpec::parse(value(input)?, JoinKind::Inner)?);
                        }
                        "left_join" => {
                            joins.push(JoinSpec::parse(value(input)?, JoinKind::Left)?);
                        }
                        "snapshot" if snapshot.is_some() => {
                            return Err(syn::Error::new(key.span(), "`snapshot` given twice"));
                        }
                        "snapshot" => snapshot = Some(value(input)?.parse()?),
                        _ => {
                            return Err(syn::Error::new(
                                key.span(),
                                "unknown `model` option; expected `entity`, `inner_join`, \
                                 `left_join`, `snapshot`, `insert` or `update`",
                            ));
                        }
                    }
                }

                if !input.is_empty() {
                    input.parse::<Token![,]>()?;
                }
            }

            Ok(())
        })?;
    }

    let base = base.ok_or_else(|| {
        syn::Error::new_spanned(
            &input.ident,
            "a model names the table it reads: `#[model(entity = Base)]`",
        )
    })?;

    Ok(ModelAttr {
        base,
        joins,
        snapshot,
        writes,
    })
}

/// Reads the `=` before an option's value, giving the input at the value.
fn value(input: ParseStream<'_>) -> syn::Result<ParseStream<'_>> {
    input.parse::<Token![=]>()?;

    Ok(input)
}
