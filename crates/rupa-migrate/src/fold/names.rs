//! How each engine compares names, and the names it gives the keys a
//! migration leaves unnamed.

use super::SchemaObject;
use crate::Engine;

/// The longest PostgreSQL name, in bytes.
const POSTGRES_NAME_BYTES: usize = 63;

/// What a name names, since engines compare some names without case.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Space {
    /// Tables.
    Table,
    /// Enum and composite types.
    Type,
    /// Columns, and the fields of a composite type.
    Column,
    /// Indexes and constraints.
    Key,
    /// The labels of an enum.
    Label,
}

/// Whether `a` and `b` are one name of `space` on `engine`. PostgreSQL
/// compares quoted names exactly; MySQL compares columns and keys without
/// case, and SQLite every name but a label.
pub(super) fn same(engine: Engine, space: Space, a: &str, b: &str) -> bool {
    let caseless = match engine {
        Engine::Postgres => false,
        Engine::MySql => matches!(space, Space::Column | Space::Key),
        Engine::Sqlite => space != Space::Label,
    };

    if caseless {
        a.eq_ignore_ascii_case(b)
    } else {
        a == b
    }
}

/// Whether `a` and `b` are one object on `engine`.
pub(super) fn same_object(engine: Engine, a: &SchemaObject, b: &SchemaObject) -> bool {
    let same = |space, a: &str, b: &str| same(engine, space, a, b);

    match (a, b) {
        (
            SchemaObject::Table { schema, name },
            SchemaObject::Table {
                schema: other,
                name: named,
            },
        ) => schema == other && same(Space::Table, name, named),
        (
            SchemaObject::Type { schema, name },
            SchemaObject::Type {
                schema: other,
                name: named,
            },
        ) => schema == other && same(Space::Type, name, named),
        (
            SchemaObject::Column { table, column },
            SchemaObject::Column {
                table: other,
                column: named,
            },
        ) => same(Space::Table, table, other) && same(Space::Column, column, named),
        (SchemaObject::Index { table, name }, SchemaObject::Index { table: t, name: n })
        | (
            SchemaObject::Constraint { table, name },
            SchemaObject::Constraint { table: t, name: n },
        ) => same(Space::Table, table, t) && same(Space::Key, name, n),
        (SchemaObject::Label { ty, label }, SchemaObject::Label { ty: t, label: l }) => {
            same(Space::Type, ty, t) && same(Space::Label, label, l)
        }
        (SchemaObject::Attribute { ty, name }, SchemaObject::Attribute { ty: t, name: n }) => {
            same(Space::Type, ty, t) && same(Space::Column, name, n)
        }
        _ => false,
    }
}

/// PostgreSQL's name for an unnamed key: `name1_name2_label`, the longer
/// part shortened first to fit 63 bytes, and the label numbered from 1 while
/// `taken` says the name is in use.
pub(super) fn postgres(
    name1: &str,
    name2: &str,
    label: &str,
    taken: impl Fn(&str) -> bool,
) -> String {
    let mut name = object_name(name1, name2, label);
    let mut pass = 0;

    while taken(&name) {
        pass += 1;
        name = object_name(name1, name2, &format!("{label}{pass}"));
    }

    name
}

/// `name1_name2_label`, cut as PostgreSQL's `makeObjectName` cuts it.
fn object_name(name1: &str, name2: &str, label: &str) -> String {
    let available = POSTGRES_NAME_BYTES.saturating_sub(label.len() + 2);
    let (mut first, mut second) = (name1.len(), name2.len());

    while first + second > available {
        if first > second {
            first -= 1;
        } else {
            second -= 1;
        }
    }

    format!("{}_{}_{label}", clip(name1, first), clip(name2, second))
}

/// The longest start of `name` of at most `bytes` bytes.
fn clip(name: &str, bytes: usize) -> &str {
    let mut end = bytes;

    while !name.is_char_boundary(end) {
        end -= 1;
    }

    &name[..end]
}

/// MySQL's name for an index named after `base`: `base`, else `base_2`,
/// `base_3` and on while `taken` says the name is in use.
pub(super) fn mysql_index(base: &str, taken: impl Fn(&str) -> bool) -> String {
    let mut name = base.to_owned();
    let mut number = 1;

    while taken(&name) {
        number += 1;
        name = format!("{base}_{number}");
    }

    name
}

/// MySQL's name for the next unnamed foreign key of `table`, whose keys are
/// named `existing`: `table_ibfk_N`, one past the highest `N` there.
pub(super) fn mysql_foreign_key<'a>(
    table: &str,
    existing: impl Iterator<Item = &'a str>,
) -> String {
    let prefix = mysql_foreign_key_prefix(table);
    let highest = existing
        .filter_map(|name| name.strip_prefix(&prefix)?.parse::<u32>().ok())
        .max()
        .unwrap_or(0);

    format!("{prefix}{}", highest + 1)
}

/// The start of the names MySQL gives the unnamed foreign keys of `table`,
/// which it renames with the table.
pub(super) fn mysql_foreign_key_prefix(table: &str) -> String {
    format!("{table}_ibfk_")
}
