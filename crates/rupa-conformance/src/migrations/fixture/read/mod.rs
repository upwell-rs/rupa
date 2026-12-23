//! A schema with everything `read_schema` reads, for each engine, and what it
//! must read.

use std::fmt::{self, Write as _};

use rupa::DialectId;
use rupa::migrate::{
    DatabaseColumn, DatabaseForeignKey, DatabaseIndex, DatabaseSchema, DatabaseTable, DatabaseType,
    DatabaseTypeKind,
};

/// The statements that create the schema on `dialect`.
pub fn setup(dialect: DialectId) -> &'static str {
    match dialect {
        DialectId::Postgres => include_str!("postgres.sql"),
        DialectId::MySql => include_str!("mysql.sql"),
        _ => include_str!("sqlite.sql"),
    }
}

/// What [`describe`] says of the schema on `dialect`.
pub fn expected(dialect: DialectId) -> &'static str {
    match dialect {
        DialectId::Postgres => include_str!("postgres.txt"),
        DialectId::MySql => include_str!("mysql.txt"),
        _ => include_str!("sqlite.txt"),
    }
}

/// Every value of `schema`, a line for each column, key, index and object.
pub fn describe(schema: &DatabaseSchema) -> String {
    let mut out = String::new();

    write_schema(&mut out, schema).expect("a String takes all text");

    out
}

fn write_schema(out: &mut String, schema: &DatabaseSchema) -> fmt::Result {
    for ty in &schema.types {
        write_type(out, ty)?;
    }

    for table in &schema.tables {
        write_table(out, table)?;
    }

    for object in &schema.objects {
        writeln!(out, "{object}")?;
    }

    Ok(())
}

fn write_type(out: &mut String, ty: &DatabaseType) -> fmt::Result {
    write!(out, "type {}", qualified(ty.schema.as_deref(), &ty.name))?;
    write_comment(out, ty.comment.as_deref())?;

    match &ty.kind {
        DatabaseTypeKind::Enum(labels) => writeln!(out, "  enum {labels:?}"),
        DatabaseTypeKind::Composite(attributes) => attributes
            .iter()
            .try_for_each(|attribute| write_column(out, attribute)),
        DatabaseTypeKind::Domain(base) => write_column(out, base),
        other => writeln!(out, "  {other:?}"),
    }
}

fn write_table(out: &mut String, table: &DatabaseTable) -> fmt::Result {
    write!(
        out,
        "table {}",
        qualified(table.schema.as_deref(), &table.name)
    )?;
    write_comment(out, table.comment.as_deref())?;

    for column in &table.columns {
        write_column(out, column)?;
    }

    writeln!(out, "  primary {:?}", table.primary_key)?;

    for unique in &table.uniques {
        writeln!(out, "  unique {:?} {:?}", unique.name, unique.columns)?;
    }

    for foreign_key in &table.foreign_keys {
        write_foreign_key(out, foreign_key)?;
    }

    for index in &table.indexes {
        write_index(out, index)?;
    }

    Ok(())
}

fn write_column(out: &mut String, column: &DatabaseColumn) -> fmt::Result {
    write!(
        out,
        "  {} `{}` {:?}",
        column.name, column.declared, column.ty
    )?;

    if !column.nullable {
        write!(out, " not null")?;
    }

    if let Some(supplied) = column.supplied {
        write!(out, " {supplied:?}")?;
    }

    write_comment(out, column.comment.as_deref())
}

fn write_foreign_key(out: &mut String, key: &DatabaseForeignKey) -> fmt::Result {
    writeln!(
        out,
        "  foreign {:?} {:?} -> {} {:?} delete {:?} update {:?}",
        key.name,
        key.columns,
        qualified(key.schema.as_deref(), &key.table),
        key.references,
        key.on_delete,
        key.on_update,
    )
}

fn write_index(out: &mut String, index: &DatabaseIndex) -> fmt::Result {
    let kind = if index.unique {
        "unique index"
    } else {
        "index"
    };

    write!(out, "  {kind} {} {:?}", index.name, index.parts)?;

    match &index.predicate {
        Some(predicate) => writeln!(out, " where {predicate}"),
        None => writeln!(out),
    }
}

/// Ends the line, after the comment if there is one.
fn write_comment(out: &mut String, comment: Option<&str>) -> fmt::Result {
    match comment {
        Some(comment) => writeln!(out, " -- {comment}"),
        None => writeln!(out),
    }
}

fn qualified(schema: Option<&str>, name: &str) -> String {
    schema.map_or_else(|| name.to_owned(), |schema| format!("{schema}.{name}"))
}
