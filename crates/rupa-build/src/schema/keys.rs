//! Foreign and unique keys of generated entities.
//!
//! A foreign key onto a generated entity's primary key becomes a
//! `references` or `foreign_key(..)` when the field types match the ids';
//! every other one is only documented. `unique_keys(..)` promises to list
//! every unique key, so it is written only when each can be named there.

use rupa_migrate::{DatabaseForeignKey, DatabaseIndexPart, DatabaseTable};

use super::model::Item;
use super::names;

/// Fills in the keys of `items`.
pub(super) fn resolve(items: &mut [Item<'_>]) {
    for index in 0..items.len() {
        let mut relations: Vec<String> = Vec::new();

        for key in &items[index].table.foreign_keys {
            let written = match items[index].entity {
                true => reference(items, index, key, &mut relations),
                false => false,
            };

            if !written {
                items[index].documented.push(key);
            }
        }

        if items[index].entity {
            items[index].unique_keys = unique_keys(&items[index]);
        }
    }
}

/// Writes `key` of `items[index]` as a reference, if it refers to a
/// generated entity's primary key with fields of its ids' types.
fn reference(
    items: &mut [Item<'_>],
    index: usize,
    key: &DatabaseForeignKey,
    relations: &mut Vec<String>,
) -> bool {
    let Some(target) = items.iter().position(|item| {
        item.entity && item.table.name == key.table && item.table.schema == key.schema
    }) else {
        return false;
    };
    let target_item = &items[target];
    let source = &items[index];
    let pairs: Option<Vec<(String, &str)>> = target_item
        .table
        .primary_key
        .iter()
        .map(|id| {
            let position = key.references.iter().position(|r| r == id)?;
            let column = key.columns.get(position)?;
            let field = source.field(column)?;
            let id_field = target_item.field(id)?;

            (field.ty == id_field.ty).then(|| (field.name.clone(), column.as_str()))
        })
        .collect();
    let Some(pairs) = pairs.filter(|pairs| pairs.len() == key.references.len()) else {
        return false;
    };
    let target_name = target_item.name.clone();

    if let [(field, column)] = pairs.as_slice() {
        let default = names::unraw(field)
            .strip_suffix("_id")
            .filter(|base| !base.is_empty())
            .unwrap_or(names::unraw(field))
            .to_owned();
        let source = &mut items[index];
        let Some(field) = source.fields.iter_mut().find(|f| f.column.name == *column) else {
            return false;
        };

        if field.references.is_some() {
            return false;
        }

        let relation = relation(relations, &[&default, names::unraw(&field.name)]);

        field.references = Some((target_name, (relation != default).then_some(relation)));

        return true;
    }

    let fields: Vec<&str> = pairs.iter().map(|(field, _)| field.as_str()).collect();
    let joined = fields
        .iter()
        .map(|f| names::unraw(f))
        .collect::<Vec<_>>()
        .join("_");
    let base = names::field_name(&key.table).unwrap_or_default();
    let relation = relation(relations, &[names::unraw(&base), &joined]);

    items[index].foreign_keys.push(format!(
        "foreign_key(fields = ({}), references = {target_name}, relation = {relation})",
        fields.join(", ")
    ));

    true
}

/// The first of `candidates` that is a plain identifier no other relation
/// of the entity has, or the last numbered.
fn relation(taken: &mut Vec<String>, candidates: &[&str]) -> String {
    let free =
        |name: &str, taken: &[String]| names::plain(name) && !taken.iter().any(|t| t == name);
    let last = candidates.last().copied().unwrap_or("relation");
    let chosen = candidates
        .iter()
        .map(|name| (*name).to_owned())
        .find(|name| free(name, taken))
        .unwrap_or_else(|| {
            (2..)
                .map(|n| format!("{last}_{n}"))
                .find(|name| free(name, taken))
                .expect("some numbered name is free")
        });

    taken.push(chosen.clone());

    chosen
}

/// The content of `unique_keys(..)`, if every unique key of the table but
/// its primary key can be named there.
fn unique_keys(item: &Item<'_>) -> Option<String> {
    let table = item.table;
    let mut keys: Vec<(Option<&str>, Vec<&str>)> = table
        .uniques
        .iter()
        .map(|unique| {
            let columns = unique.columns.iter().map(String::as_str).collect();

            (unique.name.as_deref(), columns)
        })
        .collect();

    for index in table.indexes.iter().filter(|index| index.unique) {
        let columns: Option<Vec<&str>> = index
            .parts
            .iter()
            .map(|part| match part {
                DatabaseIndexPart::Column(column) => Some(column.as_str()),
                _ => None,
            })
            .collect();

        match columns {
            Some(columns) if index.predicate.is_none() => keys.push((Some(&index.name), columns)),
            _ => return None,
        }
    }

    let mut written: Vec<(Option<&str>, Vec<&str>)> = Vec::new();

    for (name, columns) in keys {
        let duplicate = same(&columns, &primary_key(table))
            || written.iter().any(|(_, other)| same(&columns, other));

        if !duplicate {
            written.push((name, columns));
        }
    }

    if written.is_empty() {
        return None;
    }

    let rendered: Option<Vec<String>> = written
        .iter()
        .map(|(name, columns)| {
            let fields: Vec<&str> = columns
                .iter()
                .map(|column| item.field(column).map(|field| field.name.as_str()))
                .collect::<Option<_>>()?;

            Some(match (name, fields.as_slice()) {
                (Some(name), _) => format!("{name:?} = ({})", fields.join(", ")),
                (None, [field]) => (*field).to_owned(),
                (None, _) => format!("({})", fields.join(", ")),
            })
        })
        .collect();

    rendered.map(|keys| keys.join(", "))
}

fn primary_key(table: &DatabaseTable) -> Vec<&str> {
    table.primary_key.iter().map(String::as_str).collect()
}

/// Whether `a` and `b` hold the same columns, in any order.
fn same(a: &[&str], b: &[&str]) -> bool {
    a.len() == b.len() && a.iter().all(|column| b.contains(column))
}
