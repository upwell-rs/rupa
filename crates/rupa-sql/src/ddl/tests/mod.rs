//! Tests of the DDL each dialect renders for schema operations.

use rupa_core::ir::TableRef;
use rupa_core::schema::{
    BTree, ColumnDef, ColumnDefault, ColumnType, ForeignKey, Gin, Hash, Index, IndexColumn,
    IndexKind, ReferentialAction, SchemaOp, Table,
};
use rupa_core::{Dialect, DialectId, Generated, MySql, Postgres, Reference, Sqlite, Value};

use super::*;
use crate::RenderError;
use crate::writer::Syntax;

mod alterations;
mod bounded_bytes;
mod casts;
mod check_restrictions;
mod classes;
mod collections;
mod comments;
mod composites;
mod constraints;
mod decimals;
mod enums;
mod expressions;
mod indexes;
mod key_parts;
mod key_texts;
mod kinds;
mod literals;
mod now;
mod predicates;
mod scalar_calls;
mod tables;
mod type_steps;

const NOTES: TableRef = TableRef::with_schema("app", "notes");

/// `op` rendered for PostgreSQL, MySQL and SQLite.
fn all(op: &SchemaOp) -> [Result<String, RenderError>; 3] {
    [
        render_schema(op, &Postgres),
        render_schema(op, &MySql),
        render_schema(op, &Sqlite),
    ]
}

fn ok(op: &SchemaOp) -> [String; 3] {
    all(op).map(|sql| sql.expect("renderable on every dialect"))
}

fn notes() -> Table {
    Table::at(NOTES)
        .column(ColumnDef::new("id", ColumnType::BigInt).identity())
        .column(ColumnDef::new("title", ColumnType::VarChar(200)).unique())
        .column(ColumnDef::new("body", ColumnType::Text).nullable())
        .column(
            ColumnDef::new("pinned", ColumnType::Bool)
                .default(ColumnDefault::Value(Value::Bool(false))),
        )
        .column(ColumnDef::new("author_id", ColumnType::BigInt).nullable())
        .primary_key(["id"])
        .foreign_key(
            ForeignKey::new(
                ["author_id"],
                Reference {
                    table: TableRef::with_schema("app", "authors"),
                    columns: &["id"],
                },
            )
            .on_delete(ReferentialAction::SetNull),
        )
}

fn index<const N: usize>(
    name: &'static str,
    kind: rupa_core::schema::IndexMethod,
    columns: [(&'static str, ColumnType); N],
) -> Index {
    Index::new(
        name,
        NOTES,
        columns.map(|(name, ty)| IndexColumn::new(name, ty)),
    )
    .method(kind)
}

fn refusal(index: &'static str, dialect: DialectId, reason: IndexRefusal) -> SchemaError {
    SchemaError::Index {
        index,
        dialect,
        reason,
    }
}

/// The schema refusal `rendered` failed with; panics on anything else.
fn schema_error<T: std::fmt::Debug>(rendered: Result<T, RenderError>) -> SchemaError {
    schema_of(rendered.expect_err("expected a schema refusal"))
}

/// The schema refusal inside `error`; panics on any other error.
fn schema_of(error: RenderError) -> SchemaError {
    match error {
        RenderError::Schema(error) => *error,
        other => panic!("expected a schema refusal, got {other:?}"),
    }
}

/// The schema refusal of each of `rendered`.
fn schema_errors<T: std::fmt::Debug>(rendered: [Result<T, RenderError>; 3]) -> [SchemaError; 3] {
    rendered.map(schema_error)
}
