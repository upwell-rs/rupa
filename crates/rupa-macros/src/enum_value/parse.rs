//! Reads the enum a derive is on: its type's name, and each variant's label.

use std::collections::HashMap;

use proc_macro2::Span;
use syn::ext::IdentExt as _;
use syn::meta::ParseNestedMeta;
use syn::spanned::Spanned as _;
use syn::{Attribute, Data, DeriveInput, Fields, Ident, LitStr, Variant};

use super::casing::Casing;

/// An enum column, as declared.
pub(super) struct Declared {
    pub(super) name: Option<PgName>,
    pub(super) labels: Vec<Label>,
}

/// The PostgreSQL type an enum or a composite names.
pub(crate) struct PgName {
    pub(crate) schema: Option<LitStr>,
    pub(crate) name: LitStr,
}

/// A variant and the label it is stored as.
pub(super) struct Label {
    pub(super) variant: Ident,
    pub(super) text: String,
}

/// The options of `#[enum_value(..)]` on the enum.
#[derive(Default)]
struct Options {
    schema: Option<LitStr>,
    name: Option<LitStr>,
    rename_all: Option<LitStr>,
}

impl Declared {
    pub(super) fn parse(input: &DeriveInput) -> syn::Result<Self> {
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
            .map(|variant| Label::parse(variant, casing))
            .collect::<syn::Result<Vec<_>>>()?;

        refuse_duplicates(&labels)?;

        Ok(Self {
            name: options.pg_name()?,
            labels,
        })
    }
}

impl PgName {
    /// The name as an SQL identifier, with its schema if one is given.
    pub(crate) fn quoted(&self) -> String {
        let quote = |part: &LitStr| format!("\"{}\"", part.value().replace('"', "\"\""));
        let name = quote(&self.name);

        match &self.schema {
            Some(schema) => format!("{}.{name}", quote(schema)),
            None => name,
        }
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

                set(&m, option)
            })?;
        }

        for part in [&options.schema, &options.name].into_iter().flatten() {
            if part.value().is_empty() {
                return Err(syn::Error::new(part.span(), "a name cannot be empty"));
            }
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
    fn pg_name(self) -> syn::Result<Option<PgName>> {
        match (self.schema, self.name) {
            (schema, Some(name)) => Ok(Some(PgName { schema, name })),
            (Some(schema), None) => Err(syn::Error::new(
                schema.span(),
                "`schema` is the schema of the PostgreSQL type: give its `name` too",
            )),
            (None, None) => Ok(None),
        }
    }
}

impl Label {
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

                set(&m, &mut rename)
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

/// Reads `key = ".."` into `option`, once.
pub(crate) fn set(meta: &ParseNestedMeta<'_>, option: &mut Option<LitStr>) -> syn::Result<()> {
    if option.is_some() {
        return Err(meta.error("this option is given twice"));
    }

    *option = Some(meta.value()?.parse()?);

    Ok(())
}

/// Refuses a label two variants have, at the second of them.
fn refuse_duplicates(labels: &[Label]) -> syn::Result<()> {
    let mut seen: HashMap<&str, &Ident> = HashMap::new();
    let mut errors: Option<syn::Error> = None;

    for Label { variant, text } in labels {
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
