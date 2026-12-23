//! An enum whose variants are labels: `#[derive(EnumValue)]` and
//! `create_type .. enum`.

use std::collections::HashMap;

use proc_macro2::Span;
use syn::ext::IdentExt as _;
use syn::spanned::Spanned as _;
use syn::{Attribute, Data, DeriveInput, Fields, Ident, LitStr, Variant};

use crate::casing::Casing;
use crate::name::{self, ObjectName};

#[cfg(test)]
mod tests;

/// What an enum stores: the PostgreSQL type it names and each variant's
/// label.
#[non_exhaustive]
pub struct EnumLabels {
    /// The type `#[enum_value(name = "..")]` names.
    pub name: Option<ObjectName>,
    /// The variants with their labels, in their order.
    pub labels: Vec<EnumLabel>,
}

/// A variant and the label it is stored as.
#[non_exhaustive]
pub struct EnumLabel {
    /// The variant.
    pub variant: Ident,
    /// Its label.
    pub text: String,
}

/// The options of `#[enum_value(..)]` on the enum.
#[derive(Default)]
struct Options {
    schema: Option<LitStr>,
    name: Option<LitStr>,
    rename_all: Option<LitStr>,
}

impl EnumLabels {
    /// Reads the enum `input` with its `#[enum_value(..)]` attributes.
    pub fn parse(input: &DeriveInput) -> syn::Result<Self> {
        let Data::Enum(data) = &input.data else {
            return Err(syn::Error::new_spanned(
                &input.ident,
                "`EnumValue` is for enums: a column stores one of its variants' labels",
            ));
        };

        if !input.generics.params.is_empty() {
            return Err(syn::Error::new_spanned(
                &input.generics,
                "an `EnumValue` enum has no generic parameters: they could not change its labels",
            ));
        }

        if data.variants.is_empty() {
            return Err(syn::Error::new_spanned(
                &input.ident,
                "an `EnumValue` enum needs a variant: a column stores one of its variants' labels",
            ));
        }

        let options = Options::parse(&input.attrs)?;
        let casing = options.casing()?;
        let labels = data
            .variants
            .iter()
            .map(|variant| EnumLabel::parse(variant, casing))
            .collect::<syn::Result<Vec<_>>>()?;

        refuse_duplicates(&labels)?;

        Ok(Self {
            name: options.object_name()?,
            labels,
        })
    }
}

impl Options {
    fn parse(attrs: &[Attribute]) -> syn::Result<Self> {
        let mut options = Self::default();

        for attr in enum_value(attrs) {
            attr.parse_nested_meta(|m| {
                let option = if m.path.is_ident("schema") {
                    &mut options.schema
                } else if m.path.is_ident("name") {
                    &mut options.name
                } else if m.path.is_ident("rename_all") {
                    &mut options.rename_all
                } else {
                    return Err(m.error(
                        "unknown `enum_value` option; expected `schema`, `name` or `rename_all`",
                    ));
                };

                name::set(&m, option)
            })?;
        }

        for part in [&options.schema, &options.name].into_iter().flatten() {
            name::refuse_empty(part)?;
        }

        Ok(options)
    }

    /// The casing `rename_all` names, if it is given.
    fn casing(&self) -> syn::Result<Option<Casing>> {
        let Some(rename_all) = &self.rename_all else {
            return Ok(None);
        };

        Casing::from_name(&rename_all.value())
            .map(Some)
            .ok_or_else(|| {
                syn::Error::new(
                    rename_all.span(),
                    format!("unknown casing; expected one of {}", Casing::names()),
                )
            })
    }

    /// The PostgreSQL type, if one is named.
    fn object_name(self) -> syn::Result<Option<ObjectName>> {
        match (self.schema, self.name) {
            (schema, Some(name)) => Ok(Some(ObjectName::new(schema, name))),
            (Some(schema), None) => Err(syn::Error::new(
                schema.span(),
                "`schema` is the schema of the PostgreSQL type: give its `name` too",
            )),
            (None, None) => Ok(None),
        }
    }
}

impl EnumLabel {
    fn parse(variant: &Variant, casing: Option<Casing>) -> syn::Result<Self> {
        let mut rename = None;

        if !matches!(variant.fields, Fields::Unit) {
            return Err(syn::Error::new(
                variant.fields.span(),
                "an `EnumValue` variant has no fields: the column stores only its label",
            ));
        }

        for attr in enum_value(&variant.attrs) {
            attr.parse_nested_meta(|m| {
                if !m.path.is_ident("rename") {
                    return Err(
                        m.error("unknown `enum_value` option of a variant; expected `rename`")
                    );
                }

                name::set(&m, &mut rename)
            })?;
        }

        let name = variant.ident.unraw().to_string();
        let text = match (rename, casing) {
            (Some(rename), _) => rename.value(),
            (None, Some(casing)) => casing.apply(&name),
            (None, None) => name,
        };

        Ok(Self {
            variant: variant.ident.clone(),
            text,
        })
    }
}

/// The `#[enum_value(..)]` attributes among `attrs`.
fn enum_value(attrs: &[Attribute]) -> impl Iterator<Item = &Attribute> {
    attrs.iter().filter(|a| a.path().is_ident("enum_value"))
}

/// Refuses a label two variants have, at the second of them.
fn refuse_duplicates(labels: &[EnumLabel]) -> syn::Result<()> {
    let mut seen: HashMap<&str, &Ident> = HashMap::new();
    let mut errors: Option<syn::Error> = None;

    for EnumLabel { variant, text } in labels {
        let Some(earlier) = seen.insert(text, variant) else {
            continue;
        };
        let error = duplicate(variant.span(), earlier, variant, text);

        match &mut errors {
            Some(errors) => errors.combine(error),
            None => errors = Some(error),
        }
    }

    errors.map_or(Ok(()), Err)
}

fn duplicate(span: Span, earlier: &Ident, variant: &Ident, text: &str) -> syn::Error {
    syn::Error::new(
        span,
        format!(
            "`{earlier}` and `{variant}` have the same label `{text}`, so it could not be read \
             back; give one another with `#[enum_value(rename = \"..\")]`"
        ),
    )
}
