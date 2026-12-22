//! The rustdoc of generated types: the database's comments, types, keys
//! and indexes.

use rupa_migrate::{
    DatabaseColumn, DatabaseForeignKey, DatabaseIndex, DatabaseIndexPart,
    DatabaseReferentialAction, Supplied,
};

use super::model::Item;
use super::resolve::label;

/// The doc lines of an entity or marker.
pub(super) fn item(item: &Item<'_>) -> Vec<String> {
    let table = item.table;
    let mut lines = comment(table.comment.as_deref());
    let name = label(table);

    lines.push(match item.entity {
        true => format!("The table `{name}`."),
        false if table.primary_key.is_empty() => format!(
            "A marker for the table `{name}`, which has no primary key: its rows can be \
             written, but not read as an entity."
        ),
        false => format!(
            "A marker for the table `{name}`, whose primary key has {} columns, more than an \
             entity can have: its rows can be written, but not read as an entity.",
            table.primary_key.len()
        ),
    });

    if !table.primary_key.is_empty() && !item.entity {
        lines.push(String::new());
        lines.push(format!("Primary key: {}.", columns(&table.primary_key)));
    }

    if !item.documented.is_empty() {
        lines.push(String::new());
        lines.push("Foreign keys:".to_owned());
        lines.extend(item.documented.iter().map(|key| foreign_key(key)));
    }

    if item.unique_keys.is_none() && !table.uniques.is_empty() {
        lines.push(String::new());
        lines.push("Unique keys:".to_owned());
        lines.extend(
            table
                .uniques
                .iter()
                .map(|unique| format!("- {}", columns(&unique.columns))),
        );
    }

    if !table.indexes.is_empty() {
        lines.push(String::new());
        lines.push("Indexes:".to_owned());
        lines.extend(table.indexes.iter().map(index));
    }

    lines
}

/// The doc lines of a column's field.
pub(super) fn field(column: &DatabaseColumn) -> Vec<String> {
    let mut lines = comment(column.comment.as_deref());
    let supplied = match column.supplied {
        Some(Supplied::Identity) => ", an identity",
        Some(Supplied::Computed) => ", computed",
        Some(Supplied::Default) => ", with a default",
        _ => "",
    };

    lines.push(format!("Database type `{}`{supplied}.", column.declared));

    lines
}

/// The lines of a stored comment, then a blank one.
fn comment(comment: Option<&str>) -> Vec<String> {
    let Some(comment) = comment.filter(|comment| !comment.trim().is_empty()) else {
        return Vec::new();
    };
    let mut lines: Vec<String> = comment.lines().map(str::to_owned).collect();

    lines.push(String::new());

    lines
}

fn foreign_key(key: &DatabaseForeignKey) -> String {
    let target = match &key.schema {
        Some(schema) => format!("{schema}.{}", key.table),
        None => key.table.clone(),
    };
    let on_delete = match key.on_delete {
        DatabaseReferentialAction::NoAction => String::new(),
        action => format!(", on delete {}", action_name(action)),
    };

    format!(
        "- {} references `{target}` {}{on_delete}",
        columns(&key.columns),
        columns(&key.references)
    )
}

fn action_name(action: DatabaseReferentialAction) -> &'static str {
    match action {
        DatabaseReferentialAction::Restrict => "restrict",
        DatabaseReferentialAction::Cascade => "cascade",
        DatabaseReferentialAction::SetNull => "set null",
        DatabaseReferentialAction::SetDefault => "set default",
        _ => "no action",
    }
}

fn index(index: &DatabaseIndex) -> String {
    let parts: Vec<String> = index
        .parts
        .iter()
        .map(|part| match part {
            DatabaseIndexPart::Column(column) => format!("`{column}`"),
            DatabaseIndexPart::Prefix { column, length } => format!("`{column}({length})`"),
            DatabaseIndexPart::Expression(expression) => format!("`{expression}`"),
            _ => "an unknown part".to_owned(),
        })
        .collect();
    let unique = if index.unique { "unique " } else { "" };
    let predicate = match &index.predicate {
        Some(predicate) => format!(" where `{predicate}`"),
        None => String::new(),
    };

    format!(
        "- `{}`: {unique}on {}{predicate}",
        index.name,
        parts.join(", ")
    )
}

fn columns(columns: &[String]) -> String {
    let quoted: Vec<String> = columns.iter().map(|column| format!("`{column}`")).collect();

    format!("({})", quoted.join(", "))
}
