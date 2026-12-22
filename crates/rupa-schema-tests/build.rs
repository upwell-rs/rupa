//! Migrates an in-memory SQLite database with SQL, scripted and planned
//! migrations, then generates the entities of what the migrations made as
//! the `primary` stream. A second database that `tags.sql` set up gives the
//! `tags` stream, which the library includes into the same module.
//!
//! `notes.pinned` has a default in the database, but is not generated:
//! the tests write it themselves.

use rupa::drivers::sqlite::SqliteExecutor;
use rupa::migrate::sync::Session as _;
use rupa::migrate::sync::read_schema;
use rupa_build::{ColumnOptions, Engine, Migrations, SchemaOptions, TableOptions};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let primary_options = SchemaOptions::new(Engine::Sqlite)
        .derive("PartialEq")
        .table(
            "notes",
            TableOptions::new().column("pinned", ColumnOptions::new().generated(false)),
        );
    let tags_options = SchemaOptions::new(Engine::Sqlite).derive("PartialEq");
    let mut primary = SqliteExecutor::open_in_memory()?;
    let mut tags = SqliteExecutor::open_in_memory()?;

    println!("cargo::rerun-if-changed=tags.sql");
    primary.apply(&rupa_schema_tests_migrations::primary::catalog()?)?;
    tags.connection().execute_batch(include_str!("tags.sql"))?;

    Migrations::from_database("primary", read_schema(&mut primary)?)
        .schema(primary_options)
        .compile()?;
    Migrations::from_database("tags", read_schema(&mut tags)?)
        .schema(tags_options)
        .compile()?;

    Ok(())
}
