//! Reads the struct a derive is on: its type's name, and each field's name
//! in the database.

use std::collections::HashMap;

use syn::ext::IdentExt as _;
use syn::{Attribute, Data, DeriveInput, Fields, Ident, LitStr, Type};

use crate::enum_value::parse::{PgName, set};

/// A composite column, as declared.
pub(super) struct Declared<'a> {
    pub(super) name: PgName,
    pub(super) fields: Vec<Field<'a>>,
}

/// A field and the name the database gives it.
pub(super) struct Field<'a> {
    pub(super) ident: &'a Ident,
    pub(super) ty: &'a Type,
    pub(super) name: String,
}

impl<'a> Declared<'a> {
    pub(super) fn parse(input: &'a DeriveInput) -> syn::Result<Self> {
        let Data::Struct(data) = &input.data else {
            return Err(syn::Error::new_spanned(
                &input.ident,
                "`Composite` is for structs: a column stores the values of its fields",
            ));
        };
        let Fields::Named(named) = &data.fields else {
            return Err(syn::Error::new_spanned(
                &input.ident,
                "a `Composite` struct has named fields: each is a field of the PostgreSQL type",
            ));
        };

        if !input.generics.params.is_empty() {
            return Err(syn::Error::new_spanned(
                &input.generics,
                "a `Composite` struct has no generic parameters: they could not change its type",
            ));
        }

        let name = pg_name(input)?;
        let fields = named
            .named
            .iter()
            .map(Field::parse)
            .collect::<syn::Result<Vec<_>>>()?;

        refuse_duplicates(&fields)?;

        Ok(Self { name, fields })
    }
}

impl<'a> Field<'a> {
    fn parse(field: &'a syn::Field) -> syn::Result<Self> {
        let mut rename = None;
        let ident = field
            .ident
            .as_ref()
            .expect("a field of a struct with named fields has a name");

        for attr in composite(&field.attrs) {
            attr.parse_nested_meta(|m| {
                if !m.path.is_ident("rename") {
                    return Err(m.error("unknown `composite` option of a field; expected `rename`"));
                }

                set(&m, &mut rename)
            })?;
        }

        if let Some(rename) = rename.as_ref().filter(|rename| rename.value().is_empty()) {
            return Err(syn::Error::new(rename.span(), "a name cannot be empty"));
        }

        Ok(Self {
            name: rename.map_or_else(|| ident.unraw().to_string(), |rename| rename.value()),
            ident,
            ty: &field.ty,
        })
    }
}

/// The PostgreSQL type `#[composite(..)]` on the struct names.
fn pg_name(input: &DeriveInput) -> syn::Result<PgName> {
    let (mut schema, mut name): (Option<LitStr>, Option<LitStr>) = (None, None);

    for attr in composite(&input.attrs) {
        attr.parse_nested_meta(|m| {
            let option = if m.path.is_ident("schema") {
                &mut schema
            } else if m.path.is_ident("name") {
                &mut name
            } else {
                return Err(m.error("unknown `composite` option; expected `schema` or `name`"));
            };

            set(&m, option)
        })?;
    }

    for part in [&schema, &name].into_iter().flatten() {
        if part.value().is_empty() {
            return Err(syn::Error::new(part.span(), "a name cannot be empty"));
        }
    }

    match name {
        Some(name) => Ok(PgName { schema, name }),
        None => Err(syn::Error::new_spanned(
            &input.ident,
            "a `Composite` struct names its PostgreSQL type: `#[composite(name = \"..\")]`",
        )),
    }
}

/// The `#[composite(..)]` attributes among `attrs`.
fn composite(attrs: &[Attribute]) -> impl Iterator<Item = &Attribute> {
    attrs.iter().filter(|a| a.path().is_ident("composite"))
}

/// Refuses a name two fields have, at the second of them.
fn refuse_duplicates(fields: &[Field<'_>]) -> syn::Result<()> {
    let mut seen: HashMap<&str, &Ident> = HashMap::new();
    let mut errors: Option<syn::Error> = None;

    for Field { ident, name, .. } in fields {
        let Some(earlier) = seen.insert(name, ident) else {
            continue;
        };
        let error = syn::Error::new(
            ident.span(),
            format!(
                "`{earlier}` and `{ident}` are both the field `{name}` of the type; give one \
                 another name with `#[composite(rename = \"..\")]`"
            ),
        );

        match &mut errors {
            Some(errors) => errors.combine(error),
            None => errors = Some(error),
        }
    }

    errors.map_or(Ok(()), Err)
}
