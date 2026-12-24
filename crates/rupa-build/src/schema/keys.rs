//! Foreign and unique keys of generated entities.
//!
//! A foreign key onto a generated entity's primary key becomes a
//! `references` or `foreign_key(..)` when the field types match the ids';
//! every other one is only documented. `unique_keys(..)` promises to list
//! every unique key, so it is written only when each can be named there.

use rupa_migrate::{DatabaseForeignKey, DatabaseIndexPart, DatabaseTable};

use super::model::{Item, ItemKind};
use super::names;

/// Fills in the keys of `items`.
pub(super) fn resolve(items: &mut [Item<'_>]) {
    for index in 0..items.len() {
        let mut relations: Vec<String> = Vec::new();
        let entity = items[index].kind == ItemKind::Entity;

        for key in &items[index].table.foreign_keys {
            if !(entity && reference(items, index, key, &mut relations)) {
                items[index].documented.push(key);
            }
        }

        if entity {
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
        item.kind == ItemKind::Entity
            && item.table.name == key.table
            && item.table.schema == key.schema
    }) else {
        return false;
    };
    let Some((fields, target_name)) = pairs(&items[target], &items[index], key) else {
        return false;
    };

    match fields.as_slice() {
        [(field, column)] => single(&mut items[index], field, column, target_name, relations),
        _ => {
            let names: Vec<&str> = fields.iter().map(|(field, _)| field.as_str()).collect();
            let option = composite(&names, key, &target_name, relations);

            items[index].foreign_keys.push(option);

            true
        }
    }
}

/// The source fields of `key` and the columns they are for, in the order of
/// the target's `#[id]` fields, which `ID_COLUMNS` follows and the derive
/// pairs them by; and the target's name. `None` if the key doesn't cover
/// the target's ids with fields of their types.
///
/// The names are cloned because the source item is changed next, while
/// `items` is borrowed whole.
fn pairs<'k>(
    target: &Item<'_>,
    source: &Item<'_>,
    key: &'k DatabaseForeignKey,
) -> Option<(Vec<(String, &'k str)>, String)> {
    let pairs: Vec<(String, &str)> = target
        .fields
        .iter()
        .filter(|id| id.id.is_some())
        .map(|id| {
            let position = key.references.iter().position(|r| *r == id.column.name)?;
            let column = key.columns.get(position)?;
            let field = source.field(column)?;

            (field.ty == id.ty).then(|| (field.name.clone(), column.as_str()))
        })
        .collect::<Option<_>>()?;

    (pairs.len() == key.references.len()).then(|| (pairs, target.name.clone()))
}

/// Writes `references = target` on the field of `column`, unless it holds
/// one already.
fn single(
    source: &mut Item<'_>,
    field: &str,
    column: &str,
    target: String,
    relations: &mut Vec<String>,
) -> bool {
    let unraw = names::unraw(field);
    let default = unraw
        .strip_suffix("_id")
        .filter(|base| !base.is_empty())
        .unwrap_or(unraw);
    let Some(field) = source
        .fields
        .iter_mut()
        .find(|f| f.column.name == column && f.references.is_none())
    else {
        return false;
    };
    let relation = relation(relations, &[default, unraw]);
    let named = (relation != default).then_some(relation);

    field.references = Some((target, named));

    true
}

/// The `foreign_key(..)` option of a key of the source `fields`.
fn composite(
    fields: &[&str],
    key: &DatabaseForeignKey,
    target: &str,
    relations: &mut Vec<String>,
) -> String {
    let joined = fields
        .iter()
        .map(|f| names::unraw(f))
        .collect::<Vec<_>>()
        .join("_");
    let base = names::field_name(&key.table).unwrap_or_default();
    let relation = relation(relations, &[names::unraw(&base), &joined]);

    format!(
        "foreign_key(fields = ({}), references = {target}, relation = {relation})",
        fields.join(", ")
    )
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
    let mut written: Vec<(Option<&str>, Vec<&str>)> = Vec::new();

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

    for (name, columns) in keys {
        let duplicate = same(&columns, &primary_key(table))
            || written.iter().any(|(_, other)| same(&columns, other));

        if !duplicate {
            written.push((name, columns));
        }
    }

    match written.is_empty() {
        true => None,
        false => rendered(item, &written),
    }
}

/// `keys` as `unique_keys(..)` writes them, if each column has a field.
fn rendered(item: &Item<'_>, keys: &[(Option<&str>, Vec<&str>)]) -> Option<String> {
    let rendered: Vec<String> = keys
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
        .collect::<Option<_>>()?;

    Some(rendered.join(", "))
}

fn primary_key(table: &DatabaseTable) -> Vec<&str> {
    table.primary_key.iter().map(String::as_str).collect()
}

/// Whether `a` and `b` hold the same columns, in any order.
fn same(a: &[&str], b: &[&str]) -> bool {
    a.len() == b.len() && a.iter().all(|column| b.contains(column))
}
