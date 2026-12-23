//! A struct whose fields are a composite type's: `#[derive(Composite)]` and
//! `create_type .. struct`.

use std::collections::HashMap;

use syn::ext::IdentExt as _;
use syn::{Attribute, Data, DeriveInput, Fields, Ident, LitStr, Type};

use crate::name::{self, ObjectName};

#[cfg(test)]
mod tests;

/// What a composite stores: the PostgreSQL type it names and its fields.
#[non_exhaustive]
pub struct CompositeFields<'a> {
    /// The type `#[composite(name = "..")]` names.
    pub name: ObjectName,
    /// The fields, in their order.
    pub fields: Vec<CompositeField<'a>>,
}

/// A field and the name the database gives it.
#[non_exhaustive]
pub struct CompositeField<'a> {
    /// The field.
    pub ident: &'a Ident,
    /// Its type.
    pub ty: &'a Type,
    /// Its name in the database.
    pub name: String,
}

impl<'a> CompositeFields<'a> {
    /// Reads the struct `input` with its `#[composite(..)]` attributes.
    pub fn parse(input: &'a DeriveInput) -> syn::Result<Self> {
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

        let name = object_name(input)?;
        let fields = named
            .named
            .iter()
            .map(CompositeField::parse)
            .collect::<syn::Result<Vec<_>>>()?;

        refuse_duplicates(&fields)?;

        Ok(Self { name, fields })
    }
}

impl<'a> CompositeField<'a> {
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

                name::set(&m, &mut rename)
            })?;
        }

        if let Some(rename) = &rename {
            name::refuse_empty(rename)?;
        }

        Ok(Self {
            name: rename.map_or_else(|| ident.unraw().to_string(), |rename| rename.value()),
            ident,
            ty: &field.ty,
        })
    }
}

/// The PostgreSQL type `#[composite(..)]` on the struct names.
fn object_name(input: &DeriveInput) -> syn::Result<ObjectName> {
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

            name::set(&m, option)
        })?;
    }

    for part in [&schema, &name].into_iter().flatten() {
        name::refuse_empty(part)?;
    }

    match name {
        Some(name) => Ok(ObjectName::new(schema, name)),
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
fn refuse_duplicates(fields: &[CompositeField<'_>]) -> syn::Result<()> {
    let mut seen: HashMap<&str, &Ident> = HashMap::new();
    let mut errors: Option<syn::Error> = None;

    for CompositeField { ident, name, .. } in fields {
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
