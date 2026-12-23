//! The rustdoc of generated types: what the migrations document, the `--`
//! comments of their SQL, and the database's comments, types, keys and
//! indexes.
//!
//! SQL and database text is untrusted Markdown: a comment could open a code
//! block, which rustdoc runs as a doctest, or carry raw HTML into the docs.
//! So such a comment is split into trimmed lines with every ASCII punctuation
//! character escaped, and names, types and expressions are written as code
//! spans that no text can close. Every line returned is a single line.

use rupa_migrate::{
    DatabaseColumn, DatabaseForeignKey, DatabaseIndex, DatabaseIndexPart,
    DatabaseReferentialAction, Supplied,
};

use super::model::{Item, ItemKind};
use super::resolve::{label, must_be_written, qualified};

/// The doc lines of an entity or marker.
pub(super) fn item(item: &Item<'_>) -> Vec<String> {
    let table = item.table;
    let mut lines = start(&item.docs, table.docs.as_deref(), table.comment.as_deref());
    let name = code(&label(table));
    let marker = item.kind == ItemKind::Marker;

    lines.push(match item.kind {
        ItemKind::Entity => format!("The table {name}."),
        ItemKind::Marker if table.primary_key.is_empty() => format!(
            "A marker for the table {name}, which has no primary key: its rows can be \
             written, but not read as an entity."
        ),
        ItemKind::Marker => format!(
            "A marker for the table {name}, whose primary key has {} columns, more than an \
             entity can have: its rows can be written, but not read as an entity.",
            table.primary_key.len()
        ),
    });

    if marker && !table.primary_key.is_empty() {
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

    if !item.skipped.is_empty() {
        lines.push(String::new());
        lines.extend(skipped(&item.skipped));
    }

    lines
}

/// The lines naming the columns the options leave out, and why the
/// entity can't insert if one of them must be written.
fn skipped(columns: &[&DatabaseColumn]) -> Vec<String> {
    let required = columns.iter().any(|column| must_be_written(column));
    let mut lines = vec!["Columns left out:".to_owned()];

    lines.extend(columns.iter().map(|column| {
        format!(
            "- {}, of the type {}",
            code(&column.name),
            code(&column.declared)
        )
    }));

    if required {
        lines.push(String::new());
        lines.push(
            "A column left out is `NOT NULL` without a default, so rows can't be inserted \
             through this type."
                .to_owned(),
        );
    }

    lines
}

/// The doc lines of the field of a column or of a composite's attribute,
/// with the base of its domain if it is of one, after the lines `own` of the
/// migrations.
pub(super) fn field(
    own: &[&str],
    column: &DatabaseColumn,
    domain: Option<&DatabaseColumn>,
) -> Vec<String> {
    let mut lines = start(own, column.docs.as_deref(), column.comment.as_deref());
    let supplied = match column.supplied {
        Some(Supplied::Identity) => ", an identity",
        Some(Supplied::Computed) => ", computed",
        Some(Supplied::Default) => ", with a default",
        _ => "",
    };

    let domain = match domain {
        Some(base) => format!(", a domain over {}", code(&base.declared)),
        None => String::new(),
    };

    lines.push(format!(
        "Database type {}{domain}{supplied}.",
        code(&column.declared)
    ));

    lines
}

/// `text` as Markdown text that shows it as written: every ASCII
/// punctuation character is backslash-escaped, so it can't open a code
/// block, a quote, a list or a heading, nor be raw HTML.
pub(super) fn escaped(text: &str) -> String {
    let mut out = String::with_capacity(text.len());

    for c in text.chars() {
        if c.is_ascii_punctuation() {
            out.push('\\');
        }

        out.push(c);
    }

    out
}

/// `text` as a code span: fenced by one backtick more than its longest run
/// of backticks, padded with a space where it starts or ends with a
/// backtick or space, and with its line breaks as the spaces a code span
/// shows them as, so it stays on one line.
pub(super) fn code(text: &str) -> String {
    let longest = text
        .split(|c| c != '`')
        .map(str::len)
        .max()
        .unwrap_or_default();
    let fence = "`".repeat(longest + 1);
    let one_line = text.replace("\r\n", " ").replace(['\n', '\r'], " ");
    let padded = one_line.starts_with(['`', ' ']) || one_line.ends_with(['`', ' ']);
    let pad = if padded { " " } else { "" };

    match one_line.is_empty() {
        true => format!("{fence} {fence}"),
        false => format!("{fence}{pad}{one_line}{pad}{fence}"),
    }
}

/// The first lines of an item's documentation, each part with a blank line
/// after it: `own`, which its migrations give as rustdoc and which are
/// written as they are, then the `--` comment `dashed` of the SQL that makes
/// it and the `stored` comment, both escaped, and only once if they are
/// equal.
pub(super) fn start(own: &[&str], dashed: Option<&str>, stored: Option<&str>) -> Vec<String> {
    let mut lines: Vec<String> = own.iter().map(|line| (*line).to_owned()).collect();
    let dashed = comment(dashed);
    let stored = comment(stored);

    if !lines.is_empty() {
        lines.push(String::new());
    }

    if dashed != stored {
        lines.extend(dashed);
    }

    lines.extend(stored);

    lines
}

/// The lines of a comment, escaped, then a blank one; none of a blank one.
fn comment(comment: Option<&str>) -> Vec<String> {
    let Some(comment) = comment.filter(|comment| !comment.trim().is_empty()) else {
        return Vec::new();
    };
    let mut lines: Vec<String> = comment
        .split("\r\n")
        .flat_map(|line| line.split(['\n', '\r']))
        .map(|line| escaped(line.trim()))
        .collect();

    lines.push(String::new());

    lines
}

fn foreign_key(key: &DatabaseForeignKey) -> String {
    let target = qualified(key.schema.as_deref(), &key.table);
    let on_delete = match key.on_delete {
        DatabaseReferentialAction::NoAction => String::new(),
        action => format!(", on delete {}", action_name(action)),
    };

    format!(
        "- {} references {} {}{on_delete}",
        columns(&key.columns),
        code(&target),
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
            DatabaseIndexPart::Column(column) => code(column),
            DatabaseIndexPart::Prefix { column, length } => code(&format!("{column}({length})")),
            DatabaseIndexPart::Expression(expression) => code(expression),
            _ => "an unknown part".to_owned(),
        })
        .collect();
    let unique = if index.unique { "unique " } else { "" };
    let predicate = match &index.predicate {
        Some(predicate) => format!(" where {}", code(predicate)),
        None => String::new(),
    };

    format!(
        "- {}: {unique}on {}{predicate}",
        code(&index.name),
        parts.join(", ")
    )
}

fn columns(columns: &[String]) -> String {
    let quoted: Vec<String> = columns.iter().map(|column| code(column)).collect();

    format!("({})", quoted.join(", "))
}
