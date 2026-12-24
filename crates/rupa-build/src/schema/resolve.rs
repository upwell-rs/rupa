//! A schema and its options, resolved into the items to write.

use std::borrow::Cow;
use std::collections::HashMap;

use rupa_migrate::schema::ColumnType;
use rupa_migrate::{DatabaseColumn, DatabaseColumnType, DatabaseSchema, DatabaseTable, Supplied};

use super::model::{Field, IdKind, Item, ItemKind};
use super::text::{Derive, Site};
use super::{
    Capabilities, ColumnOptions, Named, SchemaError, SchemaOptions, TableOptions, names, rust_type,
    text,
};

/// The most id columns an entity can have.
const MAX_ID_COLUMNS: usize = 4;

/// The derives every entity has: their name, the path rupa writes, and the
/// paths, as [`Derive::path`] joins them, that name the same derive.
pub(super) const BUILT_IN: [(&str, &str, &[&str]); 3] = [
    (
        "Debug",
        "::std::fmt::Debug",
        &["Debug", "std::fmt::Debug", "core::fmt::Debug"],
    ),
    (
        "Clone",
        "::std::clone::Clone",
        &["Clone", "std::clone::Clone", "core::clone::Clone"],
    ),
    (
        "Entity",
        "__rupa::Entity",
        &["Entity", "rupa::Entity", "__rupa::Entity"],
    ),
];

/// `name`, in `schema` if there is one: `schema.name`.
pub(super) fn qualified<'a>(schema: Option<&str>, name: &'a str) -> Cow<'a, str> {
    match schema {
        Some(schema) => Cow::Owned(format!("{schema}.{name}")),
        None => Cow::Borrowed(name),
    }
}

/// How the options name `table`: `table`, or `schema.table`.
pub(super) fn label(table: &DatabaseTable) -> String {
    qualified(table.schema.as_deref(), &table.name).into_owned()
}

/// The items for the tables of `schema` that `options` doesn't skip, in
/// the schema's order, without their keys.
pub(super) fn items<'a>(
    schema: &'a DatabaseSchema,
    options: &'a SchemaOptions,
) -> Result<Vec<Item<'a>>, SchemaError> {
    let labels = labels(schema, options)?;
    let shared = Shared::new(options)?;
    let mut items: Vec<Item<'a>> = Vec::new();
    let mut taken: HashMap<String, &str> = HashMap::new();
    let kept = schema
        .tables
        .iter()
        .zip(&labels)
        .filter(|(_, label)| !options.skip.contains(label));

    for (table, label) in kept {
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

/// How the options name each table of `schema`, once `options` are found
/// to be for its engine, and to name no table or column it doesn't have nor
/// a table that is skipped.
fn labels(schema: &DatabaseSchema, options: &SchemaOptions) -> Result<Vec<String>, SchemaError> {
    let labels: Vec<String> = schema.tables.iter().map(label).collect();

    if options.engine != schema.engine {
        return Err(SchemaError::Engine {
            options: options.engine,
            schema: schema.engine,
        });
    }

    if let Some(unknown) = options.skip.iter().find(|name| !labels.contains(name)) {
        return Err(SchemaError::UnknownTable(unknown.clone()));
    }

    for (name, table_options) in &options.tables {
        let Some(position) = labels.iter().position(|label| label == name) else {
            return Err(SchemaError::UnknownTable(name.clone()));
        };
        let table = &schema.tables[position];

        if options.skip.contains(name) {
            return Err(SchemaError::SkippedTable(name.clone()));
        }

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

    Ok(labels)
}

/// What the options give every table, parsed once.
struct Shared<'a> {
    options: &'a SchemaOptions,
    derives: Vec<Derive>,
    attributes: Vec<String>,
    database_types: Vec<(&'a str, String)>,
}

impl<'a> Shared<'a> {
    fn new(options: &'a SchemaOptions) -> Result<Self, SchemaError> {
        let derives = options
            .derives
            .iter()
            .map(|path| text::derive(Site::schema("SchemaOptions::derive"), path))
            .collect::<Result<_, _>>()?;
        let attributes = options
            .attributes
            .iter()
            .map(|attribute| text::attributes(Site::schema("SchemaOptions::attribute"), attribute))
            .collect::<Result<_, _>>()?;
        let database_types = options
            .database_types
            .iter()
            .map(|(declared, rust)| {
                let site = Site::database_type("SchemaOptions::database_type", declared);

                Ok((declared.as_str(), text::rust_type(site, rust)?))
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
    let kind = kind(table, label, options)?;
    let name = match &options.name {
        Some(name) => text::identifier(Site::table("TableOptions::name", label), name)?,
        None => names::type_name(&table.name).ok_or_else(|| SchemaError::NoName {
            what: Named::Table,
            name: label.to_owned(),
            option: "TableOptions::name",
        })?,
    };
    let fields = fields(table, label, options, kind, shared)?;
    let chosen = options.capabilities.unwrap_or(shared.options.capabilities);
    let updatable = fields
        .iter()
        .any(|field| field.id.is_none() && !field.generated);
    let capabilities = match updatable {
        true => chosen,
        false => chosen.without(Capabilities::UPDATE),
    };
    let (derives, attributes) = match kind {
        ItemKind::Entity => (
            derives(label, options, shared)?,
            attributes(label, options, shared)?,
        ),
        ItemKind::Marker => (Vec::new(), Vec::new()),
    };

    Ok(Item {
        table,
        name,
        kind,
        capabilities,
        derives,
        attributes,
        fields,
        foreign_keys: Vec::new(),
        unique_keys: None,
        documented: Vec::new(),
    })
}

/// What `table` becomes. A marker takes no derives, attributes or
/// capabilities, so options that give it any are refused.
fn kind(
    table: &DatabaseTable,
    label: &str,
    options: &TableOptions,
) -> Result<ItemKind, SchemaError> {
    let own_derives = !options.derives.is_empty() || !options.attributes.is_empty();
    let column_attributes = options
        .columns
        .iter()
        .any(|(_, c)| !c.attributes.is_empty());

    if (1..=MAX_ID_COLUMNS).contains(&table.primary_key.len()) {
        return Ok(ItemKind::Entity);
    }

    if own_derives || options.capabilities.is_some() || column_attributes {
        return Err(SchemaError::Marker(label.to_owned()));
    }

    Ok(ItemKind::Marker)
}

/// The derives of an entity: the schema's, then the table's, each once.
///
/// The paths are cloned because the schema's derives are written on every
/// entity.
fn derives(
    label: &str,
    options: &TableOptions,
    shared: &Shared<'_>,
) -> Result<Vec<String>, SchemaError> {
    let site = Site::table("TableOptions::derive", label);
    let own = options
        .derives
        .iter()
        .map(|path| text::derive(site, path))
        .collect::<Result<Vec<_>, _>>()?;
    let mut kept: Vec<&Derive> = Vec::new();

    for derive in shared.derives.iter().chain(&own) {
        if !repeated(&kept, derive)? {
            kept.push(derive);
        }
    }

    Ok(kept.iter().map(|derive| derive.written.clone()).collect())
}

/// Whether `derive` is one rupa writes or one of `kept`, which is written
/// once. Another derive of the same name is refused, since one would hide
/// the other.
fn repeated(kept: &[&Derive], derive: &Derive) -> Result<bool, SchemaError> {
    let clash = |first: &str| SchemaError::DeriveClash {
        first: first.to_owned(),
        second: derive.written.clone(),
    };

    if let Some((_, written, paths)) = BUILT_IN.iter().find(|(name, ..)| *name == derive.name) {
        return match paths.contains(&derive.path.as_str()) {
            true => Ok(true),
            false => Err(clash(written)),
        };
    }

    match kept.iter().find(|other| other.name == derive.name) {
        Some(other) if other.path == derive.path => Ok(true),
        Some(other) => Err(clash(&other.written)),
        None => Ok(false),
    }
}

/// The attributes of an entity: the schema's, then the table's.
///
/// The schema's are cloned because they are written on every entity.
fn attributes(
    label: &str,
    options: &TableOptions,
    shared: &Shared<'_>,
) -> Result<Vec<String>, SchemaError> {
    let site = Site::table("TableOptions::attribute", label);
    let own = options
        .attributes
        .iter()
        .map(|attribute| text::attributes(site, attribute));

    shared
        .attributes
        .iter()
        .cloned()
        .map(Ok)
        .chain(own)
        .collect()
}

fn fields<'a>(
    table: &'a DatabaseTable,
    label: &str,
    options: &TableOptions,
    kind: ItemKind,
    shared: &Shared<'_>,
) -> Result<Vec<Field<'a>>, SchemaError> {
    let default = ColumnOptions::new();
    let mut fields: Vec<Field<'a>> = Vec::new();
    let mut taken: HashMap<String, &str> = HashMap::new();

    for column in &table.columns {
        let options = options
            .columns
            .iter()
            .find(|(name, _)| *name == column.name)
            .map_or(&default, |(_, options)| options);
        let name = match &options.name {
            Some(name) => text::identifier(
                Site::column("ColumnOptions::name", label, &column.name),
                name,
            )?,
            None => names::field_name(&column.name).ok_or_else(|| SchemaError::NoName {
                what: Named::Column,
                name: format!("{label}.{}", column.name),
                option: "ColumnOptions::name",
            })?,
        };
        let (ty, json) = field_type(label, column, options, shared)?;
        let generated = options.generated.unwrap_or(column.supplied.is_some());
        let id = id(table, column, kind, generated);
        let site = Site::column("ColumnOptions::attribute", label, &column.name);
        let attributes = options
            .attributes
            .iter()
            .map(|attribute| text::attributes(site, attribute))
            .collect::<Result<_, _>>()?;

        if let Some(first) = taken.insert(names::unraw(&name).to_owned(), &column.name) {
            return Err(SchemaError::Collision {
                what: Named::Column,
                rust: name,
                first: format!("{label}.{first}"),
                second: format!("{label}.{}", column.name),
                option: "ColumnOptions::name",
            });
        }

        fields.push(Field {
            column,
            name,
            ty,
            json,
            id,
            generated,
            references: None,
            attributes,
        });
    }

    Ok(fields)
}

/// How `column` of `table` is an id of what `table` becomes, if it is one.
/// A generated identity that is the single id is written as generated.
fn id(
    table: &DatabaseTable,
    column: &DatabaseColumn,
    kind: ItemKind,
    generated: bool,
) -> Option<IdKind> {
    let key = kind == ItemKind::Entity && table.primary_key.contains(&column.name);
    let identity =
        table.primary_key.len() == 1 && generated && column.supplied == Some(Supplied::Identity);

    match (key, identity) {
        (false, _) => None,
        (true, true) => Some(IdKind::Identity),
        (true, false) => Some(IdKind::Id),
    }
}

/// The field type of `column`, and whether it is a JSON column of a type the
/// options set: from its column options, the schema's database types, or
/// the type table, in that order.
///
/// A database type's Rust type is cloned because every column of that type
/// gets it.
fn field_type(
    label: &str,
    column: &DatabaseColumn,
    options: &ColumnOptions,
    shared: &Shared<'_>,
) -> Result<(String, bool), SchemaError> {
    let json = column.ty == DatabaseColumnType::Known(ColumnType::Json);

    if let Some(ty) = &options.ty {
        let ty = text::rust_type(Site::column("ColumnOptions::ty", label, &column.name), ty)?;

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
            table: label.to_owned(),
            column: column.name.clone(),
            declared: column.declared.clone(),
        })
}
