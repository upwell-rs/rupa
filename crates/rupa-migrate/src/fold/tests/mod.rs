//! Tests of folding plans: each step, what renames and drops do to keys,
//! and the catalog check.

mod by_name;
mod catalog;
mod checked;
mod commits;
mod declared;
mod enums;
mod keys;
mod marks;
mod objects;
mod steps;
mod types;

use rupa_core::ir::{ExprNode, TableRef};
use rupa_core::schema::{
    Check, ColumnDef, ColumnType, DdlExpr, ForeignKey, Index, IndexColumn, Table,
};
use rupa_core::{Reference, Value};

use super::*;
use crate::{DatabaseSchema, DatabaseTable, Engine, Plan};

const AUTHORS: TableRef = TableRef::new("authors");

const NOTES: TableRef = TableRef::new("notes");

/// SQL no reader follows, which makes `notes`.
pub(super) const OPAQUE: &str = "DO $$ BEGIN CREATE TABLE notes (id INTEGER); END $$";

/// `authors (id, name)`, keyed by `id`.
fn authors() -> Table {
    Table::at(AUTHORS)
        .column(ColumnDef::new("id", ColumnType::BigInt).identity())
        .column(ColumnDef::new("name", ColumnType::VarChar(64)).unique())
        .primary_key(["id"])
}

/// `notes (id, title, author_id)`, keyed by `id`, its author referencing
/// [`authors`].
fn notes() -> Table {
    Table::at(NOTES)
        .column(ColumnDef::new("id", ColumnType::BigInt).identity())
        .column(ColumnDef::new("title", ColumnType::Text))
        .column(ColumnDef::new("author_id", ColumnType::BigInt).nullable())
        .primary_key(["id"])
        .foreign_key(ForeignKey::new(
            ["author_id"],
            Reference {
                table: AUTHORS,
                columns: &["id"],
            },
        ))
}

/// An index of `notes` over `columns`.
fn notes_index(name: &'static str, columns: &[&'static str]) -> Index {
    Index::new(
        name,
        NOTES,
        columns
            .iter()
            .map(|column| IndexColumn::new(column, ColumnType::BigInt)),
    )
}

/// Both tables.
fn both() -> Plan {
    Plan::new().create_table(authors()).create_table(notes())
}

/// The schema `plans` leave behind on `engine`, each named by its position.
fn fold(engine: Engine, plans: &[Plan]) -> DatabaseSchema {
    let mut folder = Folder::new(engine);

    for (index, plan) in plans.iter().enumerate() {
        folder
            .plan(&(index + 1).to_string(), plan)
            .expect("the plans fold");
    }

    folder.finish()
}

/// Why `plans` don't fold on `engine`.
fn refusal(engine: Engine, plans: &[Plan]) -> FoldError {
    let mut folder = Folder::new(engine);

    for (index, plan) in plans.iter().enumerate() {
        if let Err(error) = folder.plan(&(index + 1).to_string(), plan) {
            return error;
        }
    }

    panic!("the plans fold on {engine:?}");
}

/// Table `name` of `schema`.
fn table<'s>(schema: &'s DatabaseSchema, name: &str) -> &'s DatabaseTable {
    schema
        .tables
        .iter()
        .find(|table| table.name == name)
        .unwrap_or_else(|| panic!("table {name} in {schema:?}"))
}

/// The names of the columns of table `name`.
fn columns(schema: &DatabaseSchema, name: &str) -> Vec<String> {
    table(schema, name)
        .columns
        .iter()
        .map(|column| column.name.clone())
        .collect()
}

/// A table object.
fn table_object(name: &str) -> SchemaObject {
    SchemaObject::Table {
        schema: None,
        name: name.to_owned(),
    }
}

/// A check over nothing, which no fold reads.
fn check(name: &'static str) -> Check {
    Check::new(name, DdlExpr::new(ExprNode::Value(Value::Bool(true))))
}
