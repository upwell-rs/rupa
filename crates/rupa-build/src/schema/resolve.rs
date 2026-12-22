//! A schema and its options, resolved into the items to write.

use std::borrow::Cow;
use std::collections::HashMap;

use rupa_migrate::{DatabaseColumn, DatabaseSchema, DatabaseTable, Supplied};

use super::model::{Field, IdKind, Item, ItemKind};
use super::text::{Derive, Site};
use super::types::Types;
use super::{
    Capabilities, ColumnOptions, Named, SchemaError, SchemaOptions, TableOptions, derives, names,
    text,
};

/// The most id columns an entity can have.
const MAX_ID_COLUMNS: usize = 4;

/// A derive rupa writes: its name, the path rupa writes, and the paths, as
/// [`Derive::path`] joins them, that name the same derive.
pub(super) type BuiltIn = (&'static str, &'static str, &'static [&'static str]);

/// The derives every entity has.
pub(super) const BUILT_IN: [BuiltIn; 3] = [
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
/// the schema's order, without their keys. `labels` name the tables.
pub(super) fn items<'a>(
    schema: &'a DatabaseSchema,
    options: &'a SchemaOptions,
    labels: &[String],
    types: &Types<'a>,
) -> Result<Vec<Item<'a>>, SchemaError> {
    let shared = Shared::new(options, types)?;
    let mut items: Vec<Item<'a>> = Vec::new();
    let mut taken: HashMap<String, &str> = HashMap::new();
    let kept = schema
        .tables
        .iter()
        .zip(labels)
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
pub(super) fn labels(
    schema: &DatabaseSchema,
    options: &SchemaOptions,
) -> Result<Vec<String>, SchemaError> {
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

/// What the options give every table, parsed once, and the types of the
/// schema's enums and composites.
struct Shared<'a, 't> {
    options: &'a SchemaOptions,
    derives: Vec<Derive>,
    attributes: Vec<String>,
    types: &'t Types<'a>,
}

impl<'a, 't> Shared<'a, 't> {
    fn new(options: &'a SchemaOptions, types: &'t Types<'a>) -> Result<Self, SchemaError> {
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

        Ok(Self {
            options,
            derives,
            attributes,
            types,
        })
    }
}

fn item<'a>(
    table: &'a DatabaseTable,
    label: &str,
    options: Option<&TableOptions>,
    shared: &Shared<'a, '_>,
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
    let (fields, skipped) = fields(table, label, options, kind, shared)?;
    let chosen = options.capabilities.unwrap_or(shared.options.capabilities);
    let updatable = fields
        .iter()
        .any(|field| field.id.is_none() && !field.generated);
    let insertable = skipped
        .iter()
        .all(|column| column.nullable || column.supplied.is_some());
    let mut capabilities = chosen;

    if !updatable {
        capabilities = capabilities.without(Capabilities::UPDATE);
    }

    if !insertable {
        capabilities = capabilities.without(Capabilities::INSERT);
    }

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
        skipped,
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
/// The schema's derives are cloned because they are written on every
/// entity.
fn derives(
    label: &str,
    options: &TableOptions,
    shared: &Shared<'_, '_>,
) -> Result<Vec<String>, SchemaError> {
    let site = Site::table("TableOptions::derive", label);
    let given = shared
        .derives
        .iter()
        .cloned()
        .map(Ok)
        .chain(options.derives.iter().map(|path| text::derive(site, path)))
        .collect::<Result<Vec<_>, _>>()?;

    derives::kept(&given, &BUILT_IN)
}

/// Whether `derive` is one of `built_in` or of `kept`, which is written
/// once. Another derive of the same name is refused, since one would hide
/// the other.
pub(super) fn repeated(
    built_in: &[BuiltIn],
    kept: &[&Derive],
    derive: &Derive,
) -> Result<bool, SchemaError> {
    let clash = |first: &str| SchemaError::DeriveClash {
        first: first.to_owned(),
        second: derive.written.clone(),
    };

    if let Some((_, written, paths)) = built_in.iter().find(|(name, ..)| *name == derive.name) {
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
    shared: &Shared<'_, '_>,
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

/// The fields of `table`, and the columns the options leave out.
fn fields<'a>(
    table: &'a DatabaseTable,
    label: &str,
    options: &TableOptions,
    kind: ItemKind,
    shared: &Shared<'a, '_>,
) -> Result<(Vec<Field<'a>>, Vec<&'a DatabaseColumn>), SchemaError> {
    let default = ColumnOptions::new();
    let column_options = |column: &DatabaseColumn| {
        options
            .columns
            .iter()
            .find(|(name, _)| *name == column.name)
            .map_or(&default, |(_, options)| options)
    };
    let (skipped, kept): (Vec<&'a DatabaseColumn>, Vec<&'a DatabaseColumn>) = table
        .columns
        .iter()
        .partition(|column| column_options(column).skip);
    let mut fields: Vec<Field<'a>> = Vec::new();
    let mut taken: HashMap<String, &str> = HashMap::new();

    for column in kept {
        let options = column_options(column);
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
        let (ty, json) = shared
            .types
            .column_type(label, column, options.ty.as_deref())?;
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
            domain: shared.types.domain(&column.ty),
            json,
            id,
            generated,
            references: None,
            attributes,
        });
    }

    Ok((fields, skipped))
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
