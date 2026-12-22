//! A schema and its options, resolved into the items to write.

use std::collections::HashMap;

use rupa_migrate::schema::ColumnType;
use rupa_migrate::{DatabaseColumn, DatabaseColumnType, DatabaseSchema, DatabaseTable, Supplied};

use super::model::{Field, Item};
use super::{
    Capabilities, ColumnOptions, Named, SchemaError, SchemaOptions, TableOptions, names, rust_type,
    text,
};

/// The most id columns an entity can have.
const MAX_ID_COLUMNS: usize = 4;

/// Derives every entity has.
const BUILT_IN: [&str; 3] = ["Debug", "Clone", "Entity"];

/// How the options name `table`: `table`, or `schema.table`.
pub(super) fn label(table: &DatabaseTable) -> String {
    match &table.schema {
        Some(schema) => format!("{schema}.{}", table.name),
        None => table.name.clone(),
    }
}

/// The items for the tables of `schema` that `options` doesn't skip, in
/// the schema's order, without their keys.
pub(super) fn items<'a>(
    schema: &'a DatabaseSchema,
    options: &'a SchemaOptions,
) -> Result<Vec<Item<'a>>, SchemaError> {
    if options.engine != schema.engine {
        return Err(SchemaError::Engine {
            options: options.engine,
            schema: schema.engine,
        });
    }

    let labels: Vec<String> = schema.tables.iter().map(label).collect();

    check_names(schema, options, &labels)?;

    let shared = Shared::new(options)?;
    let mut items: Vec<Item<'a>> = Vec::new();
    let mut taken: HashMap<String, &str> = HashMap::new();

    for (table, label) in schema.tables.iter().zip(&labels) {
        if options.skip.contains(label) {
            continue;
        }

        let table_options = options
            .tables
            .iter()
            .find(|(name, _)| name == label)
            .map(|(_, table_options)| table_options);
        let item = item(table, label, table_options, &shared)?;

        if let Some(first) = taken.insert(item.name.clone(), label) {
            return Err(SchemaError::Collision {
                what: Named::Table,
                rust: item.name,
                first: first.to_owned(),
                second: label.clone(),
                option: "TableOptions::name",
            });
        }

        items.push(item);
    }

    Ok(items)
}

/// Refuses options that name a table or column the schema doesn't have, or
/// a table that is skipped.
fn check_names(
    schema: &DatabaseSchema,
    options: &SchemaOptions,
    labels: &[String],
) -> Result<(), SchemaError> {
    if let Some(unknown) = options.skip.iter().find(|name| !labels.contains(name)) {
        return Err(SchemaError::UnknownTable(unknown.clone()));
    }

    for (name, table_options) in &options.tables {
        let Some(position) = labels.iter().position(|label| label == name) else {
            return Err(SchemaError::UnknownTable(name.clone()));
        };

        if options.skip.contains(name) {
            return Err(SchemaError::SkippedTable(name.clone()));
        }

        let table = &schema.tables[position];

        if let Some((column, _)) = table_options
            .columns
            .iter()
            .find(|(column, _)| !table.columns.iter().any(|c| c.name == *column))
        {
            return Err(SchemaError::UnknownColumn {
                table: name.clone(),
                column: column.clone(),
            });
        }
    }

    Ok(())
}

/// What the options give every table, parsed once.
struct Shared<'a> {
    options: &'a SchemaOptions,
    derives: Vec<(String, String)>,
    attributes: Vec<String>,
    database_types: Vec<(&'a str, String)>,
}

impl<'a> Shared<'a> {
    fn new(options: &'a SchemaOptions) -> Result<Self, SchemaError> {
        let derives = options
            .derives
            .iter()
            .map(|path| text::derive("`SchemaOptions::derive`", path))
            .collect::<Result<_, _>>()?;
        let attributes = options
            .attributes
            .iter()
            .map(|attribute| text::attributes("`SchemaOptions::attribute`", attribute))
            .collect::<Result<_, _>>()?;
        let database_types = options
            .database_types
            .iter()
            .map(|(declared, rust)| {
                let option = format!("`SchemaOptions::database_type` for `{declared}`");

                Ok((declared.as_str(), text::rust_type(&option, rust)?))
            })
            .collect::<Result<_, SchemaError>>()?;

        Ok(Self {
            options,
            derives,
            attributes,
            database_types,
        })
    }
}

fn item<'a>(
    table: &'a DatabaseTable,
    label: &str,
    options: Option<&TableOptions>,
    shared: &Shared<'_>,
) -> Result<Item<'a>, SchemaError> {
    let default = TableOptions::new();
    let options = options.unwrap_or(&default);
    let entity = (1..=MAX_ID_COLUMNS).contains(&table.primary_key.len());
    let own_derives = !options.derives.is_empty() || !options.attributes.is_empty();
    let column_attributes = options
        .columns
        .iter()
        .any(|(_, c)| !c.attributes.is_empty());

    if !entity && (own_derives || options.capabilities.is_some() || column_attributes) {
        return Err(SchemaError::Marker(label.to_owned()));
    }

    let name = match &options.name {
        Some(name) => text::identifier(&format!("`TableOptions::name` of `{label}`"), name)?,
        None => names::type_name(&table.name).ok_or_else(|| SchemaError::NoName {
            what: Named::Table,
            name: label.to_owned(),
            option: "TableOptions::name",
        })?,
    };
    let fields = fields(table, label, options, entity, shared)?;
    let mut capabilities = options.capabilities.unwrap_or(shared.options.capabilities);

    if !fields.iter().any(|field| !field.id && !field.generated) {
        capabilities = capabilities.without(Capabilities::UPDATE);
    }

    let (derives, attributes) = match entity {
        true => decorations(label, options, shared)?,
        false => (Vec::new(), Vec::new()),
    };

    Ok(Item {
        table,
        name,
        entity,
        capabilities,
        derives,
        attributes,
        fields,
        foreign_keys: Vec::new(),
        unique_keys: None,
        documented: Vec::new(),
    })
}

/// The derives and attributes of an entity: the schema's, then the
/// table's, each derive once.
fn decorations(
    label: &str,
    options: &TableOptions,
    shared: &Shared<'_>,
) -> Result<(Vec<String>, Vec<String>), SchemaError> {
    let option = format!("`TableOptions::derive` of `{label}`");
    let own = options
        .derives
        .iter()
        .map(|path| text::derive(&option, path))
        .collect::<Result<Vec<_>, _>>()?;
    let mut seen: Vec<&str> = BUILT_IN.to_vec();
    let mut derives = Vec::new();

    for (path, last) in shared.derives.iter().chain(&own) {
        if !seen.contains(&last.as_str()) {
            seen.push(last);
            derives.push(path.clone());
        }
    }

    let option = format!("`TableOptions::attribute` of `{label}`");
    let mut attributes = shared.attributes.clone();

    for attribute in &options.attributes {
        attributes.push(text::attributes(&option, attribute)?);
    }

    Ok((derives, attributes))
}

fn fields<'a>(
    table: &'a DatabaseTable,
    label: &str,
    options: &TableOptions,
    entity: bool,
    shared: &Shared<'_>,
) -> Result<Vec<Field<'a>>, SchemaError> {
    let default = ColumnOptions::new();
    let single_id = table.primary_key.len() == 1;
    let mut fields: Vec<Field<'a>> = Vec::new();
    let mut taken: HashMap<String, &str> = HashMap::new();

    for column in &table.columns {
        let path = format!("{label}.{}", column.name);
        let options = options
            .columns
            .iter()
            .find(|(name, _)| *name == column.name)
            .map_or(&default, |(_, options)| options);
        let name = match &options.name {
            Some(name) => text::identifier(&format!("`ColumnOptions::name` of `{path}`"), name)?,
            None => names::field_name(&column.name).ok_or_else(|| SchemaError::NoName {
                what: Named::Column,
                name: path.clone(),
                option: "ColumnOptions::name",
            })?,
        };

        if let Some(first) = taken.insert(names::unraw(&name).to_owned(), &column.name) {
            return Err(SchemaError::Collision {
                what: Named::Column,
                rust: name,
                first: format!("{label}.{first}"),
                second: path,
                option: "ColumnOptions::name",
            });
        }

        let (ty, json) = field_type(table, column, options, shared, &path)?;
        let id = entity && table.primary_key.contains(&column.name);
        let generated = options.generated.unwrap_or(column.supplied.is_some());
        let identity = id && single_id && generated && column.supplied == Some(Supplied::Identity);
        let option = format!("`ColumnOptions::attribute` of `{path}`");
        let attributes = options
            .attributes
            .iter()
            .map(|attribute| text::attributes(&option, attribute))
            .collect::<Result<_, _>>()?;

        fields.push(Field {
            column,
            name,
            ty,
            json,
            id,
            identity,
            generated,
            references: None,
            attributes,
        });
    }

    Ok(fields)
}

/// The field type of `column`, and whether it is a JSON column of a type the
/// options set: from its column options, the schema's database types, or
/// the type table, in that order.
fn field_type(
    table: &DatabaseTable,
    column: &DatabaseColumn,
    options: &ColumnOptions,
    shared: &Shared<'_>,
    path: &str,
) -> Result<(String, bool), SchemaError> {
    let json = column.ty == DatabaseColumnType::Known(ColumnType::Json);

    if let Some(ty) = &options.ty {
        let ty = text::rust_type(&format!("`ColumnOptions::ty` of `{path}`"), ty)?;

        return Ok((ty, json));
    }

    if let Some((_, ty)) = shared
        .database_types
        .iter()
        .find(|(declared, _)| declared.eq_ignore_ascii_case(&column.declared))
    {
        return Ok((ty.clone(), json));
    }

    rust_type::field_type(&column.ty)
        .map(|ty| (ty, false))
        .ok_or_else(|| SchemaError::UnmappedType {
            table: label(table),
            column: column.name.clone(),
            declared: column.declared.clone(),
        })
}
