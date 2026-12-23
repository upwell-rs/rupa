//! The fields of an entity or marker: each kept column's name, type,
//! attributes and part in the id.

use std::collections::HashMap;

use rupa_migrate::{DatabaseColumn, DatabaseTable, Supplied};

use super::model::{Field, IdKind, ItemKind};
use super::text::Site;
use super::types::Types;
use super::{ColumnOptions, Named, SchemaError, TableOptions, names, text};

/// The fields of `table`, and the columns the options leave out.
pub(super) fn fields<'a>(
    table: &'a DatabaseTable,
    label: &str,
    options: &TableOptions,
    kind: ItemKind,
    types: &Types<'a>,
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
        let (ty, json) = types.column_type(label, column, options.ty.as_deref())?;
        let generated = options.generated.unwrap_or(column.supplied.is_some());
        let id = id(table, column, kind, generated);
        let site = Site::column("ColumnOptions::attribute", label, &column.name);
        let said = types.said.column(label, &column.name)?;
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
            domain: types.domain(&column.ty),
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
