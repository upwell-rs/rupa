//! The structs of a schema's PostgreSQL composite types: one per type,
//! with an `Option` field per attribute.

use std::collections::HashMap;
use std::mem;

use rupa_migrate::{DatabaseSchema, DatabaseType, DatabaseTypeKind};

use super::model::{AttributeField, CompositeItem};
use super::resolve::type_key;
use super::said::Said;
use super::text::Site;
use super::types::Types;
use super::{CompositeOptions, Named, SchemaError, SchemaOptions, derives, names, text};

/// The structs of the composite types of `schema`, named, with their
/// derives and attributes, those `said` has among them, but no fields yet, once `options` are found to
/// name only composite types.
pub(super) fn named<'a>(
    schema: &'a DatabaseSchema,
    options: &SchemaOptions,
    said: &'a Said,
) -> Result<Vec<CompositeItem<'a>>, SchemaError> {
    for (key, _) in &options.composites {
        match schema.types.iter().find(|ty| type_key(ty) == key.as_str()) {
            Some(ty) if matches!(ty.kind, DatabaseTypeKind::Composite(_)) => {}
            Some(_) => return Err(SchemaError::NotAComposite(key.clone())),
            None => return Err(SchemaError::UnknownType(key.clone())),
        }
    }

    schema
        .types
        .iter()
        .filter(|ty| matches!(ty.kind, DatabaseTypeKind::Composite(_)))
        .map(|ty| item(ty, given(options, &type_key(ty)), said))
        .collect()
}

/// The fields of each of `types`' composites, in their order.
pub(super) fn fields<'a>(
    types: &Types<'a>,
    options: &SchemaOptions,
) -> Result<Vec<Vec<AttributeField<'a>>>, SchemaError> {
    types
        .composites
        .iter()
        .map(|item| attribute_fields(types, item.ty, given(options, &type_key(item.ty))))
        .collect()
}

/// The options of the composite type `key`, if there are any.
fn given<'o>(options: &'o SchemaOptions, key: &str) -> Option<&'o CompositeOptions> {
    options
        .composites
        .iter()
        .find(|(given, _)| given == key)
        .map(|(_, options)| options)
}

fn item<'a>(
    ty: &'a DatabaseType,
    options: Option<&CompositeOptions>,
    said: &'a Said,
) -> Result<CompositeItem<'a>, SchemaError> {
    let default = CompositeOptions::new();
    let options = options.unwrap_or(&default);
    let key = type_key(ty);
    let name = match &options.name {
        Some(name) => text::identifier(Site::named_type("CompositeOptions::name", &key), name)?,
        None => names::type_name(&ty.name).ok_or_else(|| SchemaError::NoName {
            what: Named::Type,
            name: key.to_string(),
            option: "CompositeOptions::name",
        })?,
    };
    let mut said = said.types(&[&key])?;
    let docs = mem::take(&mut said.docs);
    let (derives, attributes) = derives::of_type(
        Site::named_type("CompositeOptions::derive", &key),
        Site::named_type("CompositeOptions::attribute", &key),
        &options.derives,
        &options.attributes,
        said,
        &derives::COMPOSITE_STRUCT,
    )?;

    Ok(CompositeItem {
        ty,
        name,
        docs,
        fields: Vec::new(),
        derives,
        attributes,
        users: Vec::new(),
    })
}

/// The fields of the composite `ty`, named as `options` say or by the
/// attributes in snake case.
fn attribute_fields<'a>(
    types: &Types<'a>,
    ty: &'a DatabaseType,
    options: Option<&CompositeOptions>,
) -> Result<Vec<AttributeField<'a>>, SchemaError> {
    let key = type_key(ty);
    let site = Site::named_type("CompositeOptions::field", &key);
    let names_given = options.map_or(&[][..], |options| options.fields.as_slice());
    let DatabaseTypeKind::Composite(attributes) = &ty.kind else {
        return Ok(Vec::new());
    };
    let mut fields: Vec<AttributeField<'a>> = Vec::with_capacity(attributes.len());
    let mut taken: HashMap<String, &str> = HashMap::new();

    if let Some((attribute, _)) = names_given
        .iter()
        .find(|(attribute, _)| !attributes.iter().any(|a| a.name == *attribute))
    {
        return Err(SchemaError::UnknownAttribute {
            ty: key.into_owned(),
            attribute: attribute.clone(),
        });
    }

    for attribute in attributes {
        let name = match names_given
            .iter()
            .find(|(given, _)| *given == attribute.name)
        {
            Some((_, name)) => text::identifier(site, name)?,
            None => names::field_name(&attribute.name).ok_or_else(|| SchemaError::NoName {
                what: Named::Attribute,
                name: format!("{key}.{}", attribute.name),
                option: "CompositeOptions::field",
            })?,
        };

        if let Some(first) = taken.insert(names::unraw(&name).to_owned(), &attribute.name) {
            return Err(SchemaError::Collision {
                what: Named::Attribute,
                rust: name,
                first: format!("{key}.{first}"),
                second: format!("{key}.{}", attribute.name),
                option: "CompositeOptions::field",
            });
        }

        let said = types.said.type_member(&[&key], &attribute.name)?;

        fields.push(AttributeField {
            attribute,
            name,
            docs: said.docs,
            attributes: said.attributes,
            ty: types.attribute_type(&key, attribute)?,
            domain: types.domain(&attribute.ty),
        });
    }

    Ok(fields)
}
