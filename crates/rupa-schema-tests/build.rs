//! Migrates an in-memory SQLite database with SQL, scripted and planned
//! migrations, then generates the entities of what the migrations made as
//! the `primary` stream. A second database that `tags.sql` set up gives the
//! `tags` stream, which the library includes into the same module.
//!
//! The `sql` and `enums` streams are also generated without a database, for
//! the tests to compare with what their databases give.
//!
//! `notes.pinned` has a default in the database, but is not generated:
//! the tests write it themselves.

use rupa::drivers::sqlite::SqliteExecutor;
use rupa::migrate::sync::read_schema;
use rupa::migrate::sync::{Migration, Session as _};
use rupa::migrate::{Catalog, DatabaseSchema};
use rupa_build::{ColumnOptions, Engine, Migrations, SchemaOptions, TableOptions};
use rupa_schema_tests_migrations::{enums, sql};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let primary_options = SchemaOptions::new(Engine::Sqlite)
        .derive("PartialEq")
        .table(
            "notes",
            TableOptions::new().column("pinned", ColumnOptions::new().generated(false)),
        );
    let mut tags = SqliteExecutor::open_in_memory()?;

    println!("cargo::rerun-if-changed=tags.sql");
    tags.connection().execute_batch(include_str!("tags.sql"))?;

    Migrations::from_database(
        "primary",
        migrated(&rupa_schema_tests_migrations::primary::catalog()?)?,
    )
    .schema(primary_options)
    .compile()?;
    Migrations::from_database("tags", read_schema(&mut tags)?)
        .schema(options())
        .compile()?;

    from_migrations()
}

/// Generates the `sql` stream from its directory, its catalog and its
/// database, and the `enums` stream from its catalog and its database.
fn from_migrations() -> Result<(), Box<dyn std::error::Error>> {
    let sql = sql::catalog()?;
    let enums = enums::catalog()?;

    Migrations::new("sql_directory")
        .dir("migrations/sql")
        .schema(options())
        .compile()?;
    Migrations::from_catalog(&sql).schema(options()).compile()?;
    Migrations::from_database("sql_database", migrated(&sql)?)
        .schema(options())
        .compile()?;
    Migrations::from_catalog(&enums)
        .schema(options())
        .compile()?;
    Migrations::from_database("enums_database", migrated(&enums)?)
        .schema(options())
        .attributes_from(&enums)
        .compile()?;

    Ok(())
}

fn options() -> SchemaOptions {
    SchemaOptions::new(Engine::Sqlite).derive("PartialEq")
}

/// The schema of a database the migrations of `catalog` ran on.
fn migrated<M>(catalog: &Catalog<'_, M>) -> Result<DatabaseSchema, Box<dyn std::error::Error>>
where
    M: Migration<SqliteExecutor>,
    M::Error: std::error::Error + 'static,
{
    let mut db = SqliteExecutor::open_in_memory()?;

    db.apply(catalog)?;

    Ok(read_schema(&mut db)?)
}
