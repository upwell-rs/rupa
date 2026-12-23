//! Unit tests of the schema generator, with builders for schemas.

use rupa_migrate::schema::ColumnType;
use rupa_migrate::{
    DatabaseColumn, DatabaseColumnType, DatabaseForeignKey, DatabaseIndex, DatabaseIndexPart,
    DatabaseReferentialAction, DatabaseSchema, DatabaseTable, DatabaseType, DatabaseTypeKind,
    DatabaseUnique, Engine, Supplied,
};

use super::*;
use crate::{Error, Migrations};

mod attributes;
mod bits;
mod casing;
mod catalog;
mod changes;
mod comments;
mod errors;
mod history;
mod markdown;
mod names;
mod output;
mod type_errors;
mod types;

/// The source of the types for `schema`, of which the migrations declare
/// nothing.
fn generate(schema: &DatabaseSchema, options: &SchemaOptions) -> Result<String, SchemaError> {
    source::generate(
        schema,
        options,
        &declared::Declared::default(),
        &mut Vec::new(),
    )
}

/// A `NOT NULL` column of `ty`, declared `declared`.
fn column(name: &str, declared: &str, ty: ColumnType) -> DatabaseColumn {
    let mut column = DatabaseColumn::new(name, declared, DatabaseColumnType::Known(ty));

    column.nullable = false;

    column
}

/// `column`, nullable.
fn nullable(name: &str, declared: &str, ty: ColumnType) -> DatabaseColumn {
    DatabaseColumn::new(name, declared, DatabaseColumnType::Known(ty))
}

/// `column`, supplied by the database as `supplied`.
fn supplied(mut column: DatabaseColumn, supplied: Supplied) -> DatabaseColumn {
    column.supplied = Some(supplied);

    column
}

/// The `bigint` identity `id`.
fn identity() -> DatabaseColumn {
    supplied(
        column("id", "bigint", ColumnType::BigInt),
        Supplied::Identity,
    )
}

/// The table `name` with `columns`, keyed by `primary_key`.
fn table(name: &str, columns: Vec<DatabaseColumn>, primary_key: &[&str]) -> DatabaseTable {
    let mut table = DatabaseTable::new(name);

    table.columns = columns;
    table.primary_key = strings(primary_key);

    table
}

/// A foreign key from `columns` onto `references` of `target`.
fn foreign_key(columns: &[&str], target: &str, references: &[&str]) -> DatabaseForeignKey {
    DatabaseForeignKey::new(strings(columns), target, strings(references))
}

fn strings(names: &[&str]) -> Vec<String> {
    names.iter().map(|name| (*name).to_owned()).collect()
}

/// A PostgreSQL schema of `tables`.
fn postgres(tables: Vec<DatabaseTable>) -> DatabaseSchema {
    let mut schema = DatabaseSchema::new(Engine::Postgres);

    schema.tables = tables;

    schema
}

/// A nullable column of the declared type `ty`, in `schema` if given.
fn of_type(name: &str, schema: Option<&str>, ty: &str) -> DatabaseColumn {
    let declared = match schema {
        Some(schema) => format!("{schema}.{ty}"),
        None => ty.to_owned(),
    };

    DatabaseColumn::new(name, declared, named(schema, ty))
}

/// A nullable column of an array of the declared type `ty`.
fn array_of_type(name: &str, ty: &str) -> DatabaseColumn {
    DatabaseColumn::new(name, format!("{ty}[]"), array_of(named(None, ty)))
}

/// The declared type `name`, in `schema` if given.
fn named(schema: Option<&str>, name: &str) -> DatabaseColumnType {
    DatabaseColumnType::Named {
        schema: schema.map(str::to_owned),
        name: name.to_owned(),
    }
}

/// `ty` as a column type's array.
fn array_of(ty: DatabaseColumnType) -> DatabaseColumnType {
    DatabaseColumnType::Array(Box::new(ty))
}

/// `column`, `NOT NULL`.
fn required(mut column: DatabaseColumn) -> DatabaseColumn {
    column.nullable = false;

    column
}

/// The enum type `name` with `labels`.
fn enum_type(name: &str, labels: &[&str]) -> DatabaseType {
    DatabaseType::new(name, DatabaseTypeKind::Enum(strings(labels)))
}

/// The composite type `name` with `attributes`.
fn composite_type(name: &str, attributes: Vec<DatabaseColumn>) -> DatabaseType {
    DatabaseType::new(name, DatabaseTypeKind::Composite(attributes))
}

/// A MySQL `ENUM` or `SET` column of `labels`, as MySQL declares it.
fn labelled(name: &str, kind: &str, labels: &[&str]) -> DatabaseColumn {
    let quoted: Vec<String> = labels.iter().map(|label| format!("'{label}'")).collect();
    let declared = format!("{kind}({})", quoted.join(","));
    let ty = match kind {
        "set" => DatabaseColumnType::Set(strings(labels)),
        _ => DatabaseColumnType::Enum(strings(labels)),
    };

    DatabaseColumn::new(name, declared, ty)
}

/// A MySQL schema of `tables`.
fn mysql(tables: Vec<DatabaseTable>) -> DatabaseSchema {
    let mut schema = DatabaseSchema::new(Engine::MySql);

    schema.tables = tables;

    schema
}

/// The source generated for `schema` with `options`.
fn source(schema: &DatabaseSchema, options: &SchemaOptions) -> String {
    generate(schema, options).expect("the schema generates")
}

/// The error generating `schema` with `options` fails with.
fn failure(schema: &DatabaseSchema, options: &SchemaOptions) -> SchemaError {
    generate(schema, options).expect_err("the schema is refused")
}
