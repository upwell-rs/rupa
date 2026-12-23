//! A schema and its options, resolved into the items to write.

use std::borrow::Cow;
use std::collections::HashMap;

use rupa_migrate::{DatabaseColumn, DatabaseSchema, DatabaseTable, DatabaseType, Supplied};

use super::model::{Field, IdKind, Item, ItemKind};
use super::text::{Derive, Site};
use super::types::Types;
use super::{
    Capabilities, ColumnOptions, Named, SchemaError, SchemaOptions, TableOptions, derives, names,
    text,
};

/// The most id columns an entity can have.
const MAX_ID_COLUMNS: usize = 4;

/// `name`, in `schema` if there is one: `schema.name`.
pub(super) fn qualified<'a>(schema: Option<&str>, name: &'a str) -> Cow<'a, str> {
    match schema {
        Some(schema) => Cow::Owned(format!("{schema}.{name}")),
        None => Cow::Borrowed(name),
    }
}

/// How the options name `ty`: `type`, or `schema.type`.
pub(super) fn type_key(ty: &DatabaseType) -> Cow<'_, str> {
    qualified(ty.schema.as_deref(), &ty.name)
}

/// Whether a row can't be inserted without a value for `column`: it is
/// `NOT NULL` and the database supplies no value.
pub(super) const fn must_be_written(column: &DatabaseColumn) -> bool {
    !column.nullable && column.supplied.is_none()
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
    let said = shared.types.said.table(label)?;
    let (fields, skipped) = fields(table, label, options, kind, shared)?;
    let given = said.has_attributes() || fields.iter().any(|field| !field.attributes.is_empty());

    if kind == ItemKind::Marker && given {
        return Err(SchemaError::Marker(label.to_owned()));
    }

    let capabilities = capabilities(
        options
            .capabilities
            .or(said.capabilities)
            .unwrap_or(shared.options.capabilities),
        &fields,
        &skipped,
    );
    let (derives, attributes) = match kind {
        ItemKind::Entity => (
            derives::entity(label, options, &shared.derives, &said.derives)?,
            attributes(label, options, shared, said.attributes)?,
        ),
        ItemKind::Marker => (Vec::new(), Vec::new()),
    };

    Ok(Item {
        table,
        name,
        kind,
        docs: said.docs,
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

/// `chosen`, without `UPDATE` if no field can be changed, and without
/// `INSERT` if a column left out of `fields` must be written.
fn capabilities(
    chosen: Capabilities,
    fields: &[Field<'_>],
    skipped: &[&DatabaseColumn],
) -> Capabilities {
    let updatable = fields
        .iter()
        .any(|field| field.id.is_none() && !field.generated);
    let insertable = !skipped.iter().any(|column| must_be_written(column));
    let no_update = match updatable {
        true => Capabilities::NONE,
        false => Capabilities::UPDATE,
    };
    let no_insert = match insertable {
        true => Capabilities::NONE,
        false => Capabilities::INSERT,
    };

    chosen.without(no_update | no_insert)
}

/// The attributes of an entity: the schema's, then the migrations', `said`,
/// then the table's.
///
/// The schema's are cloned because they are written on every entity.
fn attributes(
    label: &str,
    options: &TableOptions,
    shared: &Shared<'_, '_>,
    said: Vec<String>,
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
        .chain(said)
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
        let said = shared.types.said.column(label, &column.name)?;
        let own = options
            .attributes
            .iter()
            .map(|attribute| text::attributes(site, attribute));
        let attributes = said
            .attributes
            .into_iter()
            .map(Ok)
            .chain(own)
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
            docs: said.docs,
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
